import Foundation
import XCTest
@testable import BatteryHarborCore

final class SupportReportLayoutTests: XCTestCase {
    private typealias Shape = SupportReportShape

    func testSumsUnnumberedMainItemsIncludingConstantPadding() {
        let wrapped = Data([
            0xfe,                          // Not part of the descriptor (nonzero slice index).
            0x75, 3, 0x95, 2, 0x81, 0x02,  // 6 data bits
            0x75, 1, 0x95, 3, 0x81, 0x01,  // 3 constant bits
            0x95, 1, 0x81, 0x02,           // 1 data bit, inheriting Report Size
        ])
        XCTAssertEqual(Shape.summarize(wrapped.dropFirst()), [
            Shape(direction: .input, reportID: 0, payloadBits: 10),
        ])
    }

    func testSeparatesDirectionsAndIDsAndSortsWithoutCountingPrefix() {
        let descriptor = Data([
            0x75, 4, 0x95, 2,
            0x85, 0xff, 0x91, 0x02,  // ID 255 output: 8 bits
            0x85, 2, 0x81, 0x02,     // ID 2 input: 8 bits
            0x95, 3, 0x91, 0x02,     // ID 2 output: 12 bits
            0x95, 4, 0xb1, 0x02,     // ID 2 feature: 16 bits
            0x85, 0xff, 0x95, 5, 0x81, 0x02, // ID 255 input: 20 bits
        ])
        XCTAssertEqual(Shape.summarize(descriptor), [
            Shape(direction: .feature, reportID: 2, payloadBits: 16),
            Shape(direction: .input, reportID: 2, payloadBits: 8),
            Shape(direction: .output, reportID: 2, payloadBits: 12),
            Shape(direction: .input, reportID: 255, payloadBits: 20),
            Shape(direction: .output, reportID: 255, payloadBits: 8),
        ])
    }

    func testNestedPushPopRestoresSizeCountAndID() {
        let descriptor = Data([
            0x85, 2, 0x75, 3, 0x95, 4, 0x81, 0x02,
            0xa4,
            0x85, 9, 0x75, 2, 0x95, 5, 0x81, 0x02,
            0xa4,
            0x85, 6, 0x75, 7, 0x95, 1, 0xb1, 0x02,
            0xb4, 0x81, 0x02,
            0xb4, 0x81, 0x02,
        ])
        XCTAssertEqual(Shape.summarize(descriptor), [
            Shape(direction: .input, reportID: 2, payloadBits: 24),
            Shape(direction: .feature, reportID: 6, payloadBits: 7),
            Shape(direction: .input, reportID: 9, payloadBits: 20),
        ])
    }

    func testRejectsTruncationRatherThanReturningPartialLayout() {
        let valid: [UInt8] = [0x75, 1, 0x95, 1, 0x81, 0x02]
        let truncated: [[UInt8]] = [
            [0x85],                    // Short item missing its value.
            [0x0b, 0xaa, 0xbb, 0xcc],  // Ignored short item whose size code means four bytes.
            [0xfe],                    // Long item missing length and tag.
            [0xfe, 0x00],              // Long item missing tag.
            [0xfe, 0x02, 0xbe, 0xff],  // Long item missing a payload byte.
        ]
        for (index, suffix) in truncated.enumerated() {
            XCTAssertNil(Shape.summarize(Data(valid + suffix)), "Truncated fixture \(index)")
        }
    }

    func testRejectsMalformedLayoutItems() {
        let malformed: [[UInt8]] = [
            [0x75, 8, 0x81, 0x02], // Report Count has not been set.
            [0x74],                // Report Size has no value.
            [0x85, 0],             // Zero is reserved (unnumbered reports omit Report ID).
            [0x86, 0, 1],          // Report ID does not fit in one byte.
            [0xa5, 0, 0xb4],       // Push must not carry a value.
            [0xa4, 0xb5, 0],       // Pop must not carry a value.
            [0x75, 8, 0x95, 1, 0x81, 0x02, 0x85, 1, 0x81, 0x02], // Mixed numbered and unnumbered.
        ]
        for (index, descriptor) in malformed.enumerated() {
            XCTAssertNil(Shape.summarize(Data(descriptor)), "Malformed fixture \(index)")
        }
    }

    func testStackDepthIsBoundedAndMustBalance() {
        func balanced(_ depth: Int) -> Data {
            let pushes = [UInt8](repeating: 0xa4, count: depth)
            let pops = [UInt8](repeating: 0xb4, count: depth)
            return Data(pushes + pops)
        }

        XCTAssertEqual(Shape.summarize(balanced(16)), [])
        XCTAssertNil(Shape.summarize(balanced(17)))
        XCTAssertNil(Shape.summarize(Data([0xb4])))
        XCTAssertNil(Shape.summarize(Data([0xa4, 0xa4, 0xb4])))
    }

    func testLongItemsAndUsageOrStringItemsNeverEnterCodableSummary() throws {
        let globals: [UInt8] = [0x85, 17, 0x75, 3, 0x95, 4]
        let unrelatedShortItems: [UInt8] = [0x06, 0x34, 0xff, 0x09, 0xd3, 0x79, 0x66]
        // Includes bytes that would change the ID, add a report, and unbalance the stack if decoded.
        let opaquePayload: [UInt8] = [0x85, 0x7f, 0x91, 0x02, 0xa4] + Array("fixture text".utf8)
        let mainItems: [UInt8] = [0x81, 0x02]
        var descriptor = Data(globals + unrelatedShortItems + [0xfe, UInt8(opaquePayload.count), 0xbb])
        descriptor.append(contentsOf: opaquePayload)
        descriptor.append(contentsOf: mainItems)

        let shapes = try XCTUnwrap(Shape.summarize(descriptor))
        XCTAssertEqual(Shape.summarize(Data(globals + mainItems)), shapes)
        let encoded = try JSONEncoder().encode(shapes)
        let rows = try XCTUnwrap(JSONSerialization.jsonObject(with: encoded) as? [[String: Any]])
        XCTAssertEqual(rows.count, 1)
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(Set(row.keys), ["direction", "reportID", "payloadBits"])
        XCTAssertEqual(row["direction"] as? String, "input")
        XCTAssertEqual(row["reportID"] as? Int, 17)
        XCTAssertEqual(row["payloadBits"] as? Int, 12)
        XCTAssertEqual(try JSONDecoder().decode([Shape].self, from: encoded), shapes)
    }

    func testDescriptorByteLimit() {
        XCTAssertEqual(Shape.summarize(Data()), [])
        let report: [UInt8] = [0x75, 1, 0x95, 1, 0x81, 0x02]
        // Pad with ignored, zero-length short items so only the byte limit is crossed.
        var descriptor = Data(repeating: 0x0c, count: 65_536 - report.count)
        descriptor.append(contentsOf: report)
        XCTAssertEqual(Shape.summarize(descriptor), [
            Shape(direction: .input, reportID: 0, payloadBits: 1),
        ])
        descriptor.append(0x0c)
        XCTAssertNil(Shape.summarize(descriptor))
    }

    func testPayloadBitLimitIsPerShapeAndIncludesAllMainItems() {
        var descriptor = Data([
            0x77, 0x08, 0x00, 0x00, 0x00, // 4-byte Report Size = 8
            0x96, 0x00, 0x10,             // 2-byte Report Count = 4096
            0x81, 0x02, 0x91, 0x02,
        ])
        XCTAssertEqual(Shape.summarize(descriptor), [
            Shape(direction: .input, reportID: 0, payloadBits: 32_768),
            Shape(direction: .output, reportID: 0, payloadBits: 32_768),
        ])
        descriptor.append(contentsOf: [0x95, 1, 0x81, 0x02])
        XCTAssertNil(Shape.summarize(descriptor))

        let hugeProduct = Data([0x77, 0xff, 0xff, 0xff, 0xff, 0x97, 0xff, 0xff, 0xff, 0xff, 0x81, 0x02])
        XCTAssertNil(Shape.summarize(hugeProduct))
    }

    func testShapeLimitRejectsRatherThanTruncates() {
        var descriptor = Data([0x75, 1, 0x95, 1])
        for id in (1...32).reversed() {
            descriptor.append(contentsOf: [0x85, UInt8(id), 0x81, 0x02])
        }
        descriptor.append(contentsOf: [0x85, 1, 0x81, 0x01]) // Still the same shape.
        XCTAssertEqual(Shape.summarize(descriptor), (1...32).map { id in
            Shape(direction: .input, reportID: UInt8(id), payloadBits: id == 1 ? 2 : 1)
        })
        descriptor.append(contentsOf: [0xb1, 0x02]) // A distinct direction counts as another shape.
        XCTAssertNil(Shape.summarize(descriptor))
    }
}
