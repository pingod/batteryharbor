import Foundation

/// One match rule from `Devices/*.devices`.
///
/// The table is data, compiled into the binary by `scripts/device_registry.py`; there is no
/// file I/O at runtime and no parsing that can fail on a user's machine. Adding a device is
/// editing a record, not editing the engine.
public struct DeviceRecord: Sendable, Equatable {
    public var id: String
    public var protocolID: ReceiverKind
    /// A `peer` record describes the interface a parent record's driver reaches through,
    /// rather than a device shown on its own.
    public var role: Role = .battery
    public var name: String?
    public var category: String?
    public var transaction: UInt8?
    public var reportID: UInt8?
    public var payloadLength: Int?
    public var slots: Int?
    public var inputReports: [UInt32] = []
    /// The record whose driver opens this interface.
    public var peer: String?
    public var match: MatchSpec
    /// Which hardware and fixture proved this record works. Required by the generator.
    public var verified: String
    public var note: String?

    public enum Role: String, Sendable { case battery, peer }

    public init(id: String, protocolID: ReceiverKind, role: Role = .battery,
                name: String? = nil, category: String? = nil,
                transaction: UInt8? = nil, reportID: UInt8? = nil, payloadLength: Int? = nil,
                slots: Int? = nil, inputReports: [UInt32] = [], peer: String? = nil,
                verified: String, note: String? = nil, match: MatchSpec) {
        self.id = id; self.protocolID = protocolID; self.role = role
        self.name = name; self.category = category
        self.transaction = transaction; self.reportID = reportID; self.payloadLength = payloadLength
        self.slots = slots; self.inputReports = inputReports; self.peer = peer
        self.match = match; self.verified = verified; self.note = note
    }
}

/// What a rule requires of a device. Every field that is set must hold; a device satisfies two
/// rules in this list only through report shapes, which is why the generator rejects rules
/// that could both match but disagree on the protocol.
public struct MatchSpec: Sendable, Equatable {
    public var vids: [UInt16] = []
    /// Empty with `anyPID` set means "any product with this vendor prefix".
    public var pids: [UInt16] = []
    public var anyPID = false
    public var usagePage: UInt16?
    public var usage: UInt16?
    public var interfaceNumber: Int?
    /// Glob over the product string, matched case-insensitively. Never sufficient on its own:
    /// the generator requires an ID or `requiresVendorCollection` alongside it.
    public var productGlob: String?
    /// The descriptor declares at least one vendor usage page (0xFF00–0xFFFF).
    public var requiresVendorCollection = false
    /// A real USB port rather than a synthesised entry. The value itself changes with the
    /// port, so only its presence participates in matching.
    public var requiresLocation = false
    /// Byte signatures that must all appear in the report descriptor.
    public var descriptorSignatures: [Data] = []
    /// Report shapes that must all exist (report ID, main item tag, payload length).
    public var shapes: [ReportShape] = []

    public init(vids: [UInt16] = [], pids: [UInt16] = [], anyPID: Bool = false,
                usagePage: UInt16? = nil, usage: UInt16? = nil, interfaceNumber: Int? = nil,
                productGlob: String? = nil, requiresVendorCollection: Bool = false,
                requiresLocation: Bool = false, descriptorSignatures: [Data] = [],
                shapes: [ReportShape] = []) {
        self.vids = vids; self.pids = pids; self.anyPID = anyPID
        self.usagePage = usagePage; self.usage = usage
        self.interfaceNumber = interfaceNumber; self.productGlob = productGlob
        self.requiresVendorCollection = requiresVendorCollection
        self.requiresLocation = requiresLocation
        self.descriptorSignatures = descriptorSignatures; self.shapes = shapes
    }

    public struct ReportShape: Sendable, Equatable {
        public var reportID: UInt8
        /// Main item tag: 8 = Input, 9 = Output, 11 = Feature.
        public var mainTag: UInt8
        public var payloadLength: Int

        public init(reportID: UInt8, mainTag: UInt8, payloadLength: Int) {
            self.reportID = reportID; self.mainTag = mainTag; self.payloadLength = payloadLength
        }
    }

    /// The first unmet requirement, in the order a person would ask about them. `nil` means
    /// the device satisfies the whole rule. `--probe decide` prints this verbatim so a report
    /// says why a device was *not* recognised instead of leaving it to guesswork.
    public func unmetRequirement(for device: HIDDeviceInfo) -> String? {
        if !vids.isEmpty, !vids.contains(device.vendorID) {
            return "MatchUsb: vendor \(hex4(device.vendorID)) not in \(vids.map(hex4).joined(separator: ","))"
        }
        if !anyPID, !pids.isEmpty, !pids.contains(device.productID) {
            return "MatchUsb: product \(hex4(device.productID)) not in \(pids.map(hex4).joined(separator: ","))"
        }
        if let usagePage, usagePage != device.usagePage {
            return "MatchUsagePage: want \(hex4(usagePage)), got \(hex4(device.usagePage))"
        }
        if let usage, usage != device.usage {
            return "MatchUsage: want \(hex4(usage)), got \(hex4(device.usage))"
        }
        if let interfaceNumber, interfaceNumber != device.interfaceNumber {
            return "MatchInterface: want \(interfaceNumber), got \(device.interfaceNumber.map(String.init) ?? "none")"
        }
        if requiresLocation, device.locationID == 0 {
            return "MatchLocationNonZero: device has no location ID"
        }
        if let productGlob {
            let name = device.product ?? ""
            if !Self.glob(productGlob, matches: name) {
                return "MatchProduct: '\(productGlob)' does not match '\(name)'"
            }
        }
        if requiresVendorCollection, !ReceiverTable.hasVendorCollection(device.reportDescriptor) {
            return "MatchVendorCollection: descriptor declares no vendor usage page"
        }
        for signature in descriptorSignatures where device.reportDescriptor.range(of: signature) == nil {
            return "MatchDescriptor: signature \(signature.map { String(format: "%02x", $0) }.joined()) missing"
        }
        for shape in shapes where !HIDReportMatcher.matches(device.reportDescriptor,
                                                            reportID: shape.reportID,
                                                            mainTag: shape.mainTag,
                                                            payloadLength: shape.payloadLength) {
            return "ReportShape \(hex2(shape.reportID)):\(shape.mainTag):\(shape.payloadLength): descriptor has none"
        }
        return nil
    }

    public func matches(_ device: HIDDeviceInfo) -> Bool { unmetRequirement(for: device) == nil }

    /// Case-insensitive glob. A pattern with no `*` must equal the whole string, so an exact
    /// product rule cannot silently become a substring rule.
    static func glob(_ pattern: String, matches text: String) -> Bool {
        let pattern = pattern.lowercased(), text = text.lowercased()
        guard pattern.contains("*") else { return pattern == text }
        var remainder = Substring(text)
        for (index, part) in pattern.split(separator: "*", omittingEmptySubsequences: false).enumerated() {
            if part.isEmpty { continue }
            if index == 0 {
                guard remainder.hasPrefix(part) else { return false }
                remainder = remainder.dropFirst(part.count)
            } else if index == pattern.split(separator: "*", omittingEmptySubsequences: false).count - 1 {
                guard remainder.hasSuffix(part) else { return false }
                remainder = remainder.dropLast(part.count)
            } else {
                guard let range = remainder.range(of: part) else { return false }
                remainder = remainder[range.upperBound...]
            }
        }
        return true
    }

    private func hex4(_ value: UInt16) -> String { String(format: "%04x", value) }
    private func hex2(_ value: UInt8) -> String { String(format: "%02x", value) }
}

/// The compiled device table and the single decision point that turns a HID interface into a
/// receiver profile.
public enum DeviceRegistry {
    /// Why a device was or was not recognised. Returned as data so the UI and
    /// `--probe decide` report the same thing.
    public struct Decision: Sendable {
        public var record: DeviceRecord?
        public var profile: ReceiverProfile?
        /// Every rule that was considered, with the first unmet requirement.
        public var evaluated: [(id: String, unmet: String?)]
    }

    /// The rule that wins for this device, or nil when nothing matches.
    public static func decide(for device: HIDDeviceInfo) -> Decision {
        var evaluated: [(id: String, unmet: String?)] = []
        for record in records where record.role == .battery {
            let unmet = record.match.unmetRequirement(for: device)
            evaluated.append((record.id, unmet))
            guard unmet == nil else { continue }
            return Decision(record: record, profile: profile(record, device: device), evaluated: evaluated)
        }
        return Decision(record: nil, profile: nil, evaluated: evaluated)
    }

    /// The interface a parent record reaches through, if it declares one.
    public static func peerRecord(for record: DeviceRecord) -> DeviceRecord? {
        guard let peer = record.peer else { return nil }
        return records.first { $0.id == peer }
    }

    public static func record(id: String) -> DeviceRecord? {
        records.first { $0.id == id }
    }

    /// One enumerated HID interface plus the decision it produced. Read-only: enumeration does
    /// not open the device or send anything, which is what makes `--probe decide` safe to run
    /// on a machine whose devices are in use.
    public struct ProbeResult: Sendable {
        public var info: HIDDeviceInfo
        public var decision: Decision
        /// The profile the engine would use, including the standard-HID fallback.
        public var profile: ReceiverProfile?
    }

    public static func probeDevices() -> [ProbeResult] {
        ReceiverSource.system(rawLogging: false).enumerate().map { endpoint in
            let decision = decide(for: endpoint.info)
            return ProbeResult(info: endpoint.info, decision: decision,
                               profile: decision.profile ?? ReceiverTable.profile(for: endpoint.info))
        }
    }

    static func profile(_ record: DeviceRecord, device: HIDDeviceInfo) -> ReceiverProfile {
        ReceiverProfile(kind: record.protocolID,
                        name: resolvedName(record, device: device),
                        category: record.category ?? "Accessory",
                        transaction: record.transaction,
                        reportID: record.reportID,
                        standard: nil,
                        payloadLength: record.payloadLength)
    }

    /// `{product|fallback}` substitutes the device's product string, or the fallback when the
    /// device reports none. A name with no interpolation is used as-is.
    static func resolvedName(_ record: DeviceRecord, device: HIDDeviceInfo) -> String {
        guard let raw = record.name else { return device.product ?? "USB Receiver" }
        guard let open = raw.firstIndex(of: "{"), let close = raw.firstIndex(of: "}"), open < close else {
            return raw
        }
        let body = raw[raw.index(after: open)..<close]
        let parts = body.split(separator: "|", maxSplits: 1).map(String.init)
        let key = parts.first?.trimmingCharacters(in: .whitespaces) ?? ""
        let replacement: String
        if key == "product" {
            let product = device.product ?? ""
            replacement = product.isEmpty ? (parts.count > 1 ? parts[1] : "") : product
        } else {
            replacement = parts.count > 1 ? parts[1] : ""
        }
        return raw.replacingCharacters(in: open...close, with: replacement)
    }
}