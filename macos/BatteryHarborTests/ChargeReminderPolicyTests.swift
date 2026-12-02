import Foundation
import XCTest
@testable import BatteryHarborCore

final class ChargeReminderPolicyTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_000_000)

    private func device(id: String = "device-1", name: String = "MX Master 3S",
                        percent: Int = 15, approximate: Bool = false,
                        charging: Bool? = false, full: Bool? = nil,
                        detail: String? = nil, available: Bool = true) -> ChargeReminderDevice {
        ChargeReminderDevice(id: id, name: name, percent: percent, approximate: approximate,
                             charging: charging, full: full, detail: detail, isAvailable: available)
    }

    func testBelowThresholdNotifies() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 19)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertEqual(due.map(\.id), ["device-1"])
        XCTAssertEqual(state.records["device-1"]?.lastNotifiedPercent, 19)
    }

    func testAtThresholdDoesNotNotify() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 20)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertTrue(due.isEmpty)
        XCTAssertTrue(state.records.isEmpty)
    }

    func testChargingDeviceIsSkippedEvenWhenLow() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 8, charging: true)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertTrue(due.isEmpty)
        XCTAssertNil(state.records["device-1"])
    }

    func testUnknownChargingStillNotifies() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 8, charging: nil)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertEqual(due.map(\.id), ["device-1"])
    }

    func testFullDeviceDoesNotNotifyAndClearsRecord() {
        var state = ChargeReminderState(threshold: 20, records: [
            "device-1": ChargeReminderRecord(lastNotifiedAt: now, lastNotifiedPercent: 15)
        ])
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 3, full: true)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertTrue(due.isEmpty)
        XCTAssertNil(state.records["device-1"])
    }

    func testUnavailableDeviceIsIgnoredEvenWithLowCachedReading() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 5, available: false)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertTrue(due.isEmpty)
        XCTAssertTrue(state.records.isEmpty)
    }

    func testSameDeviceDoesNotRepeatWithinOneDay() {
        var state = ChargeReminderState()
        _ = ChargeReminderPolicy.evaluate(devices: [device(percent: 15)],
                                          threshold: 20, state: &state, now: now)
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 14)],
                                                threshold: 20, state: &state,
                                                now: now.addingTimeInterval(23 * 3600))
        XCTAssertTrue(due.isEmpty)
        XCTAssertEqual(state.records["device-1"]?.lastNotifiedPercent, 15)
    }

    func testSameDeviceRepeatsAfterRepeatInterval() {
        var state = ChargeReminderState()
        _ = ChargeReminderPolicy.evaluate(devices: [device(percent: 15)],
                                          threshold: 20, state: &state, now: now)
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 14)],
                                                threshold: 20, state: &state,
                                                now: now.addingTimeInterval(24 * 3600))
        XCTAssertEqual(due.map(\.id), ["device-1"])
        XCTAssertEqual(state.records["device-1"]?.lastNotifiedPercent, 14)
    }

    func testRecoveryAboveHysteresisRearmsDevice() {
        var state = ChargeReminderState(threshold: 20, records: [
            "device-1": ChargeReminderRecord(lastNotifiedAt: now, lastNotifiedPercent: 15)
        ])
        _ = ChargeReminderPolicy.evaluate(devices: [device(percent: 25)],
                                          threshold: 20, state: &state, now: now)
        XCTAssertNil(state.records["device-1"])

        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 15)],
                                                threshold: 20, state: &state,
                                                now: now.addingTimeInterval(60))
        XCTAssertEqual(due.map(\.id), ["device-1"])
    }

    func testInsideHysteresisBandKeepsRecord() {
        var state = ChargeReminderState(threshold: 20, records: [
            "device-1": ChargeReminderRecord(lastNotifiedAt: now, lastNotifiedPercent: 15)
        ])
        _ = ChargeReminderPolicy.evaluate(devices: [device(percent: 22)],
                                          threshold: 20, state: &state, now: now)
        XCTAssertNotNil(state.records["device-1"])

        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 19)],
                                                threshold: 20, state: &state,
                                                now: now.addingTimeInterval(60))
        XCTAssertTrue(due.isEmpty)
    }

    func testThresholdChangeStartsFreshEpisode() {
        var state = ChargeReminderState()
        _ = ChargeReminderPolicy.evaluate(devices: [device(percent: 15)],
                                          threshold: 20, state: &state, now: now)
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: 15)],
                                                threshold: 25, state: &state,
                                                now: now.addingTimeInterval(60))
        XCTAssertEqual(due.map(\.id), ["device-1"])
    }

    func testMultipleDevicesAreIndependent() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(
            devices: [device(id: "a", percent: 10), device(id: "b", percent: 12), device(id: "c", percent: 40)],
            threshold: 20, state: &state, now: now)
        XCTAssertEqual(Set(due.map(\.id)), ["a", "b"])
        XCTAssertNotNil(state.records["a"])
        XCTAssertNotNil(state.records["b"])
        XCTAssertNil(state.records["c"])
    }

    func testPruneKeepsOnlyExistingDevices() {
        var state = ChargeReminderState(records: [
            "kept": ChargeReminderRecord(lastNotifiedAt: now, lastNotifiedPercent: 15),
            "deleted": ChargeReminderRecord(lastNotifiedAt: now, lastNotifiedPercent: 10)
        ])
        state.prune(keeping: ["kept"])
        XCTAssertNotNil(state.records["kept"])
        XCTAssertNil(state.records["deleted"])
    }

    func testOutOfRangePercentIsIgnored() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(devices: [device(percent: -1), device(id: "b", percent: 101)],
                                                threshold: 20, state: &state, now: now)
        XCTAssertTrue(due.isEmpty)
        XCTAssertTrue(state.records.isEmpty)
    }

    func testDecisionCarriesPresentationData() {
        var state = ChargeReminderState()
        let due = ChargeReminderPolicy.evaluate(
            devices: [device(percent: 15, approximate: true, detail: "L 80% · R 75% · 盒 15%")],
            threshold: 20, state: &state, now: now)
        XCTAssertEqual(due.first?.approximate, true)
        XCTAssertEqual(due.first?.detail, "L 80% · R 75% · 盒 15%")
        XCTAssertEqual(due.first?.percent, 15)
    }
}
