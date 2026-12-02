import Foundation
import IOKit.hid

/// A single, already-rendered allowlisted report. The bytes written after confirmation are
/// the same ones that were shown, not a second capture. No file is created by previewing.
public struct ReceiverSupportPreview: Sendable {
    public let json: Data

    fileprivate init(report: ReceiverSupportReport) throws {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        var json = try encoder.encode(report)
        json.append(0x0a)
        self.json = json
    }

    /// A support export never replaces an existing file (including a symlink).
    public func writeNewFile(to url: URL) throws {
        try json.write(to: url, options: .withoutOverwriting)
    }
}

/// USB receiver support only. This never creates a Bluetooth manager, display controller,
/// persistent preference store or system power source.
public enum ReceiverSupport {
    public struct Candidate: Sendable {
        public let vidPid: String
        public let count: Int
    }

    public enum SelectionError: LocalizedError, Equatable {
        case invalidVIDPID, notFound, ambiguous, unknownLocation, tooManyInterfaces, invalidSlot, ambiguousInterfaces

        public var errorDescription: String? {
            switch self {
            case .invalidVIDPID: return "请用 4 位十六进制 VID:PID（例如 046d:c53f）。"
            case .notFound: return "没有找到这个 VID:PID 的 USB 接收器。"
            case .ambiguous: return "检测到多个同型号 USB 设备。请只留下要报告的那个，再重试。"
            case .unknownLocation: return "无法区分该接收器的 USB 位置，不能安全地生成单设备报告。"
            case .tooManyInterfaces: return "这个接收器的接口过多，无法生成有界的诊断报告。"
            case .invalidSlot: return "Logitech 接收器请指定 1–6 号槽；其他接收器使用 0。省略槽号仅预览接口。"
            case .ambiguousInterfaces: return "多个接口符合电量协议。请省略槽号，仅导出接口元数据。"
            }
        }
    }

    public static func list() -> [Candidate] { list(source: .system(rawLogging: false)) }

    public static func preview(vidPid: String, slot: UInt8?, appVersion: String) throws -> ReceiverSupportPreview {
        try preview(vidPid: vidPid, slot: slot, appVersion: appVersion, source: .system(rawLogging: false))
    }

    static func list(source: ReceiverSource) -> [Candidate] {
        let endpoints = source.enumerate().filter { $0.info.isUSB }
        let byModel = Dictionary(grouping: endpoints, by: { model(of: $0.info) })
        return byModel.keys.sorted().compactMap { model in
            guard let endpoints = byModel[model],
                  endpoints.contains(where: { ReceiverTable.profile(for: $0.info) != nil || ReceiverTable.looksLikeReceiver($0.info) }) else { return nil }
            return Candidate(vidPid: model, count: Set(endpoints.map { $0.info.locationID }).count)
        }
    }

    static func preview(vidPid: String, slot: UInt8?, appVersion: String,
                        source: ReceiverSource, clock: ReceiverClock = .system) throws -> ReceiverSupportPreview {
        let vidPid = try parseModel(vidPid)
        let endpoints = source.enumerate().filter { $0.info.isUSB && model(of: $0.info) == vidPid }
        guard !endpoints.isEmpty else { throw SelectionError.notFound }
        let locations = Set(endpoints.map { $0.info.locationID })
        guard !locations.contains(0) else { throw SelectionError.unknownLocation }
        guard locations.count == 1 else { throw SelectionError.ambiguous }
        guard endpoints.count <= 32 else { throw SelectionError.tooManyInterfaces }

        // Like the engine, prefer a vendor protocol to the standard-HID fallback. Unlike
        // normal polling, a support probe won't choose between equally plausible interfaces.
        let profiles = endpoints.map { ReceiverTable.profile(for: $0.info) }
        let layouts = endpoints.map { SupportReportShape.summarize($0.info.reportDescriptor) }
        let matches = profiles.indices.filter { profiles[$0] != nil }
        let vendorMatches = matches.filter { profiles[$0]?.kind != .standardHID }
        let preferredMatches = vendorMatches.isEmpty ? matches : vendorMatches
        let primary = preferredMatches.count == 1 ? preferredMatches[0] : nil
        let preferred = primary.flatMap { profiles[$0]?.kind }
        let access = source.inputAccess()
        let result: ReceiverSupportReport.Reading?
        if let slot {
            guard preferredMatches.count <= 1 else { throw SelectionError.ambiguousInterfaces }
            guard preferred == .logitech ? (1...6).contains(slot) : slot == 0 else {
                throw SelectionError.invalidSlot
            }
            let probeEndpoints: [ReceiverEndpoint]
            if let primary, let preferred {
                probeEndpoints = try verifiedEndpoints(endpoints, layouts: layouts, primary: primary, kind: preferred)
            } else {
                probeEndpoints = []
            }
            if let receiver = probeEndpoints.first {
                let scope = ReceiverSource(enumerate: { probeEndpoints }, inputAccess: { access })
                let engine = BatteryEngine(source: scope, preferences: ReceiverPreferences(defaults: DiscardedPreferences()),
                                           publisher: DiscardedPowerSources(), clock: clock, supportSlot: slot)
                result = engine.captureSupportReading(physical: receiver.info.physicalID, slot: slot)
            } else {
                result = .init(slot: slot, outcome: .notSupported, peripheralLink: .unconfirmed,
                               availability: .unavailable, issue: .unsupportedProtocol)
            }
        } else {
            result = nil
        }

        // Only the properties explicitly projected below can get into JSON. Raw input reports,
        // descriptors and all strings supplied by the device/host are excluded.
        let os = ProcessInfo.processInfo.operatingSystemVersion
        let report = ReceiverSupportReport(
            appVersion: numericVersion(appVersion), macOS: "\(os.majorVersion).\(os.minorVersion).\(os.patchVersion)",
            vidPid: vidPid, inputMonitoring: .init(access), matchedProtocol: preferred?.rawValue,
            interfaces: endpoints.indices.map { index in
                let info = endpoints[index].info
                let profile = profiles[index]
                return .init(interfaceNumber: info.interfaceNumber.flatMap(UInt8.init(exactly:)),
                             usagePage: info.usagePage, usage: info.usage,
                             matchedProtocol: profile?.kind.rawValue,
                             standardLogicalMaximum: profile?.standard?.logicalMax,
                             reports: layouts[index])
            }, reading: result)
        return try ReceiverSupportPreview(report: report)
    }

    private static func verifiedEndpoints(_ endpoints: [ReceiverEndpoint], layouts: [[SupportReportShape]?],
                                          primary: Int, kind: ReceiverKind) throws -> [ReceiverEndpoint] {
        guard let reports = layouts[primary], !reports.isEmpty else { return [] }
        let receiver = endpoints[primary]
        if kind == .logitech {
            // The app's legacy matcher accepts a receiver name. A probe requires a genuine
            // short HID++ output and a matching short or long input layout instead of a name.
            let shortOutput = SupportReportShape(direction: .output, reportID: 0x10, payloadBits: 6 * 8)
            let shortInput = SupportReportShape(direction: .input, reportID: 0x10, payloadBits: 6 * 8)
            let longInput = SupportReportShape(direction: .input, reportID: 0x11, payloadBits: 19 * 8)
            guard reports.contains(shortOutput), reports.contains(shortInput) || reports.contains(longInput) else { return [] }
        }
        if kind == .asusOmni {
            let secondary = endpoints.indices.filter { ReceiverTable.isASUSOmniBatteryInterface(endpoints[$0].info) }
            guard secondary.count <= 1 else { throw SelectionError.ambiguousInterfaces }
            guard let index = secondary.first, layouts[index]?.isEmpty == false else { return [] }
            return [receiver, endpoints[index]]
        }
        return [receiver]
    }

    private static func model(of info: HIDDeviceInfo) -> String {
        String(format: "%04x:%04x", info.vendorID, info.productID)
    }

    private static func parseModel(_ text: String) throws -> String {
        let parts = text.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 2, parts.allSatisfy({ part in
            part.utf8.count == 4 && part.utf8.allSatisfy { (48...57).contains($0) || (65...70).contains($0) || (97...102).contains($0) }
        }) else { throw SelectionError.invalidVIDPID }
        return text.lowercased()
    }

    private static func numericVersion(_ text: String) -> String? {
        let parts = text.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 3, parts.allSatisfy({ part in
            (1...5).contains(part.utf8.count) && part.utf8.allSatisfy { (48...57).contains($0) }
        }) else { return nil }
        return text
    }

    private struct DiscardedPreferences: PreferenceValues {
        func object(forKey key: String) -> Any? { nil }
        func set(_ value: Any?, forKey key: String) {}
    }

    private struct DiscardedPowerSources: ReceiverPowerSourceSink {
        func publish(identity: String, name: String, category: String, reading: BatteryReading) -> Bool { false }
        func withdraw(identity: String) {}
    }
}

/// Schema version 1. Only typed, bounded metadata and a single slot's result are shareable.
struct ReceiverSupportReport: Encodable {
    let schemaVersion = 1
    let connection = "usbReceiver"
    let appVersion: String?
    let macOS: String
    let vidPid: String
    let inputMonitoring: InputMonitoring
    let matchedProtocol: String?
    let interfaces: [Interface]
    let reading: Reading?

    enum InputMonitoring: String, Encodable {
        case granted, denied, unknown

        init(_ access: IOHIDAccessType) {
            switch access {
            case kIOHIDAccessTypeGranted: self = .granted
            case kIOHIDAccessTypeDenied: self = .denied
            default: self = .unknown
            }
        }
    }

    struct Interface: Encodable {
        let interfaceNumber: UInt8?
        let usagePage: UInt16
        let usage: UInt16
        let matchedProtocol: String?
        let standardLogicalMaximum: Int?
        let reports: [SupportReportShape]?
    }

    struct Reading: Encodable {
        enum Outcome: String, Encodable { case completed, budgetLimited, notSupported }
        let slot: UInt8
        let outcome: Outcome
        let peripheralLink: WirelessPeripheralLink
        let availability: WirelessReadingAvailability
        let issue: WirelessReadIssue?
        var percent: Int? = nil
        var charging: Bool? = nil
        var full: Bool? = nil
        var approximate: Bool? = nil
    }
}
