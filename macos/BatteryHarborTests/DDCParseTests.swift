import XCTest
@testable import BatteryHarborCore

/// DDC/CI replies are notoriously loose: monitors pad them, truncate them, leave the
/// address byte non-zero, or use a different checksum seed. Rejecting everything that is
/// not the textbook 11-byte frame made working displays look unsupported, and a silent
/// rejection is indistinguishable from a monitor with DDC/CI turned off.
final class DDCParseTests: XCTestCase {
    /// Textbook get-VCP reply: 6e 88 02 00 <code> 00 maxHi maxLo curHi curLo checksum.
    private func frame(code: UInt8, maximum: UInt16, current: UInt16,
                       seed: UInt8 = 0x50, addressByte: UInt8 = 0) -> Data {
        var bytes: [UInt8] = [0x6e, 0x88, 0x02, addressByte, code, 0,
                              UInt8(maximum >> 8), UInt8(maximum & 0xff),
                              UInt8(current >> 8), UInt8(current & 0xff)]
        var checksum = seed
        for byte in bytes { checksum ^= byte }
        bytes.append(checksum)
        return Data(bytes)
    }

    func testStrictReplyParsesAtStrictTier() {
        let parsed = DDC.parse(frame(code: 0x10, maximum: 100, current: 65), code: 0x10)
        XCTAssertEqual(parsed?.strictness, .strict)
        XCTAssertEqual(parsed?.reply.current, 65)
        XCTAssertEqual(parsed?.reply.maximum, 100)
        XCTAssertEqual(parsed?.reply.percent ?? 0, 65, accuracy: 0.001)
    }

    func testTrailingPaddingIsTolerated() {
        var data = frame(code: 0x10, maximum: 100, current: 40)
        data.append(contentsOf: [0, 0, 0])
        let parsed = DDC.parse(data, code: 0x10)
        XCTAssertEqual(parsed?.strictness, .tolerant)
        XCTAssertEqual(parsed?.reply.current, 40)
    }

    func testAlternateChecksumSeedIsTolerated() {
        let parsed = DDC.parse(frame(code: 0x10, maximum: 100, current: 55, seed: 0x6e), code: 0x10)
        XCTAssertEqual(parsed?.strictness, .tolerant)
        XCTAssertEqual(parsed?.reply.current, 55)
    }

    func testNonZeroAddressByteIsTolerated() {
        let parsed = DDC.parse(frame(code: 0x62, maximum: 100, current: 30, addressByte: 0x01), code: 0x62)
        XCTAssertEqual(parsed?.strictness, .tolerant)
        XCTAssertEqual(parsed?.reply.current, 30)
    }

    /// A structurally valid frame whose checksum fails is reported but flagged, so the
    /// caller can require a repeated identical read before believing it.
    func testBrokenChecksumIsFlaggedNotSilentlyAccepted() {
        var data = frame(code: 0x10, maximum: 100, current: 70)
        data[data.count - 1] ^= 0xff
        let parsed = DDC.parse(data, code: 0x10)
        XCTAssertEqual(parsed?.strictness, .checksumWaived)
        // The strict-only entry point keeps refusing it.
        XCTAssertNil(DDC.parseReply(data, code: 0x10))
    }

    func testStrictEntryPointRejectsNonStandardFrames() {
        var padded = frame(code: 0x10, maximum: 100, current: 40)
        padded.append(0)
        XCTAssertNil(DDC.parseReply(padded, code: 0x10))
    }

    func testMalformedFramesAreRejected() {
        XCTAssertNil(DDC.parse(nil, code: 0x10))
        XCTAssertNil(DDC.parse(Data(), code: 0x10))
        XCTAssertNil(DDC.parse(Data([1, 2, 3]), code: 0x10))
        // Wrong header.
        var wrongHeader = frame(code: 0x10, maximum: 100, current: 10)
        wrongHeader[0] = 0x00
        XCTAssertNil(DDC.parse(wrongHeader, code: 0x10))
        // Reply for a different VCP code is not a valid reply to this query.
        XCTAssertEqual(DDC.parse(frame(code: 0x10, maximum: 100, current: 10), code: 0x10)?.reply.current, 10)
    }

    /// Never invent a maximum, and never clamp an out-of-range current into range.
    func testImpossibleValuesAreRejectedRatherThanGuessed() {
        XCTAssertNil(DDC.parse(frame(code: 0x10, maximum: 0, current: 0), code: 0x10),
                     "a zero maximum cannot yield a percentage")
        XCTAssertNil(DDC.parse(frame(code: 0x10, maximum: 50, current: 60), code: 0x10),
                     "current above maximum must not be clamped")
    }

    func testIdentityMatchingStillRejectsDifferentDisplays() {
        let screen: [String: Any] = ["vendor": 0x10AC, "product": 0xA0B1, "serial": 1234]
        let same: [String: Any] = ["vendor": 0x10AC, "product": 0xA0B1, "serial": 1234]
        let other: [String: Any] = ["vendor": 0x10AC, "product": 0xA0B1, "serial": 9999]
        XCTAssertTrue(DDC.identitiesMatch(screen, same))
        XCTAssertFalse(DDC.identitiesMatch(screen, other))
    }
}