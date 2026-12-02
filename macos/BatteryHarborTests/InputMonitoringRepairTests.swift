import Foundation
import XCTest
@testable import BatteryHarborCore

final class InputMonitoringRepairTests: XCTestCase {
    private let visited = Date(timeIntervalSince1970: 1_000_000)

    func testGrantedOrUndecidedNeverNeedsReset() {
        let later = visited.addingTimeInterval(600)
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .granted, visitedAt: visited, now: later))
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .granted, visitedAt: nil, now: later))
        // A never-asked record still has a working request path, so the plain hint is enough.
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .notDetermined, visitedAt: visited, now: later))
    }

    func testFirstDenialOnlyPointsAtSettings() {
        let later = visited.addingTimeInterval(600)
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .denied, visitedAt: nil, now: later))
    }

    func testDenialAfterTheUserHasVisitedThePaneNeedsAReset() {
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .denied, visitedAt: visited,
                                                        now: visited.addingTimeInterval(5)))
        XCTAssertTrue(InputMonitoringRepair.needsReset(state: .denied, visitedAt: visited,
                                                       now: visited.addingTimeInterval(30)))
        // The grace is a UI delay, not a hidden threshold: passing it explicitly must agree.
        XCTAssertTrue(InputMonitoringRepair.needsReset(state: .denied, visitedAt: visited,
                                                       now: visited.addingTimeInterval(4), grace: 3))
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .denied, visitedAt: visited,
                                                        now: visited.addingTimeInterval(4), grace: 60))
    }

    /// A grant that arrives late must win over a pending hint: the record now matches, so
    /// nothing needs resetting even though the user did visit the pane.
    func testALateGrantClearsTheSuggestion() {
        let later = visited.addingTimeInterval(600)
        XCTAssertTrue(InputMonitoringRepair.needsReset(state: .denied, visitedAt: visited, now: later))
        XCTAssertFalse(InputMonitoringRepair.needsReset(state: .granted, visitedAt: visited, now: later))
    }
}