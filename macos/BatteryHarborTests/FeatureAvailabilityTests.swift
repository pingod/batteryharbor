import Foundation
import IOKit.hid
import XCTest
@testable import BatteryHarborCore

final class FeatureAvailabilityTests: XCTestCase {
    func testNoCurrentBatteryReadingsAreNotZeroOrHealthy() {
        let unknown = BatteryCoverage(readings: [nil, -1, 101], threshold: 20)
        XCTAssertEqual(unknown.deviceCount, 3)
        XCTAssertEqual(unknown.readingCount, 0)
        XCTAssertNil(unknown.average)
        XCTAssertNil(unknown.lowest)
        XCTAssertEqual(unknown.lowCount, 0)
        XCTAssertFalse(unknown.isPartial)
    }

    func testPartialMetricsCountOnlyCurrentValuesAndAllowARealZero() {
        let partial = BatteryCoverage(readings: [nil, 0, 20, 82], threshold: 20)
        XCTAssertTrue(partial.isPartial)
        XCTAssertEqual(partial.readingCount, 3)
        XCTAssertEqual(partial.average, 34)
        XCTAssertEqual(partial.lowest, 0)
        XCTAssertEqual(partial.lowCount, 1)
        XCTAssertFalse(BatteryCoverage(readings: [20, 82], threshold: 20).isPartial)
    }

    func testDisplayCapabilitiesDoNotImplyEachOtherOrOutliveTheRoute() {
        func availability(connected: Bool = true, scanning: Bool = false, route: Bool = true,
                          brightness: Bool = false, volume: Bool = false) -> DisplayControlAvailability {
            .init(connected: connected, scanning: scanning, hasRoute: route, brightness: brightness, volume: volume)
        }
        XCTAssertEqual(availability(brightness: true).state, .brightnessOnly)
        XCTAssertEqual(availability(volume: true).state, .volumeOnly)
        XCTAssertEqual(availability(brightness: true, volume: true).state, .both)
        XCTAssertEqual(availability().state, .unavailable)
        XCTAssertEqual(availability(route: false, brightness: true, volume: true).state, .noRoute)
        XCTAssertFalse(availability(route: false, brightness: true).brightnessEnabled)
        XCTAssertEqual(availability(scanning: true, volume: true).state, .scanning)
        XCTAssertFalse(availability(scanning: true, volume: true).volumeEnabled)
        XCTAssertEqual(availability(connected: false, volume: true).state, .disconnected)
    }

    func testDDCDoesNotConfirmAnUnchangedOrDifferentScaleReadback() {
        let before = DDC.Reply(current: 5, maximum: 10)
        XCTAssertFalse(DDC.confirms(before, target: 6, before: before))
        XCTAssertFalse(DDC.confirms(.init(current: 6, maximum: 100), target: 6, before: before))
        XCTAssertTrue(DDC.confirms(.init(current: 6, maximum: 10), target: 6, before: before))
    }

    func testInteractiveHIDWaitsForGrantAndInvalidatesLiveEvidenceOnRevocation() throws {
        let clock = ReplayReceiverClock()
        let channel = ReplayReceiverChannel()
        let publisher = ReplayPowerSources()
        let descriptor = Data([0x06, 0, 0xff, 0x09, 1, 0xa1, 1, 0x06, 6, 0,
                               0x85, 0x0b, 0x75, 8, 0x95, 1, 0x15, 0, 0x26, 100, 0,
                               0x09, 0x20, 0xb1, 2, 0xc0])
        let info = HIDDeviceInfo(vendorID: 0x1234, productID: 0x5678, product: "Fixture Receiver",
                                 usagePage: 0xff00, usage: 1, locationID: 10, reportDescriptor: descriptor,
                                 batteryElements: [HIDElementInfo(usagePage: 0x0006, usage: 0x0020,
                                                                  reportID: 0x0b,
                                                                  logicalMaximum: 100)])
        let endpoint = ReceiverEndpoint(info: info) { channel }
        var replies = true
        channel.featureReadResponse = { _, _ in replies ? Data([0x0b, 71]) : nil }
        var access = kIOHIDAccessTypeUnknown
        let source = ReceiverSource(enumerate: { [endpoint] }, inputAccess: { access })
        let preferences = ReceiverPreferences(defaults: MemoryPreferenceValues())
        preferences.setMapped("\(Preferences.identityPrefix)\(info.physicalID).0", true)
        let engine = BatteryEngine(source: source, preferences: preferences, publisher: publisher,
                                   clock: clock.receiverClock, waitForInputMonitoring: true)

        engine.pollOnce()
        XCTAssertEqual(channel.openCount, 0)
        XCTAssertTrue(engine.needsInputMonitoring)
        XCTAssertEqual(engine.snapshot.first?.readIssue, .inputMonitoringRequired)

        access = kIOHIDAccessTypeDenied
        clock.advance(BatteryEngine.enumerateInterval)
        engine.pollOnce()
        XCTAssertEqual(channel.openCount, 0)
        XCTAssertEqual(engine.snapshot.first?.readIssue, .inputMonitoringDenied)

        access = kIOHIDAccessTypeGranted
        clock.advance(BatteryEngine.enumerateInterval)
        engine.pollOnce()
        let current = try XCTUnwrap(engine.snapshot.first)
        XCTAssertEqual(channel.openCount, 1)
        XCTAssertFalse(engine.needsInputMonitoring)
        XCTAssertTrue(current.published)
        XCTAssertEqual(current.sample?.percent, 71)

        access = kIOHIDAccessTypeDenied
        engine.kick()
        engine.pollOnce()
        XCTAssertEqual(channel.openCount, 1)
        XCTAssertEqual(engine.snapshot.first?.readingAvailability, .cached)
        XCTAssertEqual(engine.snapshot.first?.readIssue, .inputMonitoringDenied)
        XCTAssertEqual(publisher.withdrawals, [current.id])

        access = kIOHIDAccessTypeGranted
        replies = false
        engine.kick()
        engine.pollOnce()
        XCTAssertEqual(channel.openCount, 2)
        XCTAssertEqual(engine.snapshot.first?.sample, current.sample)
        XCTAssertEqual(engine.snapshot.first?.published, false, "Authorization alone is not a fresh battery value")
    }

    func testUnknownReceiverDoesNotAskForInputMonitoring() {
        let clock = ReplayReceiverClock()
        let info = HIDDeviceInfo(vendorID: 0x1234, productID: 0x5678, product: "Fixture Receiver",
                                 usagePage: 0xff00, usage: 1, locationID: 10)
        let endpoint = ReceiverEndpoint(info: info) {
            XCTFail("Unsupported devices must not create a channel")
            return ReplayReceiverChannel()
        }
        let engine = BatteryEngine(source: ReceiverSource(enumerate: { [endpoint] }, inputAccess: { kIOHIDAccessTypeUnknown }),
                                   preferences: ReceiverPreferences(defaults: MemoryPreferenceValues()), publisher: ReplayPowerSources(),
                                   clock: clock.receiverClock, waitForInputMonitoring: true)
        engine.pollOnce()
        XCTAssertFalse(engine.needsInputMonitoring)
        XCTAssertEqual(engine.snapshot.first?.readIssue, .unsupportedProtocol)
    }
}
