import Foundation

/// User-facing notification permission. This mirrors `UNAuthorizationStatus` without
/// importing UserNotifications into the core target, so the policy and settings model can
/// be tested (and used by headless commands) without an App bundle.
public enum SystemNotificationPermission: String, Codable, Equatable, Sendable {
    case unknown
    case notDetermined
    case denied
    case authorized
    case provisional
}

/// One device as the reminder policy sees it. `isAvailable` is false when the row is
/// offline, stale or has no usable current reading; those rows must never trigger a
/// notification even if their cached percentage is low.
public struct ChargeReminderDevice: Equatable, Sendable {
    public let id: String
    public let name: String
    public let percent: Int
    public let approximate: Bool
    public let charging: Bool?
    public let full: Bool?
    public let detail: String?
    public let isAvailable: Bool

    public init(id: String, name: String, percent: Int, approximate: Bool = false,
                charging: Bool? = nil, full: Bool? = nil, detail: String? = nil,
                isAvailable: Bool = true) {
        self.id = id
        self.name = name
        self.percent = percent
        self.approximate = approximate
        self.charging = charging
        self.full = full
        self.detail = detail
        self.isAvailable = isAvailable
    }
}

public struct ChargeReminderRecord: Codable, Equatable, Sendable {
    public var lastNotifiedAt: Date
    public var lastNotifiedPercent: Int

    public init(lastNotifiedAt: Date, lastNotifiedPercent: Int) {
        self.lastNotifiedAt = lastNotifiedAt
        self.lastNotifiedPercent = lastNotifiedPercent
    }
}

/// Persisted per-device episode state. Keeping this in Core makes the one thing that can
/// go wrong across launches — forgetting that a device was already reminded — unit-testable.
public struct ChargeReminderState: Codable, Equatable, Sendable {
    public var threshold: Int?
    public var records: [String: ChargeReminderRecord]

    public init(threshold: Int? = nil, records: [String: ChargeReminderRecord] = [:]) {
        self.threshold = threshold
        self.records = records
    }

    /// Drop records for devices the user deleted. Kept separate from evaluation because a
    /// temporarily offline device must keep its record and not be reminded again on wake.
    public mutating func prune(keeping ids: Set<String>) {
        records = records.filter { ids.contains($0.key) }
    }
}

/// The rules behind the low-battery notification. Kept pure: no UserDefaults, no
/// UserNotifications, no clock. `DeviceStore` feeds it current readings and the app-level
/// service only turns its decisions into `UNNotificationRequest`s.
public enum ChargeReminderPolicy {
    /// How far above the threshold a device must recover before it can be reminded again.
    /// Without this dead band a reading that oscillates around 20 % would notify repeatedly.
    public static let hysteresis = 5
    /// While a device remains low and unplugged, allow one reminder per day. This is the
    /// difference between a reminder and a nag; the value is intentionally not surfaced in
    /// the first settings version.
    public static let repeatInterval: TimeInterval = 24 * 60 * 60

    /// Returns the devices that should receive a notification at `now`, updating `state` in
    /// place. A device is included when it is available, below `threshold`, not explicitly
    /// charging/full, and has no record newer than `repeatInterval`.
    public static func evaluate(devices: [ChargeReminderDevice],
                                threshold: Int,
                                state: inout ChargeReminderState,
                                now: Date = Date(),
                                repeatInterval: TimeInterval = repeatInterval) -> [ChargeReminderDevice] {
        let threshold = min(max(threshold, 1), 100)

        // A threshold change starts a fresh policy episode. Otherwise raising 20 → 30 would
        // silently suppress devices already reminded under the old threshold, and lowering
        // 30 → 20 would keep records for devices that are no longer low.
        if state.threshold != threshold {
            state.records.removeAll()
            state.threshold = threshold
        }

        var due: [ChargeReminderDevice] = []
        for device in devices {
            guard device.isAvailable, (0...100).contains(device.percent) else { continue }

            // Full or comfortably recovered: re-arm this device for its next low episode.
            if device.full == true || device.percent >= threshold + hysteresis {
                state.records.removeValue(forKey: device.id)
                continue
            }

            // At or above the threshold but inside the hysteresis band: not low, but keep
            // the existing record so a 19→20→19 wobble does not notify twice.
            guard device.percent < threshold else { continue }

            // Explicitly charging devices should not be told to charge. `nil` means the
            // protocol cannot report charging; the caller still gets a factual low-battery
            // notice, because otherwise most 2.4G devices would never be covered.
            guard device.charging != true else { continue }

            if let record = state.records[device.id],
               now.timeIntervalSince(record.lastNotifiedAt) < repeatInterval {
                continue
            }

            state.records[device.id] = ChargeReminderRecord(lastNotifiedAt: now,
                                                             lastNotifiedPercent: device.percent)
            due.append(device)
        }
        return due
    }
}
