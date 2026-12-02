import XCTest
@testable import BatteryHarborCore

final class DeviceDeletionTests: XCTestCase {
    // MARK: what gets recorded at delete time

    func testDeletingAnOnlineDeviceIsTemporary() {
        XCTAssertEqual(DeviceDeletionPolicy.state(isOnline: true), .untilRescan)
    }

    func testDeletingAnOfflineOrNeverConnectedDeviceWaitsForReconnect() {
        XCTAssertEqual(DeviceDeletionPolicy.state(isOnline: false), .untilReconnect)
    }

    // MARK: automatic reloads

    func testAutomaticReloadNeverRestoresAnOnlineDeletion() {
        XCTAssertFalse(DeviceDeletionPolicy.shouldRestoreOnReload(.untilRescan, isOnlineNow: true),
                       "deleting a connected device must hide it until the user asks to rescan")
    }

    func testAutomaticReloadRestoresAnOfflineDeletionWhenItReconnects() {
        XCTAssertTrue(DeviceDeletionPolicy.shouldRestoreOnReload(.untilReconnect, isOnlineNow: true))
        XCTAssertFalse(DeviceDeletionPolicy.shouldRestoreOnReload(.untilReconnect, isOnlineNow: false))
    }

    // MARK: explicit rescan

    func testRescanRestoresADeviceDeletedWhileOnlineAndStillOnline() {
        XCTAssertEqual(DeviceDeletionPolicy.rescanOutcome(.untilRescan, isOnlineNow: true), .restore)
    }

    func testRescanDoesNotRestoreAnOfflineDeletion() {
        XCTAssertEqual(DeviceDeletionPolicy.rescanOutcome(.untilReconnect, isOnlineNow: true), .keep)
        XCTAssertEqual(DeviceDeletionPolicy.rescanOutcome(.untilReconnect, isOnlineNow: false), .keep)
    }

    func testOnlineDeleteThatWentOfflineWaitsForItsNextConnection() {
        XCTAssertEqual(DeviceDeletionPolicy.rescanOutcome(.untilRescan, isOnlineNow: false), .waitForReconnect)
    }

    /// The three product cases, spelled out as one sequence each.
    func testUserScenarios() {
        // 1. Connected device: delete → rescan while still connected → comes back.
        var state = DeviceDeletionPolicy.state(isOnline: true)
        XCTAssertEqual(DeviceDeletionPolicy.rescanOutcome(state, isOnlineNow: true), .restore)

        // 2. Old offline device: delete → rescan (still offline) → stays hidden.
        state = DeviceDeletionPolicy.state(isOnline: false)
        XCTAssertEqual(DeviceDeletionPolicy.rescanOutcome(state, isOnlineNow: false), .keep)
        XCTAssertFalse(DeviceDeletionPolicy.shouldRestoreOnReload(state, isOnlineNow: false))

        // 3. Never-connected placeholder: delete → first real connection → appears.
        state = DeviceDeletionPolicy.state(isOnline: false)
        XCTAssertTrue(DeviceDeletionPolicy.shouldRestoreOnReload(state, isOnlineNow: true))
    }
}
