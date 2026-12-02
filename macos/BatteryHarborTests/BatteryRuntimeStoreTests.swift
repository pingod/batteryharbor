import XCTest
@testable import BatteryHarbor
@testable import BatteryHarborCore

/// The tracker uses only these three defaults operations. Keep every byte in
/// memory and count actual archive replacements, including during an idle replay.
private final class RuntimeDefaults: UserDefaults {
    var archive: Data?
    var writes = 0
    override func data(forKey defaultName: String) -> Data? { archive }
    override func set(_ value: Any?, forKey defaultName: String) { archive = value as? Data; writes += 1 }
    override func removeObject(forKey defaultName: String) { archive = nil; writes += 1 }
}

final class BatteryRuntimeStoreTests: XCTestCase {
    @MainActor
    func testCheckpointRestartSleepAndDeletion() async throws {
        let defaults = RuntimeDefaults()
        var tracker = BatteryRuntimeStore(defaults: defaults)
        var mouse = DeviceStore(demo: .full).wireless[3]
        let origin = Date().addingTimeInterval(-86400)
        func ingest(_ minute: Int, _ percent: Int, deleted: Bool = false) {
            mouse.updated = origin.addingTimeInterval(Double(minute)*60)
            mouse.percent = percent
            tracker.update([mouse], source: .receiver, maxGap: 3601, deleted: deleted ? [mouse.id: true] : [:])
        }
        for hour in 0...15 { ingest(hour*60, 90-hour) }
        XCTAssertEqual(tracker.result(for: mouse, source: .receiver)?.label, "约 78 小时")
        XCTAssertEqual(defaults.writes, 3)
        for _ in 0..<3600 { ingest(900, 75) }
        tracker.flush()
        XCTAssertEqual(defaults.writes, 3)
        let archive = try XCTUnwrap(defaults.archive)
        XCTAssertLessThan(archive.count, 1024)
        print("Runtime replay: one receiver, \(archive.count) archived bytes, \(defaults.writes) checkpoints, 3600 duplicate publications")
        tracker = BatteryRuntimeStore(defaults: defaults)
        ingest(960, 30)
        XCTAssertEqual(tracker.result(for: mouse, source: .receiver), .learning)
        ingest(1020, 29)
        XCTAssertEqual(tracker.result(for: mouse, source: .receiver)?.label, "约 29 小时")
        tracker.interrupt(acceptNewerThan: origin.addingTimeInterval(1100*60))
        ingest(1020, 29)
        XCTAssertNil(tracker.result(for: mouse, source: .receiver))
        ingest(1101, 18)
        XCTAssertEqual(tracker.result(for: mouse, source: .receiver), .learning)
        tracker.forget(mouse.id)
        XCTAssertNil(defaults.archive)
        for hour in 0...17 { ingest(1110+hour*5, 55-hour, deleted: true) }
        tracker.flush()
        XCTAssertNil(defaults.archive)
    }

    @MainActor
    func testReportedTimeAndFallback() async {
        let tracker = BatteryRuntimeStore(defaults: RuntimeDefaults())
        var device = DeviceStore(demo: .full).bluetooth[0]
        let now = Date()
        device.updated = now
        device.reportedTime = BatteryTimeStatus(data: Data([0, 30, 0, 0]), at: now)
        func feed(_ at: Date) -> DeviceRuntime? {
            tracker.update([device], source: .ble, maxGap: 180, deleted: [:], now: at)
            return tracker.result(for: device, source: .ble)
        }
        XCTAssertEqual(feed(now), .estimate(hours: 0.5, reported: true))
        XCTAssertEqual(feed(now.addingTimeInterval(1801)), .learning)
        device.reportedTime = BatteryTimeStatus(data: Data([2, 30, 0, 0, 6, 0, 0]), at: now)
        XCTAssertNil(feed(now))
        device.reportedTime = BatteryTimeStatus(data: Data([0, 1, 0, 0]), at: now)
        XCTAssertEqual(feed(now.addingTimeInterval(61)), .learning)
        device.reportedTime = nil
        device.runtimeEligible = false
        XCTAssertNil(feed(now))
        device.runtimeEligible = true
        device.connected = false
        XCTAssertNil(feed(now))
    }

    @MainActor
    func testAppleComponentsAndMissingEar() async throws {
        let json = #"{"SPBluetoothDataType":[{"device_connected":[{"Test Buds":{"device_address":"test-address","device_batteryLevelLeft":"80%","device_batteryLevelRight":"60%","device_batteryLevelCase":"2%"}}]}]}"#
        var row = try XCTUnwrap(AppleBatteryScanner.parse(Data(json.utf8)).first)
        XCTAssertEqual(row.percent, 2)
        XCTAssertEqual(row.earbuds, EarbudLevels(left: 80, right: 60))
        let tracker = BatteryRuntimeStore(defaults: RuntimeDefaults())
        let origin = Date().addingTimeInterval(-3600)
        func feed(_ tick: Int, left: Int?, right: Int?) -> DeviceRuntime? {
            row.updated = origin.addingTimeInterval(Double(tick)*120)
            row.earbuds = EarbudLevels(left: left, right: right)
            tracker.update([row], source: .apple, maxGap: 360, deleted: [:], now: row.updated!)
            return tracker.result(for: row, source: .apple)
        }
        for tick in 0...30 { _ = feed(tick, left: 80-tick, right: 60-tick) }
        XCTAssertEqual(tracker.result(for: row, source: .apple)?.label, "双耳约 1 小时")
        XCTAssertEqual(feed(31, left: 49, right: nil)?.label, "左耳约 2 小时")
        XCTAssertNil(feed(32, left: nil, right: nil))
        XCTAssertEqual(feed(33, left: nil, right: 10), .learning)
    }
}
