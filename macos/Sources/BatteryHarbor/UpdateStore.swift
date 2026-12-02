import AppKit
import Combine
import CryptoKit
import Foundation
import Security
import BatteryHarborCore

// MARK: - Configuration

enum UpdateConfiguration {
    /// Public half of the Ed25519 key used to sign `updates/*.json`. The private half lives
    /// outside the repository and is only used by the release tooling.
    static let publicKeyBase64 = "AyVXxhRXoiKuUp8eFrFaUTf2iSvH/sMi7+xl3WaM6Ts="

    static let feedBaseURL = URL(string: "https://raw.githubusercontent.com/caigg188/batteryharbor/main/updates/")!

    static func manifestURL(for channel: String) -> URL {
        if let override = ProcessInfo.processInfo.environment["BATTERYHARBOR_UPDATE_FEED"],
           let url = URL(string: override) {
            return url
        }
        return feedBaseURL.appendingPathComponent("\(channel).json")
    }

    static func signatureURL(for manifestURL: URL) -> URL {
        URL(string: manifestURL.absoluteString + ".sig")!
    }

    static var userAgent: String {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.9.3"
        let os = ProcessInfo.processInfo.operatingSystemVersionString
        return "BatteryHarbor/\(version) (\(os))"
    }
}

// MARK: - Network

enum UpdateError: LocalizedError {
    case badResponse(Int)
    case invalidSignature
    case missingDownload
    case unsupportedSystem(String)
    case downloadFailed(String)
    case verificationFailed(String)
    case installLocation(String)

    var errorDescription: String? {
        switch self {
        case .badResponse(let code): return "更新服务器返回了 HTTP \(code)。"
        case .invalidSignature: return "更新清单签名无效，已拒绝更新。"
        case .missingDownload: return "更新清单中没有可下载的安装包。"
        case .unsupportedSystem(let version): return "此更新需要 macOS \(version) 或更高版本。"
        case .downloadFailed(let message): return "下载失败：\(message)"
        case .verificationFailed(let message): return "更新校验失败：\(message)"
        case .installLocation(let message): return message
        }
    }
}

enum UpdateFetcher {
    static func data(from url: URL) async throws -> Data {
        if url.isFileURL {
            return try Data(contentsOf: url)
        }
        var request = URLRequest(url: url)
        request.timeoutInterval = 15
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.setValue(UpdateConfiguration.userAgent, forHTTPHeaderField: "User-Agent")
        let (data, response) = try await URLSession.shared.data(for: request)
        guard let http = response as? HTTPURLResponse else { return data }
        guard (200..<300).contains(http.statusCode) else { throw UpdateError.badResponse(http.statusCode) }
        return data
    }
}

// MARK: - Download

private final class UpdateDownloadDelegate: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
    private let onProgress: @Sendable (Int64, Int64) -> Void
    private let lock = NSLock()
    private var continuation: CheckedContinuation<URL, Error>?
    private var finished = false

    init(onProgress: @escaping @Sendable (Int64, Int64) -> Void) {
        self.onProgress = onProgress
    }

    func wait(task: URLSessionDownloadTask, session: URLSession) async throws -> URL {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                lock.lock()
                self.continuation = continuation
                lock.unlock()
                task.resume()
            }
        } onCancel: {
            task.cancel()
            self.cancel()
        }
    }

    func cancel() {
        if let continuation = takeContinuation() {
            continuation.resume(throwing: CancellationError())
        }
    }

    private func takeContinuation() -> CheckedContinuation<URL, Error>? {
        lock.lock()
        defer { lock.unlock() }
        guard !finished else { return nil }
        finished = true
        let result = continuation
        continuation = nil
        return result
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                    didWriteData bytesWritten: Int64, totalBytesWritten: Int64,
                    totalBytesExpectedToWrite: Int64) {
        onProgress(totalBytesWritten, totalBytesExpectedToWrite)
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                    didFinishDownloadingTo location: URL) {
        guard let continuation = takeContinuation() else { return }
        let destination = FileManager.default.temporaryDirectory
            .appendingPathComponent("BatteryHarbor-\(UUID().uuidString).zip")
        do {
            try FileManager.default.moveItem(at: location, to: destination)
            continuation.resume(returning: destination)
        } catch {
            continuation.resume(throwing: error)
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let error, let continuation = takeContinuation() else { return }
        continuation.resume(throwing: error)
    }
}

enum UpdateDownloader {
    static func download(from url: URL, expectedSize: Int64,
                         progress: @escaping @Sendable (Int64, Int64) -> Void) async throws -> URL {
        var request = URLRequest(url: url)
        request.timeoutInterval = 30
        request.setValue(UpdateConfiguration.userAgent, forHTTPHeaderField: "User-Agent")
        let delegate = UpdateDownloadDelegate(onProgress: progress)
        let session = URLSession(configuration: .default, delegate: delegate, delegateQueue: nil)
        let task = session.downloadTask(with: request)
        defer { session.finishTasksAndInvalidate() }
        do {
            let location = try await delegate.wait(task: task, session: session)
            let size = (try? FileManager.default.attributesOfItem(atPath: location.path)[.size] as? NSNumber)?.int64Value ?? expectedSize
            guard expectedSize <= 0 || size == expectedSize else {
                try? FileManager.default.removeItem(at: location)
                throw UpdateError.verificationFailed("下载大小不符（\(size) / \(expectedSize) 字节）")
            }
            return location
        } catch let error as UpdateError {
            throw error
        } catch {
            throw UpdateError.downloadFailed(error.localizedDescription)
        }
    }
}

// MARK: - Verification and installation

enum UpdateVerifier {
    static func verify(zipURL: URL, manifest: UpdateManifest,
                       currentAppURL: URL) throws -> URL {
        guard let download = manifest.download else { throw UpdateError.missingDownload }
        let data: Data
        do { data = try Data(contentsOf: zipURL) }
        catch { throw UpdateError.verificationFailed("无法读取下载文件。") }

        guard data.count == Int(download.size) else {
            throw UpdateError.verificationFailed("文件大小与更新清单不符。")
        }
        let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
        guard digest.caseInsensitiveCompare(download.sha256) == .orderedSame else {
            throw UpdateError.verificationFailed("SHA-256 校验不通过。")
        }

        let staging = FileManager.default.temporaryDirectory
            .appendingPathComponent("BatteryHarborUpdate-\(UUID().uuidString)", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
            try runProcess("/usr/bin/ditto", ["-x", "-k", zipURL.path, staging.path])
        } catch {
            try? FileManager.default.removeItem(at: staging)
            throw UpdateError.verificationFailed("无法解压更新包。")
        }

        let appURL = staging.appendingPathComponent("BatteryHarbor.app", isDirectory: true)
        do {
            try validateApp(appURL, manifest: manifest, currentAppURL: currentAppURL)
        } catch {
            try? FileManager.default.removeItem(at: staging)
            throw error
        }
        return appURL
    }

    private static func validateApp(_ appURL: URL, manifest: UpdateManifest,
                                    currentAppURL: URL) throws {
        guard FileManager.default.fileExists(atPath: appURL.path),
              let bundle = Bundle(url: appURL),
              let info = bundle.infoDictionary else {
            throw UpdateError.verificationFailed("更新包内没有 BatteryHarbor.app。")
        }
        guard info["CFBundleIdentifier"] as? String == Preferences.bundleIdentifier else {
            throw UpdateError.verificationFailed("Bundle ID 不匹配。")
        }
        guard info["CFBundleShortVersionString"] as? String == manifest.version else {
            throw UpdateError.verificationFailed("版本号与更新清单不匹配。")
        }
        guard info["CFBundleVersion"] as? String == String(manifest.build) else {
            throw UpdateError.verificationFailed("build 号与更新清单不匹配。")
        }
        if let minimum = info["LSMinimumSystemVersion"] as? String,
           !systemVersionAtLeast(minimum) {
            throw UpdateError.verificationFailed("此更新需要 macOS \(minimum) 或更高版本。")
        }

        try runProcess("/usr/bin/codesign", ["--verify", "--deep", "--strict", appURL.path])

        guard let currentCertificate = certificateFingerprint(for: currentAppURL) else {
            throw UpdateError.verificationFailed("当前版本没有可用的代码签名，无法自动安装。请手动下载更新。")
        }
        guard let newCertificate = certificateFingerprint(for: appURL),
              newCertificate == currentCertificate else {
            throw UpdateError.verificationFailed("更新包的签名身份与当前版本不一致，已拒绝更新。")
        }
    }

    private static func systemVersionAtLeast(_ text: String) -> Bool {
        let parts = text.split(separator: ".").compactMap { Int($0) }
        guard parts.count >= 2 else { return true }
        let current = ProcessInfo.processInfo.operatingSystemVersion
        if current.majorVersion != parts[0] { return current.majorVersion > parts[0] }
        if current.minorVersion != parts[1] { return current.minorVersion > parts[1] }
        return current.patchVersion >= (parts.count > 2 ? parts[2] : 0)
    }

    private static func certificateFingerprint(for appURL: URL) -> Data? {
        var staticCode: SecStaticCode?
        guard SecStaticCodeCreateWithPath(appURL as CFURL, [], &staticCode) == errSecSuccess,
              let staticCode else { return nil }
        var info: CFDictionary?
        guard SecCodeCopySigningInformation(staticCode, SecCSFlags(rawValue: kSecCSSigningInformation),
                                            &info) == errSecSuccess,
              let dictionary = info as? [String: Any],
              let certificates = dictionary[kSecCodeInfoCertificates as String] as? [SecCertificate],
              let leaf = certificates.first else { return nil }
        return SecCertificateCopyData(leaf) as Data
    }

    private static func runProcess(_ executable: String, _ arguments: [String]) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        let pipe = Pipe()
        process.standardError = pipe
        process.standardOutput = pipe
        try process.run()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            let output = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
            throw UpdateError.verificationFailed(output.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                                  ? "外部校验命令失败。"
                                                  : output.trimmingCharacters(in: .whitespacesAndNewlines))
        }
    }
}

enum UpdateInstaller {
    static func canInstallInPlace() -> Bool {
        let current = Bundle.main.bundleURL
        guard current.pathExtension == "app" else { return false }
        guard !current.path.contains("/AppTranslocation/") else { return false }
        return FileManager.default.isWritableFile(atPath: current.deletingLastPathComponent().path)
    }

    static func install(stagedApp: URL, manifest: UpdateManifest) throws {
        let currentApp = Bundle.main.bundleURL
        guard currentApp.pathExtension == "app" else {
            throw UpdateError.installLocation("请先把 BatteryHarbor 拖到「应用程序」文件夹后再更新。")
        }
        guard canInstallInPlace() else {
            throw UpdateError.installLocation("当前副本所在位置不可写，请将 BatteryHarbor 拖到「应用程序」文件夹后再更新。")
        }

        let support = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/BatteryHarbor/Updates", isDirectory: true)
        let logs = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Logs/BatteryHarbor", isDirectory: true)
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)

        let stagedCopy = support.appendingPathComponent("BatteryHarbor-\(manifest.build).app", isDirectory: true)
        try? FileManager.default.removeItem(at: stagedCopy)
        try FileManager.default.copyItem(at: stagedApp, to: stagedCopy)

        let scriptURL = support.appendingPathComponent("run-update.sh")
        let logURL = logs.appendingPathComponent("updater.log")
        let script = """
        #!/bin/sh
        set -u
        exec >> \(shellQuote(logURL.path)) 2>&1
        echo "[$(date)] updater started"
        pid=\(ProcessInfo.processInfo.processIdentifier)
        current=\(shellQuote(currentApp.path))
        staged=\(shellQuote(stagedCopy.path))
        backup="${current}.bak"
        while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
        rm -rf "$backup" 2>/dev/null || true
        if mv "$current" "$backup"; then
          if ditto "$staged" "$current"; then
            xattr -dr com.apple.quarantine "$current" 2>/dev/null || true
            open -n "$current"
            echo "[$(date)] update installed: \(manifest.build)"
            exit 0
          else
            rm -rf "$current"
            mv "$backup" "$current"
            open -n "$current"
            echo "[$(date)] copy failed, rolled back"
            exit 1
          fi
        else
          open -n "$current"
          echo "[$(date)] could not move current app"
          exit 1
        fi
        """
        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: scriptURL.path)

        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        process.arguments = [scriptURL.path]
        try process.run()
    }

    private static func shellQuote(_ value: String) -> String {
        "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}

// MARK: - Store

@MainActor
final class UpdateStore: ObservableObject {
    static let shared = UpdateStore()

    enum Phase: Equatable {
        case idle
        case checking
        case upToDate
        case available
        case downloading
        case verifying
        case ready
        case installing
        case failed(String)
    }

    @Published private(set) var phase: Phase = .idle
    @Published private(set) var manifest: UpdateManifest?
    @Published private(set) var receivedBytes: Int64 = 0
    @Published private(set) var expectedBytes: Int64 = 0
    @Published private(set) var lastCheck: Date? = Preferences.updateLastCheck
    @Published private(set) var lastError: String?
    @Published private(set) var countdown: Int?
    @Published var promptVisible = false
    @Published var autoCheck: Bool {
        didSet {
            Preferences.updateAutoCheck = autoCheck
            if autoCheck {
                scheduleAutoCheck()
                Task { await checkForUpdates(manual: false) }
            } else {
                timer?.invalidate()
                timer = nil
            }
        }
    }
    @Published var channel: String {
        didSet {
            Preferences.updateChannel = channel
            if autoCheck { Task { await checkForUpdates(manual: false) } }
        }
    }

    private var timer: Timer?
    private var checkTask: Task<Void, Never>?
    private var downloadTask: Task<Void, Never>?
    private var countdownTask: Task<Void, Never>?
    private var downloadedApp: URL?
    private var didStart = false
    private var promptedBuild: Int?

    var currentVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.9.3"
    }
    var currentBuild: Int {
        Int(Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "") ?? 31
    }
    var hasUpdateBadge: Bool {
        switch phase {
        case .available, .downloading, .verifying, .ready, .installing: return true
        default: return false
        }
    }
    var showsPanelStrip: Bool { hasUpdateBadge }
    var isBusy: Bool {
        switch phase {
        case .checking, .downloading, .verifying, .installing: return true
        default: return false
        }
    }

    init() {
        autoCheck = Preferences.updateAutoCheck
        channel = Preferences.updateChannel
    }

    func start() {
        guard !didStart else { return }
        didStart = true
        NotificationCenter.default.addObserver(forName: NSWorkspace.didWakeNotification,
                                               object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.wakeCheck() }
        }
        guard autoCheck else { return }
        scheduleInitialCheck()
        scheduleAutoCheck()
    }

    private func scheduleInitialCheck() {
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 30 * 1_000_000_000)
            guard !Task.isCancelled, let self, self.autoCheck else { return }
            await self.checkForUpdates(manual: false)
        }
    }

    private func scheduleAutoCheck() {
        timer?.invalidate()
        let timer = Timer(timeInterval: 24 * 3600, repeats: true) { [weak self] _ in
            Task { @MainActor in await self?.checkForUpdates(manual: false) }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func wakeCheck() {
        guard autoCheck else { return }
        if let lastCheck, Date().timeIntervalSince(lastCheck) < 24 * 3600 { return }
        Task { await checkForUpdates(manual: false) }
    }

    func checkForUpdates(manual: Bool) async {
        guard !isBusy else {
            if manual { promptVisible = true }
            return
        }
        phase = .checking
        lastError = nil
        let manifestURL = UpdateConfiguration.manifestURL(for: channel)
        do {
            let data = try await UpdateFetcher.data(from: manifestURL)
            let signatureData = try await UpdateFetcher.data(from: UpdateConfiguration.signatureURL(for: manifestURL))
            guard let signature = UpdateSignatureVerifier.decodeSignature(signatureData),
                  UpdateSignatureVerifier.verify(manifestData: data, signature: signature,
                                                 publicKeyBase64: UpdateConfiguration.publicKeyBase64) else {
                throw UpdateError.invalidSignature
            }
            let decoded = try UpdateManifestDecoder.decode(data)
            lastCheck = Date()
            Preferences.updateLastCheck = lastCheck
            guard decoded.build > currentBuild,
                  decoded.build > Preferences.updateSkippedBuild else {
                manifest = nil
                phase = .upToDate
                if manual { promptVisible = true }
                return
            }
            guard decoded.supportsCurrentMacOS() else {
                throw UpdateError.unsupportedSystem(decoded.minMacOS ?? "14.0")
            }
            manifest = decoded
            phase = .available
            if manual || promptedBuild != decoded.build {
                promptedBuild = decoded.build
                promptVisible = true
            }
        } catch {
            lastError = error.localizedDescription
            phase = .failed(error.localizedDescription)
            if manual { promptVisible = true }
        }
    }

    func dismissPrompt() {
        promptVisible = false
    }

    func skipCurrentVersion() {
        if let manifest { Preferences.updateSkippedBuild = manifest.build }
        promptVisible = false
        manifest = nil
        phase = .idle
    }

    func beginDownload() {
        guard case .available = phase, let manifest else { return }
        guard let download = manifest.download else {
            fail("更新清单中没有可下载的安装包。", showPrompt: true)
            return
        }
        guard UpdateInstaller.canInstallInPlace() else {
            fail("请先把 BatteryHarbor 拖到「应用程序」文件夹后再更新。", showPrompt: true)
            return
        }
        promptVisible = true
        phase = .downloading
        receivedBytes = 0
        expectedBytes = download.size
        downloadTask?.cancel()
        downloadTask = Task { [weak self] in
            guard let self else { return }
            do {
                guard let url = URL(string: download.url) else {
                    throw UpdateError.downloadFailed("下载地址无效。")
                }
                let store = self
                let file = try await UpdateDownloader.download(from: url, expectedSize: download.size) { received, total in
                    Task { @MainActor in
                        store.receivedBytes = received
                        if total > 0 { store.expectedBytes = total }
                    }
                }
                self.phase = .verifying
                let staged = try UpdateVerifier.verify(zipURL: file, manifest: manifest,
                                                       currentAppURL: Bundle.main.bundleURL)
                self.downloadedApp = staged
                self.phase = .ready
                self.beginInstallCountdown()
            } catch is CancellationError {
                self.phase = .available
            } catch {
                self.fail(error.localizedDescription, showPrompt: true)
            }
        }
    }

    func panelPrimaryAction() {
        switch phase {
        case .available: beginDownload()
        case .ready: installNow()
        default: break
        }
    }

    func retry() {
        if manifest != nil {
            phase = .available
            beginDownload()
        } else {
            Task { await checkForUpdates(manual: true) }
        }
    }

    func cancelDownload() {
        downloadTask?.cancel()
        downloadTask = nil
        receivedBytes = 0
        phase = .available
    }

    func postponeRestart() {
        countdownTask?.cancel()
        countdownTask = nil
        countdown = nil
        if case .ready = phase { promptVisible = true }
    }

    func installNow() {
        guard case .ready = phase, let staged = downloadedApp, let manifest else { return }
        countdownTask?.cancel()
        countdownTask = nil
        countdown = nil
        phase = .installing
        do {
            try UpdateInstaller.install(stagedApp: staged, manifest: manifest)
            NSApp.terminate(nil)
        } catch {
            fail(error.localizedDescription, showPrompt: true)
        }
    }

    func openReleaseNotes() {
        guard let string = manifest?.notes?.url, let url = URL(string: string) else { return }
        NSWorkspace.shared.open(url)
    }

    func openManualDownload() {
        if let string = manifest?.download?.url, let url = URL(string: string) {
            NSWorkspace.shared.open(url)
        } else {
            NSWorkspace.shared.open(HarborProject.releasesURL)
        }
    }

    func formatBytes(_ bytes: Int64) -> String {
        ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
    }

    var progress: Double {
        guard expectedBytes > 0 else { return 0 }
        return min(1, max(0, Double(receivedBytes) / Double(expectedBytes)))
    }

    var lastCheckText: String {
        guard let lastCheck else { return "尚未检查" }
        let seconds = Date().timeIntervalSince(lastCheck)
        if seconds < 60 { return "刚刚" }
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = Locale(identifier: "zh_CN")
        return formatter.localizedString(for: lastCheck, relativeTo: Date())
    }

    var statusText: String {
        switch phase {
        case .idle: return "尚未检查更新"
        case .checking: return "正在检查…"
        case .upToDate: return "已是最新版本"
        case .available: return manifest.map { "\($0.version) 可用" } ?? "发现新版本"
        case .downloading: return "正在下载 \(Int(progress * 100))%"
        case .verifying: return "正在验证…"
        case .ready: return "更新已就绪"
        case .installing: return "正在安装…"
        case .failed(let message): return message
        }
    }

    private func beginInstallCountdown() {
        countdownTask?.cancel()
        countdownTask = Task { [weak self] in
            for remaining in stride(from: 5, through: 1, by: -1) {
                guard let self, !Task.isCancelled else { return }
                self.countdown = remaining
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
            guard let self, !Task.isCancelled else { return }
            self.countdown = nil
            self.installNow()
        }
    }

    private func fail(_ message: String, showPrompt: Bool) {
        phase = .failed(message)
        lastError = message
        if showPrompt { promptVisible = true }
    }
}
