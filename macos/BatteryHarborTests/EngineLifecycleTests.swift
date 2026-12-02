import XCTest
@testable import BatteryHarborCore

/// `stop()` is asynchronous: it clears a flag and the scan thread leaves after the pass in
/// flight. Calling `start()` in that window used to hit `guard !running` and return without
/// spawning anything — the old thread then exited and the engine stayed idle forever with no
/// error anywhere. These tests pin the handoff.
final class EngineLifecycleTests: XCTestCase {
    private func makeEngine() -> BatteryEngine { makeReplayEngine() }

    @discardableResult
    private func wait(_ timeout: TimeInterval, until condition: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if condition() { return true }
            Thread.sleep(forTimeInterval: 0.05)
        }
        return condition()
    }

    /// The regression: stop immediately followed by start must scan again, not go dark.
    func testImmediateRestartAfterStopKeepsScanning() {
        let engine = makeEngine()
        engine.start()
        XCTAssertTrue(wait(3) { engine.scanCount >= 1 }, "first pass")
        engine.stop()
        // Deliberately no wait for isRunning == false: this is the race window.
        engine.start()
        defer { engine.stop() }

        XCTAssertTrue(wait(4) { engine.scanCount >= 2 },
                      "start() right after stop() must resume scanning")
        XCTAssertTrue(engine.isRunning)
    }

    /// A repeated start must not leave two loops behind, even across a restart.
    func testRestartNeverRunsTwoLoops() {
        let engine = makeEngine()
        engine.start()
        XCTAssertTrue(wait(3) { engine.scanCount >= 1 }, "first pass")
        engine.stop()
        engine.start()
        engine.start()
        engine.start()
        defer { engine.stop() }
        Thread.sleep(forTimeInterval: 2.0)

        XCTAssertLessThanOrEqual(engine.scanCount, 3,
                                 "three extra start() calls must not multiply the cadence")
    }

    /// `isRunning` reports the thread, not the request, so stop() may return while true.
    func testStopIsAsynchronousAndEventuallySettles() {
        let engine = makeEngine()
        engine.start()
        XCTAssertTrue(wait(3) { engine.isRunning })
        engine.stop()
        XCTAssertTrue(wait(5) { !engine.isRunning }, "stop() must eventually retire the thread")
    }

    /// Alternating start/stop from many threads must leave a working engine, not a deadlock
    /// or a half-retired phase.
    func testConcurrentStartStopStress() {
        let engine = makeEngine()
        DispatchQueue.concurrentPerform(iterations: 24) { index in
            if index.isMultiple(of: 2) {
                engine.start()
            } else {
                engine.stop()
            }
        }
        engine.start()
        defer { engine.stop() }
        XCTAssertTrue(wait(5) { engine.isRunning }, "the engine must be usable after the stress")
        let before = engine.scanCount
        // `scanCount` only advances when the HID list is enumerated, and enumeration is
        // throttled to once every 10 seconds. The final start() may legitimately be a no-op
        // because a stress start already left the loop running, so force the next pass
        // instead of waiting for the enumerate timer.
        engine.kick()
        XCTAssertTrue(wait(5) { engine.scanCount > before }, "and must still scan")
    }
}