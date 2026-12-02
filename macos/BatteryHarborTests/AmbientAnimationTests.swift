import AppKit
import XCTest
@testable import BatteryHarbor

/// Regression guard for issue #4: ambient motion must stay on Core Animation layers instead
/// of SwiftUI's `repeatForever`, which rebuilt the whole hosting view's display list every
/// frame. The CPU side is checked by `scripts/perf_window_cpu.sh`; these assertions keep the
/// layer wiring itself honest on every `swift test` run.
@MainActor
final class AmbientAnimationTests: XCTestCase {
    func testWatchBarsAnimateAllFourLayersOnlyWhenRequested() {
        let view = HarborWatchBarsHostView(frame: NSRect(x: 0, y: 0, width: 14, height: 11))
        view.layout()
        XCTAssertEqual(view.activeAnimationCount, 0)

        view.setAnimating(true)
        XCTAssertEqual(view.activeAnimationCount, 4)

        view.setAnimating(false)
        XCTAssertEqual(view.activeAnimationCount, 0)
    }

    func testBoltPulseStartsAndStopsItsLayerAnimation() {
        let view = HarborBoltPulseHostView(size: 12)
        XCTAssertEqual(view.activeAnimationCount, 0)

        view.setAnimating(true)
        XCTAssertEqual(view.activeAnimationCount, 1)

        view.setAnimating(false)
        XCTAssertEqual(view.activeAnimationCount, 0)
    }
}
