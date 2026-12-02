import XCTest
@testable import BatteryHarborCore

/// Scheduling, identity and Bluetooth row rules. These are the parts of the engine that decide
/// *when* to talk to a device and *which* row a cached reading belongs to, so they are pinned
/// here with plain values instead of hardware.
final class EngineSchedulingTests: XCTestCase {
    // MARK: per-receiver due times

    func testReadingEarnsTheFullInterval() {
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: true, failures: 0, interval: 3600),
                       4600, accuracy: 0.001)
    }

    func testJitterNeverExceedsTheInterval() {
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: true, failures: 0, interval: 3600, jitter: 99999),
                       8200, accuracy: 0.001)
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: true, failures: 0, interval: 3600, jitter: 30),
                       4630, accuracy: 0.001)
    }

    func testEmptyPassRetriesSoonAndBacksOff() {
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: false, failures: 1, interval: 3600),
                       1060, accuracy: 0.001)
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: false, failures: 2, interval: 3600),
                       1120, accuracy: 0.001)
        // Backoff is capped so a device that wakes up is picked up quickly again.
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: false, failures: 40, interval: 3600),
                       1120, accuracy: 0.001)
    }

    func testBackoffNeverOverrunsTheReportingInterval() {
        XCTAssertEqual(ReportPolicy.nextDue(now: 1000, produced: false, failures: 40, interval: 1800),
                       1120, accuracy: 0.001)
    }

    // MARK: identities

    func testPhysicalIDExtraction() {
        XCTAssertEqual(BatteryEngine.physicalID(of: "app.batteryharbor.046d:c547:51576832.1"),
                       "046d:c547:51576832")
        XCTAssertEqual(BatteryEngine.physicalID(of: "app.batteryharbor.373b:11d9:51445760.0"),
                       "373b:11d9:51445760")
        XCTAssertNil(BatteryEngine.physicalID(of: "bt:0F1E2D3C"))
        XCTAssertNil(BatteryEngine.physicalID(of: "app.batteryharbor."))
    }

    func testMovedDongleAdoptsItsOldIdentity() {
        let old = "app.batteryharbor.046d:c547:00110000.1"
        let adopted = BatteryEngine.adoptableIdentities(known: [old], present: ["046d:c547:00220000"])
        XCTAssertEqual(adopted.map(\.old), [old])
        XCTAssertEqual(adopted.map(\.new), ["app.batteryharbor.046d:c547:00220000.1"])
    }

    func testTwoSlotsOfOneReceiverMoveTogether() {
        let one = "app.batteryharbor.046d:c547:00110000.1"
        let two = "app.batteryharbor.046d:c547:00110000.2"
        let adopted = BatteryEngine.adoptableIdentities(known: [one, two], present: ["046d:c547:00220000"])
        XCTAssertEqual(Set(adopted.map(\.new)),
                       ["app.batteryharbor.046d:c547:00220000.1", "app.batteryharbor.046d:c547:00220000.2"])
    }

    func testAmbiguousCandidatesAreNeverAdopted() {
        let old = "app.batteryharbor.046d:c547:00110000.1"
        let adopted = BatteryEngine.adoptableIdentities(known: [old],
                                                        present: ["046d:c547:00220000", "046d:c547:00330000"])
        XCTAssertTrue(adopted.isEmpty, "two identical receivers must not be guessed")
    }

    func testSameModelReceiversWithDifferentSlotsAreStillAmbiguous() {
        let first = "app.batteryharbor.046d:c547:00110000.1"
        let second = "app.batteryharbor.046d:c547:00220000.2"
        let adopted = BatteryEngine.adoptableIdentities(known: [first, second], present: ["046d:c547:00330000"])
        XCTAssertTrue(adopted.isEmpty, "A new receiver must not inherit a mix of slots from two old receivers")
    }

    func testReceiverStillPresentIsNotAdopted() {
        let old = "app.batteryharbor.046d:c547:00110000.1"
        XCTAssertTrue(BatteryEngine.adoptableIdentities(known: [old], present: ["046d:c547:00110000"]).isEmpty)
    }

    func testDifferentProductIsNeverAdopted() {
        let old = "app.batteryharbor.046d:c547:00110000.1"
        XCTAssertTrue(BatteryEngine.adoptableIdentities(known: [old], present: ["046d:c548:00220000"]).isEmpty,
                      "another receiver model is another device")
    }

    func testUnknownIdentityFormatIsIgnored() {
        XCTAssertTrue(BatteryEngine.adoptableIdentities(known: ["nonsense"], present: ["046d:c547:00220000"]).isEmpty)
    }

    // MARK: Bluetooth rows

    func testDroppedLinkKeepsTheCachedValue() {
        let entry: [String: Any] = ["updated": 1000.0, "percent": 64, "name": "K3 Max", "category": "Keyboard"]
        let row = BluetoothBattery.row(identity: "bt:1", entry: entry, linked: false, sampled: false, now: 1200)
        XCTAssertEqual(row?.sample?.percent, 64)
        XCTAssertEqual(row?.connected, false)
        XCTAssertEqual(row?.fresh, false)
        XCTAssertEqual(row?.category, "Keyboard")
    }

    func testConnectedButSilentDeviceStaysOnlineThroughTheGracePeriod() {
        let entry: [String: Any] = ["updated": 1000.0, "percent": 64, "name": "K3 Max"]
        let fresh = BluetoothBattery.row(identity: "bt:1", entry: entry, linked: true, sampled: true, now: 1000 + 900)
        XCTAssertEqual(fresh?.fresh, true)

        let stale = BluetoothBattery.row(identity: "bt:1", entry: entry, linked: true, sampled: true, now: 1000 + 3600)
        XCTAssertEqual(stale?.connected, true, "the link is up, only the reading is old")
        XCTAssertEqual(stale?.fresh, false)
    }

    func testReconnectedDeviceNeedsANewSampleEvenWithRecentCache() {
        let entry: [String: Any] = ["updated": 1000.0, "percent": 64, "name": "K3 Max"]
        let row = BluetoothBattery.row(identity: "bt:1", entry: entry, linked: true, sampled: false, now: 1200)
        XCTAssertEqual(row?.connected, true)
        XCTAssertEqual(row?.sample?.percent, 64)
        XCTAssertEqual(row?.fresh, false)
        XCTAssertEqual(row?.status, "已连接 · 暂无新读数")
    }

    func testEntryWithoutTimestampIsIgnored() {
        XCTAssertNil(BluetoothBattery.row(identity: "bt:1", entry: ["percent": 50], linked: false, sampled: false, now: 100))
    }

    func testFirstBluetoothConnectionIsOnlineWithoutInventingAReading() {
        let row = BluetoothBattery.row(identity: "bt:1", entry: ["name": "K3 Max"], linked: true, sampled: false, now: 100)
        XCTAssertEqual(row?.connected, true)
        XCTAssertEqual(row?.fresh, false)
        XCTAssertNil(row?.sample)
    }

    // MARK: Bluetooth category

    func testRemoteNameIsNotAKeyboard() {
        XCTAssertTrue(BluetoothBattery.looksLikeRemote("小米蓝牙语音遥控器"))
        XCTAssertTrue(BluetoothBattery.looksLikeRemote("Xiaomi Bluetooth Remote"))
        XCTAssertTrue(BluetoothBattery.looksLikeRemote("Apple TV Remote"))
        XCTAssertFalse(BluetoothBattery.looksLikeRemote("Keychron K3 Max"))
        XCTAssertFalse(BluetoothBattery.looksLikeRemote("MX Master 3S"))
        XCTAssertFalse(BluetoothBattery.looksLikeRemote("Remote-Controlled Mouse"))
    }
}
