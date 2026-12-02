import Foundation
import Combine

/// macOS exposes AirPods/Beats battery levels through `system_profiler`, including the
/// case and each earbud. Standard BLE battery scanning cannot see these Apple services,
/// so this is a separate, low-frequency source merged into the Bluetooth list.
@MainActor
final class AppleBatteryScanner: ObservableObject {
    @Published private(set) var devices: [UIDevice] = []
    static let interval: TimeInterval = 120
    private var timer: Timer?
    private var inFlight = false
    private var generation = 0

    func start() {
        guard timer == nil else { return }
        refresh()
        // `system_profiler` is a subprocess, so it runs on a slow cadence: Apple audio levels
        // move by a few percent an hour, and the BLE path covers everything else.
        let timer = Timer(timeInterval: Self.interval, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    func stop() {
        guard let timer else { return }
        timer.invalidate()
        self.timer = nil
        generation += 1
        if !devices.isEmpty { devices = [] }
    }

    func refresh() {
        guard !inFlight else { return }
        inFlight = true
        let attempt = generation
        let started = Date()
        Task.detached(priority: .utility) {
            let data = Self.profilerData()
            await MainActor.run {
                self.inFlight = false
                guard self.generation == attempt else {
                    if self.timer != nil { self.refresh() }
                    return
                }
                self.devices = Self.parse(data, at: started)
            }
        }
    }

    private nonisolated static func profilerData() -> Data? {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/system_profiler")
        process.arguments = ["SPBluetoothDataType", "-json"]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
            let data = pipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            return process.terminationStatus == 0 ? data : nil
        } catch {
            return nil
        }
    }

    private static func percent(_ raw: Any?) -> Int? {
        guard let string = raw as? String else { return nil }
        let digits = string.filter(\.isNumber)
        guard let value = Int(digits), (0...100).contains(value) else { return nil }
        return value
    }

    static func parse(_ data: Data?, at stamp: Date = Date()) -> [UIDevice] {
        guard let data,
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let sections = root["SPBluetoothDataType"] as? [[String: Any]] else {
            return []
        }
        var result: [String: UIDevice] = [:]
        for section in sections {
            for key in ["device_connected", "device_not_connected"] {
                guard let entries = section[key] as? [[String: Any]] else { continue }
                for entry in entries {
                    for (name, raw) in entry {
                        guard let info = raw as? [String: Any] else { continue }
                        let left = percent(info["device_batteryLevelLeft"])
                        let right = percent(info["device_batteryLevelRight"])
                        let caseLevel = percent(info["device_batteryLevelCase"])
                        let main = percent(info["device_batteryLevel"])
                        let values = [left, right, caseLevel].compactMap { $0 }
                        guard !values.isEmpty || main != nil else { continue }

                        var parts: [String] = []
                        if let left { parts.append("L \(left)%") }
                        if let right { parts.append("R \(right)%") }
                        if let caseLevel { parts.append("盒 \(caseLevel)%") }
                        if parts.isEmpty, let main { parts.append("\(main)%") }
                        let headline = values.min() ?? main ?? 0
                        let address = (info["device_address"] as? String).flatMap { $0.isEmpty ? nil : $0 }
                        let connected = key == "device_connected"
                        let id = "apple:" + (address ?? name)
                        result[id] = UIDevice(
                            id: id,
                            kind: .bluetooth,
                            name: name,
                            category: "Headset",
                            status: connected ? "已连接 · 系统蓝牙" : "未连接 · 系统蓝牙",
                            percent: headline,
                            charging: nil,
                            full: nil,
                            fresh: connected,
                            connected: connected,
                            mapped: false,
                            selectable: false,
                            updated: stamp,
                            brightness: nil,
                            volume: nil,
                            brightnessEnabled: false,
                            volumeEnabled: false,
                            scanning: false,
                            batteryDetail: parts.joined(separator: " · "),
                            earbuds: values.isEmpty ? nil : EarbudLevels(left: left, right: right),
                            runtimeEligible: address != nil
                        )
                    }
                }
            }
        }
        return result.values.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }
}
