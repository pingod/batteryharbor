import XCTest
@testable import BatteryHarbor

@MainActor
final class DDCSliderStateTests: XCTestCase {
    func testRequestedValueWinsUntilTheMeasuredValueConfirmsIt() {
        let state = DDCSliderState()

        state.userChanged(to: 72)

        XCTAssertTrue(state.isPending)
        XCTAssertEqual(state.displayed(measured: 54), 72)

        // The store can publish an older DDC reading while the write is in flight.
        state.synchronize(with: 54)
        XCTAssertEqual(state.displayed(measured: 54), 72)

        state.synchronize(with: 72)
        XCTAssertFalse(state.isPending)
        XCTAssertEqual(state.displayed(measured: 72), 72)
    }

    func testStaleMeasuredValueCannotStealTheThumbDuringADrag() {
        let state = DDCSliderState()
        state.beginEditing()
        state.userChanged(to: 40)

        state.synchronize(with: 80)

        XCTAssertEqual(state.displayed(measured: 80), 40)
    }

    func testMatchingMeasuredValueConfirmsEvenWhileDragging() {
        let state = DDCSliderState()
        state.beginEditing()
        state.userChanged(to: 40)

        state.synchronize(with: 40)

        XCTAssertFalse(state.isPending)
        XCTAssertEqual(state.displayed(measured: 40), 40)
    }

    func testUnconfirmedRequestSettlesBackToMeasuredValue() async {
        let state = DDCSliderState(settleDelay: .milliseconds(30))
        state.userChanged(to: 10)

        try? await Task.sleep(for: .milliseconds(120))

        XCTAssertFalse(state.isPending)
        XCTAssertEqual(state.displayed(measured: 80), 80)
    }
}
