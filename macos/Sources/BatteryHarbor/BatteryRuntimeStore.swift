import Foundation
import BatteryHarborCore

enum DeviceRuntime: Equatable {
    case learning, variable
    case estimate(hours: Double, part: String? = nil, reported: Bool = false)

    var label: String? {
        guard case let .estimate(hours, part, _) = self else { return nil }
        let step: Double = hours > 48 ? 6 : 1
        guard let rounded = Int(exactly: (hours / step).rounded() * step) else { return nil }
        let duration = hours < 1 ? "不到 1 小时" : "约 \(rounded) 小时"
        return part.map { "\($0)\(duration)" } ?? duration
    }

    var detail: String {
        switch self {
        case .learning: return "正在学习续航，等待更多电量变化。"
        case .variable: return "最近耗电速度变化较大，暂缓估算续航。"
        case let .estimate(_, _, reported):
            return "\(label ?? "")。\(reported ? "设备报告的预计续航。" : "按近期连接这台 Mac 时的耗电速度估算。")"
        }
    }
}

struct EarbudLevels: Equatable {
    let left: Int?
    let right: Int?
}

/// Receives sensor publications on the main actor. The UI timer only looks up a result.
@MainActor
final class BatteryRuntimeStore {
    enum Source: String, Codable { case receiver, ble, apple }
    private enum Part: String, Codable { case device, left, right }
    private struct Key: Hashable, Codable {
        let source: Source
        let id: String
        let part: Part
    }
    private struct Record: Codable {
        let product: String?
        let updated: Date
        let summary: DischargeEstimator.Summary
    }
    private struct Archive: Codable {
        let algorithmVersion: Int
        let records: [Key: Record]
    }
    // The storage key versions the encoding; changing the inference policy can
    // separately migrate or drop incompatible aggregates in this archive.
    static let storageKey = "PeripheralRuntimeSummary.v1"
    private let defaults: UserDefaults
    private var records: [Key: Record] = [:]
    private var active: [Key: (product: String?, model: DischargeEstimator)] = [:]
    private var results: [Source: [String: (Date, DeviceRuntime)]] = [:]
    private var dirty = false
    private var acceptAfter = Date.distantPast

    init(defaults: UserDefaults, now: Date = Date()) {
        self.defaults = defaults
        if let data = defaults.data(forKey: Self.storageKey),
           let archive = try? PropertyListDecoder().decode(Archive.self, from: data),
           archive.algorithmVersion == DischargeEstimator.Policy.version {
            records = archive.records.filter { now.timeIntervalSince($0.value.updated) < 90 * 86_400 }
            dirty = records.count != archive.records.count
            flush()
        }
    }

    func update(_ devices: [UIDevice], source: Source, maxGap: TimeInterval,
                deleted: [String: Bool], now: Date = Date()) {
        var seen = Set<Key>()
        var output: [String: (Date, DeviceRuntime)] = [:]
        var checkpoint = false
        for device in devices {
            guard deleted[device.id] == nil, device.runtimeEligible,
                  let percent = device.currentBatteryPercent, let stamp = device.updated,
                  stamp > acceptAfter, stamp <= now, device.chargeIndicator == nil else { continue }
            let hardware = device.reportedTime.flatMap { time in
                time.updated > acceptAfter && time.isFresh(at: now) ? time : nil
            }
            guard hardware?.charging != true else { continue }
            let product = source == .receiver ? device.name : nil
            func sample(_ level: Int?, part: Part) -> DeviceRuntime? {
                guard let level, (0...100).contains(level) else { return nil }
                let key = Key(source: source, id: device.id, part: part)
                seen.insert(key)
                if let previous = active[key], previous.product != product { active.removeValue(forKey: key) }
                if let saved = records[key], saved.product != product {
                    records.removeValue(forKey: key)
                    active.removeValue(forKey: key)
                    dirty = true
                    checkpoint = true
                }
                var model = active[key]?.model ?? DischargeEstimator(summary: records[key]?.summary ?? .init())
                let before = model.summary
                let forecast = model.observe(percent: level, at: stamp, charging: device.charging,
                                             full: device.full, quantum: device.percentStep, maxGap: maxGap,
                                             connectedSince: device.sampledSince)
                if before != model.summary {
                    records[key] = Record(product: product, updated: stamp, summary: model.summary)
                    dirty = true
                }
                checkpoint = checkpoint || model.completedInterval
                active[key] = (product, model)
                switch forecast {
                case let .hours(hours): return .estimate(hours: hours)
                case .learning: return .learning
                case .variable: return .variable
                case .unavailable: return nil
                }
            }
            let value: DeviceRuntime?
            if let ears = device.earbuds {
                let left = sample(ears.left, part: .left)
                let right = sample(ears.right, part: .right)
                value = Self.earbudRuntime(left: left, right: right)
            } else {
                let local = sample(percent, part: .device)
                if let minutes = hardware?.minutes {
                    value = .estimate(hours: Double(minutes) / 60, reported: true)
                } else { value = local }
            }
            if let value { output[device.id] = (stamp, value) }
        }
        for key in active.keys where key.source == source && !seen.contains(key) { active.removeValue(forKey: key) }
        results[source] = output
        if checkpoint { flush() }
    }

    private static func earbudRuntime(left: DeviceRuntime?, right: DeviceRuntime?) -> DeviceRuntime? {
        switch (left, right) {
        case let (.estimate(l, _, _), .estimate(r, _, _)): return .estimate(hours: min(l, r), part: "双耳")
        case let (.estimate(h, _, _), _): return .estimate(hours: h, part: "左耳")
        case let (_, .estimate(h, _, _)): return .estimate(hours: h, part: "右耳")
        case (.variable, _), (_, .variable): return .variable
        default: return left ?? right
        }
    }

    func result(for device: UIDevice, source: Source) -> DeviceRuntime? {
        guard device.currentBatteryPercent != nil, device.chargeIndicator == nil,
              let (stamp, result) = results[source]?[device.id], stamp == device.updated else { return nil }
        return result
    }

    func interrupt(acceptNewerThan stamp: Date) {
        active.removeAll()
        results.removeAll()
        acceptAfter = stamp
        flush()
    }

    func forget(_ id: String) {
        active = active.filter { $0.key.id != id }
        for source in results.keys { results[source]?.removeValue(forKey: id) }
        let oldCount = records.count
        records = records.filter { $0.key.id != id }
        dirty = dirty || records.count != oldCount
        flush()
    }

    func flush() {
        guard dirty else { return }
        if records.isEmpty {
            defaults.removeObject(forKey: Self.storageKey)
        } else {
            let archive = Archive(algorithmVersion: DischargeEstimator.Policy.version, records: records)
            guard let data = try? PropertyListEncoder().encode(archive) else { return }
            defaults.set(data, forKey: Self.storageKey)
        }
        dirty = false
    }
}
