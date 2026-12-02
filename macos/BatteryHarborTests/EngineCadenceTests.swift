import XCTest
@testable import BatteryHarborCore

/// The scan thread must sleep between passes. Its run-loop mode used to hold no sources, where
/// `CFRunLoopRunInMode` returns at once, so the scan ran back to back thousands of times a
/// second and every pass leaked its autoreleased Foundation objects (a running copy of the app
/// reached 17 GB in half an hour).
final class EngineCadenceTests: XCTestCase {
    /// Use the real scheduler thread and idle run loop but no physical receiver or host defaults.
    private func makeEngine() -> BatteryEngine {
        makeReplayEngine()
    }

    @discardableResult
    private func wait(_ timeout: TimeInterval, until condition: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if condition() { return true }
            Thread.sleep(forTimeInterval: 0.05)
        }
        return condition()
    }

    func testScanLoopWaitsBetweenPasses() {
        let engine = makeEngine()
        engine.start()
        Thread.sleep(forTimeInterval: 2.0)
        engine.stop()
        Thread.sleep(forTimeInterval: 1.2)  // let the pass in flight unwind

        XCTAssertGreaterThanOrEqual(engine.scanCount, 1, "the first pass runs immediately")
        XCTAssertLessThanOrEqual(engine.scanCount, 2,
                                 "passes must be ~10 s apart, saw \(engine.scanCount) in 2 s")
    }

    func testSecondStartDoesNotAddASecondLoop() {
        let engine = makeEngine()
        engine.start()
        engine.start()
        Thread.sleep(forTimeInterval: 2.0)
        engine.stop()
        Thread.sleep(forTimeInterval: 1.2)

        XCTAssertLessThanOrEqual(engine.scanCount, 2,
                                 "a repeated start() must not run two scan loops")
    }

    func testRestartAfterStopScansAgain() {
        let engine = makeEngine()
        engine.start()
        XCTAssertTrue(wait(3) { engine.scanCount >= 1 }, "first pass")

        engine.stop()
        XCTAssertTrue(wait(4) { !engine.isRunning }, "the scan thread leaves after stop()")

        let before = engine.scanCount
        engine.start()
        defer { engine.stop() }
        XCTAssertTrue(wait(4) { engine.scanCount > before }, "start() after stop() must scan again")
    }
}