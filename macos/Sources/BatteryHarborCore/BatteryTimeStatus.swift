import Foundation

/// Bluetooth SIG Battery Service 1.1, Battery Time Status (0x2BEE).
public struct BatteryTimeStatus: Equatable, Sendable {
    public let minutes: Int?
    public let charging: Bool
    public let updated: Date

    public init?(data: Data, at updated: Date) {
        let bytes = [UInt8](data)
        guard let flags = bytes.first, flags & 0xFC == 0,
              bytes.count == 4 + 3 * flags.nonzeroBitCount else { return nil }
        let value = Int(bytes[1]) | Int(bytes[2]) << 8 | Int(bytes[3]) << 16
        // Unknown and "greater than the maximum" have no usable point estimate.
        minutes = value < 0xFFFFFE ? value : nil
        charging = flags & 2 != 0
        self.updated = updated
    }

    public func isFresh(at now: Date) -> Bool {
        let age = now.timeIntervalSince(updated)
        let lifetime = !charging ? minutes.map { max(60, Double($0) * 60) } : nil
        return (0...min(BluetoothBattery.staleAfter, lifetime ?? BluetoothBattery.staleAfter)).contains(age)
    }
}
