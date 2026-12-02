import IOKit.hid

/// The OS permission is independent of whether the Mac has a supported receiver attached.
public enum InputMonitoringState: Equatable, Sendable {
    case notDetermined
    case denied
    case granted

    public init(access: IOHIDAccessType) {
        switch access {
        case kIOHIDAccessTypeGranted: self = .granted
        case kIOHIDAccessTypeDenied: self = .denied
        default: self = .notDetermined
        }
    }
}

/// Each entry is a battery device's current reading, or nil if only cached/unavailable.
/// The caller never adds display controls to these statistics.
public struct BatteryCoverage: Equatable, Sendable {
    public let deviceCount: Int
    public let readingCount: Int
    public let average: Int?
    public let lowest: Int?
    public let lowCount: Int

    public var isPartial: Bool { readingCount > 0 && readingCount < deviceCount }

    public init(readings: [Int?], threshold: Int) {
        let values = readings.compactMap { $0 }.filter { (0...100).contains($0) }
        deviceCount = readings.count
        readingCount = values.count
        average = values.isEmpty ? nil : values.reduce(0, +) / values.count
        lowest = values.min()
        lowCount = values.filter { $0 < threshold }.count
    }
}

/// Presence and DDC capability are distinct. In particular, a connected display need not
/// relay DDC at all, and neither VCP control implies that the other one is supported.
public struct DisplayControlAvailability: Equatable, Sendable {
    public enum State: Equatable, Sendable {
        case disconnected, scanning, noRoute, unavailable, brightnessOnly, volumeOnly, both
    }

    public let state: State
    public let brightnessEnabled: Bool
    public let volumeEnabled: Bool

    public init(connected: Bool, scanning: Bool, hasRoute: Bool, brightness: Bool, volume: Bool) {
        brightnessEnabled = connected && !scanning && hasRoute && brightness
        volumeEnabled = connected && !scanning && hasRoute && volume
        if scanning { state = .scanning }
        else if !connected { state = .disconnected }
        else if !hasRoute { state = .noRoute }
        else {
            switch (brightnessEnabled, volumeEnabled) {
            case (false, false): state = .unavailable
            case (true, false): state = .brightnessOnly
            case (false, true): state = .volumeOnly
            case (true, true): state = .both
            }
        }
    }
}
