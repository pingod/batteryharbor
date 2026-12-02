import XCTest
@testable import BatteryHarborCore

final class DischargeEstimatorTests: XCTestCase {
    private func read(_ model: inout DischargeEstimator, _ level: Int, _ minute: Int,
                      step: Int = 1, charging: Bool? = false, since: Date? = nil) -> DischargeEstimator.Forecast {
        model.observe(percent: level, at: Date(timeIntervalSinceReferenceDate: Double(minute * 60)),
                      charging: charging, full: nil, quantum: step, maxGap: 3601, connectedSince: since)
    }

    func testLearningBoundedWindowAndContinuity() {
        var model = DischargeEstimator()
        for hour in 0...30 {
            let result = read(&model, 95-hour, hour*60)
            if hour < 15 { XCTAssertEqual(result, .learning) }
            if hour >= 15 { XCTAssertEqual(result, .hours(Double(95-hour))) }
        }
        XCTAssertEqual(model.summary.recent.count, 3)
        let saved = model.summary
        for _ in 0..<100 { _ = read(&model, 65, 1800) }
        _ = read(&model, 80, 1)
        XCTAssertEqual(model.summary, saved)
        let newSession = Date(timeIntervalSinceReferenceDate: 1830*60)
        XCTAssertEqual(read(&model, 42, 1860, since: newSession), .learning)
        XCTAssertEqual(model.summary, saved)
        XCTAssertEqual(read(&model, 30, 2500), .learning)
        XCTAssertEqual(model.summary, saved)
        XCTAssertEqual(read(&model, 30, 2501, charging: true), .unavailable)
        XCTAssertEqual(read(&model, 40, 2510, charging: nil), .learning)
        XCTAssertEqual(read(&model, 40, 2570, charging: nil), .learning)
        XCTAssertEqual(read(&model, 39, 2630, charging: nil), .hours(39))
    }

    func testReboundsAndUnexpectedPlateau() {
        var model = DischargeEstimator()
        for minute in 0..<60 { _ = read(&model, 55 + minute % 2, minute) }
        XCTAssertTrue(model.summary.recent.isEmpty)
        XCTAssertEqual(model.summary.pending.drop, 0)
        model.interrupt()
        for hour in 0...15 { _ = read(&model, 87-hour, (hour+1)*60) }
        XCTAssertEqual(model.forecast, .hours(72))
        for hour in 17...22 { _ = read(&model, 72, hour*60) }
        XCTAssertEqual(model.forecast, .variable)
        XCTAssertEqual(read(&model, 95, 23*60, charging: nil), .learning)
    }

    /// Keep the synthetic trace fixed when comparing policies. Score both error
    /// and coverage so dropping difficult predictions cannot look like a win.
    func testQuantizedDischargeReplay() throws {
        var model = DischargeEstimator()
        var errors: [Double] = []
        var eligible = 0
        for tick in 0...200 {
            let truth = 100 - Double(tick) * 0.5
            let level = Int((truth / 5).rounded()) * 5
            let result = read(&model, level, tick*15, step: 5)
            guard level > 0 && level < 100 else { continue }
            eligible += 1
            if case let .hours(estimate) = result { errors.append(abs(estimate - truth/2)) }
        }
        XCTAssertEqual(eligible, 190)
        XCTAssertEqual(errors.count, 110)
        XCTAssertEqual(try median(errors), 0.625, accuracy: 0.000_001)
    }

    private func median(_ errors: [Double]) throws -> Double {
        let sorted = errors.sorted()
        let middle = sorted.count / 2
        let upper = try XCTUnwrap(sorted.dropFirst(middle).first)
        return sorted.count.isMultiple(of: 2) ? (sorted[middle - 1] + upper) / 2 : upper
    }

    /// The user switches from 2 to 5 percentage points per hour at hour 20.
    /// Only score subsequent readings; predictions before the switch cannot see it.
    func testAdaptsAfterLoadChange() throws {
        var model = DischargeEstimator()
        var postSwitchErrors: [Double] = []
        var eligible = 0
        for tick in 0...128 {
            let hour = Double(tick) / 4
            let level = Int((100 - 2 * min(hour, 20) - 5 * max(0, hour - 20)).rounded())
            let result = read(&model, level, tick * 15)
            if hour > 20, level > 0 {
                eligible += 1
                if case let .hours(estimate) = result { postSwitchErrors.append(abs(estimate - (32 - hour))) }
            }
        }
        XCTAssertEqual(eligible, 47)
        XCTAssertEqual(postSwitchErrors.count, 37)
        XCTAssertEqual(try median(postSwitchErrors), 0.05, accuracy: 0.000_001)
    }

    func testCompatibleWindowChangeKeepsNewestCompletedIntervals() {
        var baseline = DischargeEstimator()
        for hour in 0...24 { _ = read(&baseline, 92-hour, hour*60) }
        let summary = baseline.summary
        let candidate = DischargeEstimator(summary: summary, policy: .init(window: 2))
        XCTAssertEqual(candidate.summary.recent, Array(summary.recent.suffix(2)))
        XCTAssertEqual(candidate.summary.pending, summary.pending)
        XCTAssertEqual(baseline.summary.recent.count, 3)
    }

    func testBluetoothTimeStatusEncodingAndSentinels() throws {
        let now = Date()
        func status(_ bytes: [UInt8]) -> BatteryTimeStatus? { .init(data: Data(bytes), at: now) }
        XCTAssertEqual(status([0, 0x34, 0x12, 1])?.minutes, 0x11234)
        XCTAssertEqual(status([1, 60, 0, 0, 4, 0, 0])?.minutes, 60)
        XCTAssertEqual(status([3, 2, 0, 0, 5, 0, 0, 10, 0, 0])?.charging, true)
        XCTAssertNil(try XCTUnwrap(status([0, 255, 255, 255])).minutes)
        XCTAssertNil(try XCTUnwrap(status([0, 254, 255, 255])).minutes)
        XCTAssertNil(status([2, 30, 0, 0]))
        XCTAssertNil(status([4, 30, 0, 0]))
        XCTAssertNil(status([0, 30, 0, 0, 0]))
        XCTAssertEqual(status([0, 0, 0, 0])?.minutes, 0)
        XCTAssertFalse(try XCTUnwrap(status([0, 60, 0, 0])).isFresh(at: now.addingTimeInterval(1801)))
    }
}
