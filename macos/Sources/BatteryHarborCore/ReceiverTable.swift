import Foundation

/// One HID interface as reported by IOKit.
/// The parts of one HID element that the battery lookup needs, materialised so tests can build
/// them without IOKit and so the lookup does not re-parse the descriptor by hand.
///
/// macOS has already parsed the report descriptor into a tree; `IOHIDDeviceCopyMatchingElements`
/// works on an unopened device, which is what lets the app inspect a receiver without ever
/// opening one it cannot identify.
public struct HIDElementInfo: Equatable, Sendable {
    public var usagePage: UInt16
    public var usage: UInt16
    public var reportID: UInt8
    /// Bits per element.
    public var reportSize: Int
    public var reportCount: Int
    public var logicalMinimum: Int
    public var logicalMaximum: Int
    public var isFeature: Bool

    public init(usagePage: UInt16, usage: UInt16, reportID: UInt8 = 0,
                reportSize: Int = 8, reportCount: Int = 1,
                logicalMinimum: Int = 0, logicalMaximum: Int = 100,
                isFeature: Bool = true) {
        self.usagePage = usagePage; self.usage = usage; self.reportID = reportID
        self.reportSize = reportSize; self.reportCount = reportCount
        self.logicalMinimum = logicalMinimum; self.logicalMaximum = logicalMaximum
        self.isFeature = isFeature
    }
}

public struct HIDDeviceInfo: Equatable, Sendable {
    public var vendorID: UInt16
    public var productID: UInt16
    public var product: String?
    public var transport: String
    public var usagePage: UInt16
    public var usage: UInt16
    public var locationID: UInt32
    public var interfaceNumber: Int?
    public var reportDescriptor: Data
    /// Feature elements that could carry a standard battery level, if the caller supplied
    /// them. Empty means "not inspected", and the standard-HID fallback then declines instead
    /// of guessing from the raw descriptor.
    public var batteryElements: [HIDElementInfo]

    public var isUSB: Bool { transport == "USB" }
    public var physicalID: String { String(format: "%04x:%04x:%u", vendorID, productID, locationID) }

    public init(vendorID: UInt16, productID: UInt16, product: String?, transport: String = "USB",
                usagePage: UInt16, usage: UInt16, locationID: UInt32 = 0,
                interfaceNumber: Int? = nil, reportDescriptor: Data = Data(),
                batteryElements: [HIDElementInfo] = []) {
        self.vendorID = vendorID
        self.productID = productID
        self.product = product
        self.transport = transport
        self.usagePage = usagePage
        self.usage = usage
        self.locationID = locationID
        self.interfaceNumber = interfaceNumber
        self.reportDescriptor = reportDescriptor
        self.batteryElements = batteryElements
    }
}

public enum ReceiverKind: String, Sendable {
    case none, qhw, logitech, yjx, aulaF75, aulaSC580, razer, keychron
    case glorious, steelSeries, compx, mchose, atkKeyboard, asusMouse, asusOmni, keychronLink
    case endgameGear, vaxee, nordicDongle, pmo
    /// A receiver whose battery lives in a standard HID usage (see `StandardBattery`).
    case standardHID
}

public struct ReceiverProfile: Equatable, Sendable {
    public var kind: ReceiverKind
    public var name: String
    public var category: String
    public var transaction: UInt8?
    public var reportID: UInt8?
    /// Where and how the standard-HID battery field is read (`.standardHID` only).
    public var standard: StandardBattery.Field?
    /// Output report payload length for protocols that exist in more than one report size.
    public var payloadLength: Int?

    public init(kind: ReceiverKind, name: String, category: String, transaction: UInt8? = nil,
                reportID: UInt8? = nil, standard: StandardBattery.Field? = nil,
                payloadLength: Int? = nil) {
        self.kind = kind; self.name = name; self.category = category
        self.transaction = transaction; self.reportID = reportID
        self.standard = standard; self.payloadLength = payloadLength
    }
}

/// Exact receiver identifiers. Wired IDs and Bluetooth transports are deliberately absent:
/// USB describes the host connection, not whether the peripheral is wireless.
public enum ReceiverTable {
    public static func kind(for device: HIDDeviceInfo) -> ReceiverKind {
        profile(for: device)?.kind ?? .none
    }

    /// The interface the ASUS OMNI driver reads the battery through. The rule lives in the
    /// device table as a `peer` record; this only asks it.
    static func isASUSOmniBatteryInterface(_ device: HIDDeviceInfo) -> Bool {
        guard let omni = DeviceRegistry.record(id: "asus.omni"),
              let peer = DeviceRegistry.peerRecord(for: omni) else { return false }
        return peer.match.matches(device)
    }

    /// A vendor HID collection whose product name says "receiver"/"dongle" but that no protocol
    /// recognises. Surfacing it turns "nothing happens when I plug it in" into a report we can
    /// act on, without opening or querying the device.
    ///
    /// Keyboards hide their vendor collection behind a normal keyboard top-level usage, so the
    /// primary usage page alone is not enough: a dongle whose descriptor declares any vendor
    /// page (0xFF00 and up) counts even when the interface presents as a keyboard.
    public static func looksLikeReceiver(_ device: HIDDeviceInfo) -> Bool {
        guard device.isUSB else { return false }
        let name = (device.product ?? "").lowercased()
        guard name.contains("receiver") || name.contains("dongle") else { return false }
        if device.usagePage >= 0xff00 { return true }
        return hasVendorCollection(device.reportDescriptor)
    }

    /// True when the descriptor declares at least one vendor usage page (0xFF00–0xFFFF).
    public static func hasVendorCollection(_ descriptor: Data) -> Bool {
        let bytes = [UInt8](descriptor)
        var index = 0
        while index + 2 < bytes.count {
            // Usage Page (Global item, tag 0): 0x06 lo hi
            if bytes[index] == 0x06, bytes[index + 2] >= 0xff {
                return true
            }
            index += 1
        }
        return false
    }

    /// The compiled device table decides; `standardHID` is the fallback for devices that
    /// declare a standard battery usage instead of a vendor frame. The hand-written if chain
    /// this replaced was deleted once a 41-device equivalence run matched it exactly.
    public static func profile(for device: HIDDeviceInfo) -> ReceiverProfile? {
        guard device.isUSB else { return nil }
        if let profile = DeviceRegistry.decide(for: device).profile { return profile }
        return standardProfile(device)
    }

    /// Last resort: the device itself declares a standard battery usage. This covers receivers
    /// whose vendor frame nobody has mapped, without accepting them by brand. Top-level
    /// mouse/keyboard input collections are skipped so we never open the HID that drives the
    /// pointer, and known wired-only devices stay out (see `looksLikeReceiver`).
    private static func standardProfile(_ device: HIDDeviceInfo) -> ReceiverProfile? {
        guard device.isUSB, device.usagePage >= 0xff00 || device.usagePage == 0x0006 else { return nil }
        guard let field = StandardBattery.field(from: device.batteryElements) else { return nil }
        let category = standardCategory(device)
        let name = device.product?.isEmpty == false ? device.product! : "USB Receiver"
        return ReceiverProfile(kind: .standardHID, name: name, category: category, standard: field)
    }

    private static func standardCategory(_ device: HIDDeviceInfo) -> String {
        switch (device.usagePage, device.usage) {
        case (1, 6): return "Keyboard"
        case (1, 2): return "Mouse"
        case (1, 0x80): return "System"
        default: return "Accessory"
        }
    }
}