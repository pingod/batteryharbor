import Foundation
import AppKit
import CoreGraphics
import CoreAudio
import IOKit
import IOKit.graphics
import ApplicationServices

/// Why DDC is or is not usable on this Mac. Without this the app degrades silently: an
/// Intel Mac, a Mac where the private IOAVService symbols moved, and a display with no
/// DDC/CI enabled all looked identical — "unavailable" with no way to tell them apart.
public enum DDCAvailability: Equatable, Sendable {
    /// The private transport resolved and at least one display answered.
    case available
    /// x86_64: the DDC transport is built on the Apple Silicon display stack only.
    case unsupportedArchitecture
    /// The IOAVService symbols are gone, so the OS changed under us.
    case transportMissing
    /// No external display is attached.
    case noExternalDisplay
    /// A display is attached but no DCPAVServiceProxy route matched it.
    case noRoute

    /// A sentence the UI can show as-is; nil when there is nothing to explain.
    public var explanation: String? {
        switch self {
        case .available: return nil
        case .unsupportedArchitecture:
            return "显示器 DDC 控制仅支持 Apple Silicon；电量与蓝牙功能不受影响。"
        case .transportMissing:
            return "当前系统未提供 DDC 通道（IOAVService）；可能是 macOS 版本变更，欢迎提交支持报告。"
        case .noExternalDisplay: return nil
        case .noRoute:
            return "未找到可唯一匹配的 DDC 通道 · 可尝试直连后刷新"
        }
    }

    /// Whether the user could fix this (turning DDC/CI on, using a direct cable).
    public var isUserActionable: Bool {
        switch self {
        case .noRoute, .noExternalDisplay: return true
        case .available, .unsupportedArchitecture, .transportMissing: return false
        }
    }
}

public struct DisplayRow: Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var category: String { "Display" }
    public var connected: Bool
    public var mappingEnabled: Bool
    public var scanning: Bool
    /// A live, uniquely matched DDC route, even if a particular control does not respond.
    public var hasDDCRoute = false
    public var brightness: DDC.Reply?
    public var volume: DDC.Reply?
    public var brightnessError: String?
    public var volumeError: String?
    public var status: String
    public var updated: Date?

    public var controls: DisplayControlAvailability {
        .init(connected: connected, scanning: scanning, hasRoute: hasDDCRoute,
              brightness: brightness != nil && brightnessError == nil,
              volume: volume != nil && volumeError == nil)
    }
}

/// DDC/CI control for external displays, plus media-key forwarding to a mapped display.
public final class DisplayController: @unchecked Sendable {
    private typealias AVCreate = @convention(c) (CFAllocator?, io_service_t) -> CFTypeRef?
    private typealias AVI2C = @convention(c) (CFTypeRef?, UInt32, UInt32, UnsafeMutableRawPointer?, UInt32) -> IOReturn

    private let avCreate: AVCreate?
    private let avRead: AVI2C?
    private let avWrite: AVI2C?
    private let displayInfo: (@convention(c) (CGDirectDisplayID) -> CFDictionary?)?
    private let nativeBrightness: (@convention(c) (CGDirectDisplayID, UnsafeMutablePointer<Float>) -> Int32)?

    private let queue = DispatchQueue(label: "app.batteryharbor.ddc")
    private let lock = NSLock()
    private var rows: [DisplayRow] = []
    private var channels: [String: DDCChannel] = [:]
    private var pending: [String: Double] = [:]
    private var controlErrors: [String: [String: String]] = [:]
    private var discoveryTimer: Timer?
    private var systemTimer: Timer?
    private var generation = 0
    private var eventTap: CFMachPort?
    private var eventSource: CFRunLoopSource?
    private var consumedKeys: Set<Int> = []
    private var nativeSource: CGDirectDisplayID = 0
    private var nativeLevel: Float = -1
    private var running = false
    private var lastTapAttempt: CFTimeInterval = 0
    /// Registration bookkeeping so `stop()` can undo exactly what `start()` did.
    /// `CGDisplayRemoveReconfigurationCallback` only matches when both the function
    /// pointer and the user info are identical to the registered entry.
    private var displayCallbackContext: UnsafeMutableRawPointer?
    private var wakeObserver: NSObjectProtocol?
    /// Last transport classification, published with the rows.
    private var availability: DDCAvailability = .noExternalDisplay

    /// How many display-reconfiguration registrations are currently outstanding. A missed
    /// `CGDisplayRemoveReconfigurationCallback` accumulates entries across stop/start cycles
    /// and leaves a dangling user-info pointer after the controller is released, so the
    /// count is exposed for the symmetry test.
    var displayCallbackRegistrations: Int { lock.withLock { displayCallbackContext == nil ? 0 : 1 } }

    public var snapshot: [DisplayRow] { lock.lock(); defer { lock.unlock() }; return rows }
    public var mappingChoices: [String: Bool] {
        get { UserDefaults.standard.dictionary(forKey: "MappedDisplays") as? [String: Bool] ?? [:] }
    }

    public init() {
        // IOAVService is an undocumented IOKit SPI. RTLD_DEFAULT does not expose it to a
        // Swift binary, so load IOKit's Mach-O image explicitly before resolving.
        let iokit = dlopen("/System/Library/Frameworks/IOKit.framework/IOKit", RTLD_LAZY)
        avCreate = dlsym(iokit, "IOAVServiceCreateWithService").map { unsafeBitCast($0, to: AVCreate.self) }
        avRead = dlsym(iokit, "IOAVServiceReadI2C").map { unsafeBitCast($0, to: AVI2C.self) }
        avWrite = dlsym(iokit, "IOAVServiceWriteI2C").map { unsafeBitCast($0, to: AVI2C.self) }
        let core = dlopen("/System/Library/Frameworks/CoreDisplay.framework/CoreDisplay", RTLD_LAZY | RTLD_LOCAL)
        displayInfo = dlsym(core, "CoreDisplay_DisplayCreateInfoDictionary").map {
            unsafeBitCast($0, to: (@convention(c) (CGDirectDisplayID) -> CFDictionary?).self)
        }
        let services = dlopen("/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices", RTLD_LAZY | RTLD_LOCAL)
        nativeBrightness = dlsym(services, "DisplayServicesGetBrightness").map {
            unsafeBitCast($0, to: (@convention(c) (CGDirectDisplayID, UnsafeMutablePointer<Float>) -> Int32).self)
        }
        rows = cachedRows()
    }

    // MARK: lifecycle
    /// The reconfiguration callback's user info. It holds the controller weakly, so a
    /// callback that outlives the controller (a missed removal, or one arriving while
    /// the last reference drops) reads nil instead of dereferencing freed memory.
    private final class CallbackTarget {
        weak var owner: DisplayController?
        init(owner: DisplayController) { self.owner = owner }
    }

    private static let displayReconfigured: CGDisplayReconfigurationCallBack = { _, _, context in
        guard let context else { return }
        let target = Unmanaged<CallbackTarget>.fromOpaque(context).takeUnretainedValue()
        guard let controller = target.owner else { return }
        DispatchQueue.main.async { controller.rescan() }
    }

    public func start() {
        lock.lock()
        guard !running else { lock.unlock(); return }
        running = true
        lock.unlock()

        installDisplayRegistrations()
        let discovery = Timer.scheduledTimer(withTimeInterval: 30, repeats: true) { [weak self] _ in self?.rescan() }
        RunLoop.main.add(discovery, forMode: .common)
        let system = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in self?.refreshSystemControls() }
        RunLoop.main.add(system, forMode: .common)
        lock.lock(); discoveryTimer = discovery; systemTimer = system; lock.unlock()

        rescan()
    }

    public func stop() {
        lock.lock()
        guard running else { lock.unlock(); return }
        running = false
        generation += 1
        let discovery = discoveryTimer, system = systemTimer
        discoveryTimer = nil; systemTimer = nil
        nativeSource = 0
        nativeLevel = -1
        lock.unlock()

        discovery?.invalidate()
        system?.invalidate()
        removeDisplayRegistrations()
        removeMediaKeyTap()
    }

    /// Registers the display-reconfiguration callback and the wake observer exactly once.
    /// Split out from `start()` so the register/remove pair can be tested without timers,
    /// IORegistry traversal or a live display.
    func installDisplayRegistrations() {
        lock.lock()
        guard displayCallbackContext == nil else { lock.unlock(); return }
        let box = Unmanaged.passRetained(CallbackTarget(owner: self)).toOpaque()
        displayCallbackContext = box
        lock.unlock()
        CGDisplayRegisterReconfigurationCallback(Self.displayReconfigured, box)
        let observer = NotificationCenter.default.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            self?.rescan()
        }
        lock.withLock { wakeObserver = observer }
    }

    /// Undoes `installDisplayRegistrations()`. Idempotent, so `stop()` and `deinit` can both
    /// call it; the box is released only after the system-side registration is gone.
    func removeDisplayRegistrations() {
        lock.lock()
        let box = displayCallbackContext
        let observer = wakeObserver
        displayCallbackContext = nil
        wakeObserver = nil
        lock.unlock()
        if let box {
            CGDisplayRemoveReconfigurationCallback(Self.displayReconfigured, box)
            Unmanaged<CallbackTarget>.fromOpaque(box).release()
        }
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    deinit {
        stop()
    }

    public var mediaKeysAuthorized: Bool { AXIsProcessTrusted() }

    public func refreshMediaKeyAuthorization() { refreshSystemControls() }

    public func authorizeMediaKeys() {
        guard !mediaKeysAuthorized else { refreshSystemControls(); return }
        // User action for this feature only. The system prompt registers the app in
        // Accessibility without requesting Input Monitoring or Bluetooth.
        let options = ["AXTrustedCheckOptionPrompt" as CFString: true] as CFDictionary
        if AXIsProcessTrustedWithOptions(options) { refreshSystemControls() }
    }

    public func refreshControls() {
        queue.async { self.controlErrors.removeAll() }
        rescan()
    }

    /// Why DDC works or not right now, so the UI can say more than "unavailable".
    public var ddcAvailability: DDCAvailability { lock.withLock { availability } }

    /// Classifies the transport before any display is looked at. Split out because it is
    /// the only part that does not need a matched route.
    private func baseAvailability(screenCount: Int) -> DDCAvailability {
        #if arch(x86_64)
        return .unsupportedArchitecture
        #else
        guard avCreate != nil, avRead != nil, avWrite != nil else { return .transportMissing }
        return screenCount == 0 ? .noExternalDisplay : .available
        #endif
    }

    private func publishAvailability(_ rows: [DisplayRow], screenCount: Int) {
        let base = baseAvailability(screenCount: screenCount)
        let resolved: DDCAvailability
        if base == .available, screenCount > 0, !rows.contains(where: { $0.hasDDCRoute }) {
            resolved = .noRoute
        } else {
            resolved = base
        }
        lock.withLock { availability = resolved }
    }

    // MARK: discovery
    public func rescan() {
        lock.lock()
        guard running else { lock.unlock(); return }
        generation += 1
        let currentGeneration = generation
        rows = rows.map { row in var copy = row; copy.scanning = true; return copy }
        lock.unlock()
        NotificationCenter.default.post(name: .batteryHarborDisplaysChanged, object: nil)

        let screens = connectedScreens()
        queue.async {
            let ports = self.displayChannels()
            var used = Set<Int>()
            var result: [DisplayRow] = []
            var newChannels: [String: DDCChannel] = [:]

            for screen in screens {
                let identity = screen["identity"] as? String ?? ""
                var candidates: [DDCChannel] = []
                for (index, port) in ports.enumerated() where !used.contains(index) {
                    if DDC.identitiesMatch(screen, port.identity) { candidates.append(port) }
                }
                var channel: DDCChannel?
                if candidates.count == 1 {
                    let matches = screens.filter { DDC.identitiesMatch($0, candidates[0].identity) }.count
                    if matches == 1 { channel = candidates[0] }
                } else if screens.count == 1, ports.count == 1, candidates.isEmpty {
                    let port = ports[0].identity
                    let anonymous = (port["name"] as? String ?? "").isEmpty
                        && (port["vendor"] as? NSNumber) == nil && (port["product"] as? NSNumber) == nil
                        && (port["serial"] as? NSNumber)?.intValue ?? 0 == 0
                        && (port["textSerial"] as? String ?? "").isEmpty
                    let screenLocation = screen["location"] as? String ?? ""
                    let portLocation = port["location"] as? String ?? ""
                    let conflict = !screenLocation.isEmpty && !portLocation.isEmpty && screenLocation != portLocation
                    if anonymous, !conflict { channel = ports[0] }
                }

                var row = DisplayRow(id: identity, name: screen["name"] as? String ?? "外接显示器",
                                     connected: true, mappingEnabled: false, scanning: false,
                                     brightness: nil, volume: nil, brightnessError: nil, volumeError: nil,
                                     status: "", updated: nil)
                if let channel, let index = ports.firstIndex(where: { $0 === channel }) {
                    used.insert(index)
                    row.hasDDCRoute = true
                    newChannels[identity] = channel
                    if let name = channel.identity["name"] as? String, !name.isEmpty { row.name = name }
                    row.brightness = channel.read(0x10)
                    row.volume = channel.read(0x62)
                    if let errors = self.controlErrors[identity] {
                        row.brightnessError = errors["brightness"]
                        row.volumeError = errors["volume"]
                    }
                    if row.brightness == nil && row.brightnessError == nil { row.brightnessError = "未取得有效读数 · 检查 DDC/CI 后刷新" }
                    if row.volume == nil && row.volumeError == nil { row.volumeError = "未取得有效读数 · 检查 DDC/CI 后刷新" }
                    if row.brightness != nil || row.volume != nil { row.updated = Date() }
                    row.status = (row.brightness != nil || row.volume != nil) ? "DDC 已读取"
                        : "DDC 无响应 · 请开启显示器 DDC/CI，检查线缆或转接器"
                    if let errors = self.controlErrors[identity], let first = errors.values.first { row.status = first }
                } else {
                    row.status = self.baseAvailability(screenCount: screens.count).explanation
                        ?? "未找到可唯一匹配的 DDC 通道 · 可尝试直连后刷新"
                }
                result.append(row)
            }
            self.lock.lock()
            guard self.running, currentGeneration == self.generation else { self.lock.unlock(); return }
            let choices = self.mappingChoices
            for index in result.indices { result[index].mappingEnabled = choices[result[index].id] ?? false }
            self.channels = newChannels
            self.rows = result
            self.lock.unlock()
            self.publishAvailability(result, screenCount: screens.count)
            self.persistAndNotify(result)
        }
    }

    /// Only persist finished scans / writes, never overwrite a newer in-memory scan here.
    private func persistAndNotify(_ rows: [DisplayRow]) {
        saveCache(rows)
        NotificationCenter.default.post(name: .batteryHarborDisplaysChanged, object: nil)
    }

    private func saveCache(_ rows: [DisplayRow]) {
        let encoded: [[String: Any]] = rows.map { row in
            var entry: [String: Any] = ["id": row.id, "name": row.name, "connected": row.connected,
                                        "mapping": row.mappingEnabled, "status": row.status]
            if let brightness = row.brightness { entry["brightness"] = brightness.current; entry["brightnessMax"] = brightness.maximum }
            if let volume = row.volume { entry["volume"] = volume.current; entry["volumeMax"] = volume.maximum }
            if let updated = row.updated { entry["updated"] = updated.timeIntervalSince1970 }
            return entry
        }
        UserDefaults.standard.set(encoded, forKey: "DisplayRowCache")
    }

    private func cachedRows() -> [DisplayRow] {
        guard let stored = UserDefaults.standard.array(forKey: "DisplayRowCache") as? [[String: Any]] else { return [] }
        return stored.compactMap { entry in
            guard let id = entry["id"] as? String else { return nil }
            func reply(_ prefix: String) -> DDC.Reply? {
                guard let current = (entry[prefix] as? NSNumber)?.intValue,
                      let max = (entry[prefix + "Max"] as? NSNumber)?.intValue, max > 0 else { return nil }
                return DDC.Reply(current: current, maximum: max)
            }
            return DisplayRow(id: id, name: entry["name"] as? String ?? "外接显示器",
                              connected: false,
                              mappingEnabled: (entry["mapping"] as? NSNumber)?.boolValue ?? false,
                              scanning: true, brightness: reply("brightness"), volume: reply("volume"),
                              brightnessError: nil, volumeError: nil,
                              status: entry["status"] as? String ?? "",
                              updated: (entry["updated"] as? NSNumber).map { Date(timeIntervalSince1970: $0.doubleValue) })
        }
    }

    public func setMapping(_ enabled: Bool, identity: String) {
        guard !identity.isEmpty else { return }
        var choices = mappingChoices
        choices[identity] = enabled
        UserDefaults.standard.set(choices, forKey: "MappedDisplays")
        lock.lock()
        rows = rows.map { row in var copy = row; if copy.id == identity { copy.mappingEnabled = enabled }; return copy }
        lock.unlock()
    }

    public func mappingEnabled(identity: String) -> Bool { mappingChoices[identity] ?? false }

    /// Prints what discovery found, for diagnosing DDC matching.
    public func debugDescription() -> String {
        var lines: [String] = []
        lines.append("screens:")
        for screen in connectedScreens() {
            lines.append("  " + String(describing: screen))
        }
        lines.append("symbols: create=\(avCreate != nil) read=\(avRead != nil) write=\(avWrite != nil)")
        lines.append("ports: \(displayChannels().count)")
        // Registry walk detail so a missing port can be explained rather than guessed.
        let root = IORegistryGetRootEntry(kIOMainPortDefault)
        var iterator = io_iterator_t()
        if IORegistryEntryCreateIterator(root, "IOService", IOOptionBits(kIORegistryIterateRecursively), &iterator) == KERN_SUCCESS {
            var index = 0
            while case let entry = IOIteratorNext(iterator), entry != 0 {
                defer { IOObjectRelease(entry) }
                index += 1
                var name = [CChar](repeating: 0, count: 128)
                IORegistryEntryGetName(entry, &name)
                let nodeName = String(cString: name)
                let conforms = IOObjectConformsTo(entry, "DCPAVServiceProxy") != 0
                if conforms || nodeName.contains("AppleCLCD") || nodeName.contains("MobileFramebuffer") || nodeName.contains("DCP") {
                    let location = (registryProperty(entry, "Location") as? String) ?? "-"
                    lines.append("  node[\(index)] \(nodeName) DCPAV=\(conforms) location=\(location)")
                }
            }
            IOObjectRelease(iterator)
        }
        IOObjectRelease(root)
        for port in displayChannels() {
            lines.append("  " + String(describing: port.identity))
        }
        return lines.joined(separator: "\n")
    }

    // MARK: writes
    public func setPercent(_ percent: Double, code: UInt8, identity: String) {
        guard percent.isFinite, code == 0x10 || code == 0x62, !identity.isEmpty else { return }
        let clamped = min(100, max(0, percent))
        lock.lock()
        let currentGeneration = generation
        lock.unlock()
        queue.async {
            let key = "\(identity)/\(code)"
            if self.pending[key] != nil { self.pending[key] = clamped; return }
            self.pending[key] = clamped
            self.queue.asyncAfter(deadline: .now() + 0.08) {
                let value = self.pending.removeValue(forKey: key)
                guard let value else { return }
                self.lock.lock()
                let row = currentGeneration == self.generation ? self.rows.first { $0.id == identity } : nil
                self.lock.unlock()
                guard let row, code == 0x10 ? row.controls.brightnessEnabled : row.controls.volumeEnabled else { return }
                let reply = code == 0x10 ? row.brightness : row.volume
                guard let reply else { return }
                self.apply(value, code: code, identity: identity, before: reply, generation: currentGeneration)
            }
        }
    }

    private func apply(_ percent: Double, code: UInt8, identity: String, before: DDC.Reply, generation: Int) {
        guard let channel = channels[identity], before.maximum > 0 else { return }
        let feature = code == 0x10 ? "brightness" : "volume"
        let target = UInt16((percent * Double(before.maximum) / 100).rounded())
        let sent = channel.write(code, value: target)
        var after = sent ? channel.read(code) : nil
        var verified = DDC.confirms(after, target: target, before: before)
        if sent, after != nil, !verified {
            usleep(100_000)
            after = channel.read(code)
            verified = DDC.confirms(after, target: target, before: before)
        }
        lock.lock()
        guard self.generation == generation else { lock.unlock(); return }
        var updated = rows
        if verified, let after {
            if let index = updated.firstIndex(where: { $0.id == identity }) {
                if code == 0x10 { updated[index].brightness = after } else { updated[index].volume = after }
                updated[index].status = "DDC 调节已确认"
                updated[index].updated = Date()
            }
            controlErrors[identity]?[feature] = nil
        } else {
            let reason = after == nil ? "DDC 写入或回读失败 · 请刷新后重试" : "显示器未应用目标值 · 请检查 HDR / 显示模式，刷新后重试"
            if let index = updated.firstIndex(where: { $0.id == identity }) {
                if code == 0x10 { updated[index].brightness = nil; updated[index].brightnessError = reason }
                else { updated[index].volume = nil; updated[index].volumeError = reason }
                updated[index].status = reason
            }
            var errors = controlErrors[identity] ?? [:]
            errors[feature] = reason
            controlErrors[identity] = errors
        }
        self.rows = updated
        lock.unlock()
        persistAndNotify(updated)
    }

    // MARK: media keys
    /// Idempotent and callable from any thread: the tap fields are guarded, and the
    /// CoreFoundation teardown happens after the lock is released.
    private func removeMediaKeyTap() {
        lock.lock()
        let tap = eventTap
        let source = eventSource
        eventTap = nil
        eventSource = nil
        consumedKeys.removeAll()
        lastTapAttempt = 0
        lock.unlock()
        guard tap != nil || source != nil else { return }
        if let tap {
            CGEvent.tapEnable(tap: tap, enable: false)
            if let source { CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes) }
            CFMachPortInvalidate(tap)
        }
    }

    private func refreshSystemControls() {
        lock.lock()
        let active = running
        let existingTap = eventTap
        let previousSource = nativeSource
        let previousLevel = nativeLevel
        lock.unlock()
        guard active else { return }
        let mapped = snapshot.filter { $0.mappingEnabled && $0.connected && $0.hasDDCRoute }
        guard !mapped.isEmpty else {
            if existingTap != nil { removeMediaKeyTap() }
            lock.withLock { nativeSource = 0; nativeLevel = -1 }
            return
        }
        // AX is needed only for the event tap, not for direct DDC or following the
        // built-in display slider. Never try to install it for an unconfigured control.
        let canForward = mapped.contains { $0.controls.brightnessEnabled || $0.controls.volumeEnabled } && mediaKeysAuthorized
        if !canForward, existingTap != nil { removeMediaKeyTap() }
        let now = CFAbsoluteTimeGetCurrent()
        let lastAttempt = lock.withLock { lastTapAttempt }
        if canForward, existingTap == nil, now - lastAttempt >= 2 {
            lock.withLock { lastTapAttempt = now }
            let systemDefined = CGEventType(rawValue: 14)!  // NX_SYSDEFINED
            let mask = CGEventMask(1 << systemDefined.rawValue)
            let tap = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
                                        eventsOfInterest: mask, callback: { proxy, type, event, context in
                guard let context else { return Unmanaged.passUnretained(event) }
                let controller = Unmanaged<DisplayController>.fromOpaque(context).takeUnretainedValue()
                return controller.handle(type: type, event: event)
            }, userInfo: Unmanaged.passUnretained(self).toOpaque())
            if let tap {
                let source = CFMachPortCreateRunLoopSource(nil, tap, 0)
                lock.lock()
                if let source, running {
                    eventTap = tap
                    eventSource = source
                    lock.unlock()
                    CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
                    CGEvent.tapEnable(tap: tap, enable: true)
                } else {
                    lock.unlock()
                    CFMachPortInvalidate(tap)
                }
            }
        }
        // Follow changes made with an existing native built-in slider.
        var source: CGDirectDisplayID = 0
        var level: Float = -1
        if let nativeBrightness {
            for screen in NSScreen.screens {
                guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { continue }
                let display = CGDirectDisplayID(number.uint32Value)
                guard CGDisplayIsBuiltin(display) != 0 else { continue }
                var value: Float = 0
                if nativeBrightness(display, &value) == 0, value.isFinite, value >= 0, value <= 1 {
                    source = display; level = value; break
                }
            }
        }
        if source != 0, source == previousSource, previousLevel >= 0, abs(level - previousLevel) > 0.002 {
            for row in mapped where row.controls.brightnessEnabled {
                setPercent(Double(level) * 100, code: 0x10, identity: row.id)
            }
        }
        lock.withLock { nativeSource = source; nativeLevel = level }
    }

    private var systemDefinedEvent: CGEventType { CGEventType(rawValue: 14)! }

    private func handle(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            let tap = lock.withLock { eventTap }
            if let tap, mediaKeysAuthorized { CGEvent.tapEnable(tap: tap, enable: true) }
            return Unmanaged.passUnretained(event)
        }
        guard type == systemDefinedEvent else { return Unmanaged.passUnretained(event) }
        guard let nsEvent = NSEvent(cgEvent: event), nsEvent.subtype.rawValue == 8 else { return Unmanaged.passUnretained(event) }
        let data = nsEvent.data1
        let key = Int((data >> 16) & 0xffff)
        let state = Int((data >> 8) & 0xff)
        if state == 0x0b {
            let wasConsumed = lock.withLock { consumedKeys.remove(key) != nil }
            return wasConsumed ? nil : Unmanaged.passUnretained(event)
        }
        guard state == 0x0a, let target = target(forKey: key) else { return Unmanaged.passUnretained(event) }
        lock.withLock { _ = consumedKeys.insert(key) }
        adjust(key: key, row: target)
        return nil
    }

    private func target(forKey key: Int) -> DisplayRow? {
        let mapped = snapshot.filter { $0.mappingEnabled && $0.connected && !$0.scanning }
        switch key {
        case 0, 1, 7:
            let audioName = defaultDisplayAudioName()
            let candidates = mapped.filter { $0.controls.volumeEnabled && DDC.nameKey($0.name) == DDC.nameKey(audioName) }
            return candidates.count == 1 ? candidates[0] : (mapped.count == 1 && mapped[0].controls.volumeEnabled ? mapped[0] : nil)
        case 2, 3:
            guard lock.withLock({ nativeSource }) == 0 else { return nil }
            let mouse = NSEvent.mouseLocation
            var selected = CGMainDisplayID()
            for screen in NSScreen.screens where screen.frame.contains(mouse) {
                if let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
                    selected = CGDirectDisplayID(number.uint32Value)
                }
                break
            }
            return mapped.first { $0.controls.brightnessEnabled && displayID(for: $0.id) == selected }
                ?? mapped.first { $0.controls.brightnessEnabled }
        default:
            return nil
        }
    }

    private func displayID(for identity: String) -> CGDirectDisplayID? {
        let screen = connectedScreens().first { $0["identity"] as? String == identity }
        guard let number = screen?["displayID"] as? NSNumber else { return nil }
        return CGDirectDisplayID(number.uint32Value)
    }

    private func adjust(key: Int, row: DisplayRow) {
        let code: UInt8 = (key == 2 || key == 3) ? 0x10 : 0x62
        let current = Double((code == 0x10 ? row.brightness : row.volume)?.percent ?? 0)
        var next = current
        switch key {
        case 7: next = current > 0 ? 0 : 50
        case 0, 2: next = min(100, current + 6.25)
        default: next = max(0, current - 6.25)
        }
        setPercent(next, code: code, identity: row.id)
    }

    private func defaultDisplayAudioName() -> String? {
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultOutputDevice,
                                                 mScope: kAudioObjectPropertyScopeGlobal,
                                                 mElement: kAudioObjectPropertyElementMain)
        var device = AudioDeviceID(0)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device) == noErr,
              device != 0 else { return nil }
        address.mSelector = kAudioDevicePropertyTransportType
        var transport: UInt32 = 0
        size = UInt32(MemoryLayout<UInt32>.size)
        guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, &transport) == noErr,
              transport == kAudioDeviceTransportTypeHDMI || transport == kAudioDeviceTransportTypeDisplayPort else { return nil }
        address = AudioObjectPropertyAddress(mSelector: kAudioObjectPropertyName,
                                             mScope: kAudioObjectPropertyScopeGlobal,
                                             mElement: kAudioObjectPropertyElementMain)
        var name: CFString?
        size = UInt32(MemoryLayout<CFString?>.size)
        guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, &name) == noErr, let name else { return nil }
        return name as String
    }

    // MARK: screens and ports
    private func connectedScreens() -> [[String: Any]] {
        var count: UInt32 = 0
        guard CGGetOnlineDisplayList(0, nil, &count) == .success, count > 0 else { return [] }
        var displays = [CGDirectDisplayID](repeating: 0, count: Int(count))
        guard CGGetOnlineDisplayList(count, &displays, &count) == .success else { return [] }
        var result: [[String: Any]] = []
        for display in displays.prefix(Int(count)) {
            if CGDisplayIsBuiltin(display) != 0 || CGDisplayVendorNumber(display) == 0x610 { continue }
            let info = displayInfo?(display) as? [String: Any] ?? [:]
            let key = CGDisplayCreateUUIDFromDisplayID(display).map { CFUUIDCreateString(nil, $0.takeRetainedValue()) as String } ?? "session-\(display)"
            let names = info["DisplayProductName"] as? [String: String] ?? [:]
            let edid = DDC.edidIdentity(info["IODisplayEDID"] as? Data)
            result.append([
                "identity": "display:" + key,
                "displayID": display,
                "name": names["en_US"] ?? names.values.first ?? edid?.name ?? "外接显示器",
                "vendor": CGDisplayVendorNumber(display),
                "product": CGDisplayModelNumber(display),
                "serial": CGDisplaySerialNumber(display),
                "location": info["IODisplayLocation"] as? String ?? "",
                "textSerial": edid?.textSerial ?? "",
            ])
        }
        return result
    }

    private func displayChannels() -> [DDCChannel] {
        guard let avCreate, let avRead, let avWrite else { return [] }
        var channels: [DDCChannel] = []
        let root = IORegistryGetRootEntry(kIOMainPortDefault)
        var iterator = io_iterator_t()
        guard IORegistryEntryCreateIterator(root, "IOService", IOOptionBits(kIORegistryIterateRecursively), &iterator) == KERN_SUCCESS else {
            IOObjectRelease(root)
            return []
        }
        var metadata: [String: Any] = [:]
        while case let entry = IOIteratorNext(iterator), entry != 0 {
            defer { IOObjectRelease(entry) }
            var name = [CChar](repeating: 0, count: 128)
            IORegistryEntryGetName(entry, &name)
            let entryName = String(cString: name)
            if entryName.contains("AppleCLCD2") || entryName.contains("IOMobileFramebufferShim") {
                metadata = registryIdentity(entry)
            }
            if IOObjectConformsTo(entry, "DCPAVServiceProxy") != 0,
               registryProperty(entry, "Location") as? String == "External" {
                if let service = avCreate(kCFAllocatorDefault, entry) {
                    channels.append(DDCChannel(service: service, identity: metadata,
                                               read: avRead, write: avWrite))
                }
                metadata = [:]
            }
        }
        IOObjectRelease(iterator)
        IOObjectRelease(root)
        return channels
    }

    private func registryProperty(_ entry: io_registry_entry_t, _ key: String) -> Any? {
        IORegistryEntryCreateCFProperty(entry, key as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue()
    }

    private func registryIdentity(_ entry: io_registry_entry_t) -> [String: Any] {
        var identity: [String: Any] = [:]
        if let attributes = registryProperty(entry, "DisplayAttributes") as? [String: Any],
           let product = attributes["ProductAttributes"] as? [String: Any] {
            if let name = product["ProductName"] as? String { identity["name"] = name }
            if let serial = product["SerialNumber"] as? NSNumber { identity["serial"] = serial }
            if let text = product["AlphanumericSerialNumber"] as? String { identity["textSerial"] = text }
        }
        if let edid = DDC.edidIdentity(registryProperty(entry, "IODisplayEDID") as? Data) {
            if let name = edid.name { identity["name"] = name }
            if let serial = edid.serial { identity["serial"] = serial }
            if let text = edid.textSerial { identity["textSerial"] = text }
        }
        var path = [CChar](repeating: 0, count: 512)
        if IORegistryEntryGetPath(entry, "IOService", &path) == KERN_SUCCESS {
            identity["location"] = String(cString: path)
        }
        return identity
    }
}

/// One DDC/CI transport (IOAVService). Reads and writes are serialised by the controller queue.
final class DDCChannel {
    typealias ReadFn = @convention(c) (CFTypeRef?, UInt32, UInt32, UnsafeMutableRawPointer?, UInt32) -> IOReturn
    private let service: CFTypeRef
    let identity: [String: Any]
    private let readFn: ReadFn
    private let writeFn: ReadFn
    private var lastOperation: CFAbsoluteTime = 0

    init(service: CFTypeRef, identity: [String: Any], read: @escaping ReadFn, write: @escaping ReadFn) {
        self.service = service
        self.identity = identity
        self.readFn = read
        self.writeFn = write
    }

    private func gap(_ minimum: Double = 0.05) {
        let remaining = minimum - (CFAbsoluteTimeGetCurrent() - lastOperation)
        if remaining > 0 { usleep(useconds_t(remaining * 1_000_000)) }
    }

    private func exchange(_ packet: Data, reply: UnsafeMutableRawPointer?, length: Int) -> Bool {
        gap()
        var payload = [UInt8](packet.dropFirst())
        if reply != nil, !payload.isEmpty { payload[payload.count - 1] ^= 0x51 }
        let wrote = writeFn(service, 0x37, 0x51, &payload, UInt32(payload.count)) == KERN_SUCCESS
        var ok = wrote
        if wrote, let reply, length > 0 {
            usleep(50_000)   // MCCS asks for 40-200 ms before reading the reply.
            ok = readFn(service, 0x37, 0, reply, UInt32(length)) == KERN_SUCCESS
        }
        lastOperation = CFAbsoluteTimeGetCurrent()
        return ok
    }

    /// Slow panels drop the first OUT report, so each attempt writes twice before reading,
    /// and attempts back off instead of hammering a fixed 50 ms.
    /// See MonitorControl's `numOfWriteCycles` and ddcutil's dynamic sleep multiplier.
    private static let attemptBackoff: [useconds_t] = [20_000, 50_000, 100_000, 200_000]

    func read(_ code: UInt8) -> DDC.Reply? {
        readGraded(code)?.reply
    }

    /// Reads with the graded parser. A `checksumWaived` reading is only trusted when an
    /// immediate repeat returns the same value: without a working checksum, two agreeing
    /// reads are the only evidence the value is not noise.
    func readGraded(_ code: UInt8) -> DDC.ParsedReply? {
        var waived: DDC.ParsedReply?
        for attempt in 0..<5 {
            if attempt > 0 {
                usleep(Self.attemptBackoff[min(attempt - 1, Self.attemptBackoff.count - 1)])
            }
            var reply = [UInt8](repeating: 0, count: 11)
            let length = reply.count
            let packet = DDC.request(code: code, value: nil)
            // Two write cycles per attempt: the first OUT is frequently swallowed.
            _ = exchange(packet, reply: nil, length: 0)
            let ok = reply.withUnsafeMutableBytes { raw in
                exchange(packet, reply: raw.baseAddress, length: length)
            }
            guard ok, let parsed = DDC.parse(Data(reply), code: code) else { continue }
            guard parsed.strictness == .checksumWaived else { return parsed }
            if let previous = waived, previous.reply == parsed.reply { return parsed }
            waived = parsed
        }
        return nil
    }

    func write(_ code: UInt8, value: UInt16) -> Bool {
        // Match the read path: a single OUT is unreliable on slow panels.
        let packet = DDC.request(code: code, value: value)
        return exchange(packet, reply: nil, length: 0) || exchange(packet, reply: nil, length: 0)
    }
}

public extension Notification.Name {
    static let batteryHarborDisplaysChanged = Notification.Name("app.batteryharbor.displays")
}