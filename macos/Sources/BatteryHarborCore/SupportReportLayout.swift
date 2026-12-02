import Foundation

/// Layout metadata for a support attachment, independent of device or protocol matching.
struct SupportReportShape: Codable, Equatable, Sendable {
    enum Direction: String, Codable, Hashable, Sendable {
        case input, output, feature
    }

    let direction: Direction
    let reportID: UInt8
    let payloadBits: Int

    private struct Globals {
        var size: UInt32 = 0
        var count: UInt32 = 0
        var reportID: UInt8 = 0  // Unnumbered unless a Report ID item sets it.
    }

    private struct Key: Hashable {
        let direction: Direction
        let reportID: UInt8
    }

    private static let maxDescriptorBytes = 65_536
    private static let maxPayloadBits = 32_768
    private static let maxStackDepth = 16
    private static let maxShapes = 32

    /// Sums payload bits (excluding the report ID byte). Returns nil rather than a partial
    /// summary if item framing, the layout globals, or the limits do not permit a summary.
    static func summarize(_ descriptor: Data) -> [Self]? {
        guard descriptor.count <= maxDescriptorBytes else { return nil }

        return descriptor.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) -> [Self]? in
            var index = 0
            var globals = Globals()
            var stack: [Globals] = []
            var totals: [Key: Int] = [:]
            var numbered: Bool?

            while index < bytes.count {
                let prefix = bytes[index]
                index += 1
                if prefix == 0xfe {
                    // Read only the long item's length; skip its tag and payload as opaque bytes.
                    guard bytes.count - index >= 2 else { return nil }
                    let length = Int(bytes[index])
                    index += 2
                    guard length <= bytes.count - index else { return nil }
                    index += length
                    continue
                }

                let sizeCode = Int(prefix & 0x03)
                let length = sizeCode == 3 ? 4 : sizeCode
                guard length <= bytes.count - index else { return nil }
                let payloadOffset = index
                index += length

                let kind = prefix & 0xfc  // Both tag and type, without the length bits.
                switch kind {
                case 0x74, 0x94:  // Report Size, Report Count
                    guard length > 0 else { return nil }
                    var value: UInt32 = 0
                    for offset in 0..<length {
                        value |= UInt32(bytes[payloadOffset + offset]) << (8 * offset)
                    }
                    if kind == 0x74 { globals.size = value } else { globals.count = value }
                case 0x84:  // Report ID
                    guard length == 1, bytes[payloadOffset] != 0 else { return nil }
                    globals.reportID = bytes[payloadOffset]
                case 0xa4:  // Push
                    guard length == 0, stack.count < maxStackDepth else { return nil }
                    stack.append(globals)
                case 0xb4:  // Pop
                    guard length == 0, let restored = stack.popLast() else { return nil }
                    globals = restored
                case 0x80, 0x90, 0xb0:  // Input, Output, Feature, including constant padding.
                    guard length > 0, globals.size > 0, globals.count > 0 else { return nil }
                    let hasReportID = globals.reportID != 0
                    guard numbered == nil || numbered == hasReportID else { return nil }
                    numbered = hasReportID
                    let direction: Direction = kind == 0x80 ? .input : (kind == 0x90 ? .output : .feature)
                    let key = Key(direction: direction, reportID: globals.reportID)
                    let previous = totals[key]
                    let subtotal = previous ?? 0
                    // Two UInt32 factors always fit in UInt64. Bound before adding or narrowing.
                    let bits = UInt64(globals.size) * UInt64(globals.count)
                    guard previous != nil || totals.count < maxShapes,
                          bits <= UInt64(maxPayloadBits - subtotal) else { return nil }
                    totals[key] = subtotal + Int(bits)
                default:
                    break  // Ignore all other items without decoding their data.
                }
            }

            guard stack.isEmpty else { return nil }
            return totals.map { key, bits in
                Self(direction: key.direction, reportID: key.reportID, payloadBits: bits)
            }.sorted {
                if $0.reportID != $1.reportID { return $0.reportID < $1.reportID }
                return $0.direction.rawValue < $1.direction.rawValue
            }
        }
    }
}
