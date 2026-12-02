import XCTest
@testable import BatteryHarborCore

/// `CGDisplayRegisterReconfigurationCallback` keeps one entry per registration, and removal
/// only matches when the function pointer *and* the user info are identical. The controller
/// used to register on every `start()` and never remove: stop/start cycles piled up entries,
/// and after the controller was released the stored `Unmanaged` pointer dangled — plugging or
/// unplugging a display then crashed the app. These tests pin the symmetric teardown.
final class DisplayRegistrationTests: XCTestCase {
    func testInstallThenRemoveLeavesNothingRegistered() {
        let controller = DisplayController()
        XCTAssertEqual(controller.displayCallbackRegistrations, 0)
        controller.installDisplayRegistrations()
        XCTAssertEqual(controller.displayCallbackRegistrations, 1)
        controller.removeDisplayRegistrations()
        XCTAssertEqual(controller.displayCallbackRegistrations, 0)
    }

    func testRepeatedInstallDoesNotAccumulateEntries() {
        let controller = DisplayController()
        for _ in 0..<5 { controller.installDisplayRegistrations() }
        XCTAssertEqual(controller.displayCallbackRegistrations, 1,
                       "a second start() must not add another registration")
    }

    func testRepeatedRemoveIsIdempotent() {
        let controller = DisplayController()
        controller.installDisplayRegistrations()
        controller.removeDisplayRegistrations()
        controller.removeDisplayRegistrations()
        controller.removeDisplayRegistrations()
        XCTAssertEqual(controller.displayCallbackRegistrations, 0)
    }

    /// Deinit must drop the registration, or the next display change calls into freed memory.
    func testDeinitRemovesRegistration() {
        var controller: DisplayController? = DisplayController()
        controller?.installDisplayRegistrations()
        XCTAssertEqual(controller?.displayCallbackRegistrations, 1)
        controller = nil
        // The callback table is process-wide; a second controller installing afterwards must
        // still land exactly one entry, which only holds if deinit removed the first.
        let fresh = DisplayController()
        fresh.installDisplayRegistrations()
        XCTAssertEqual(fresh.displayCallbackRegistrations, 1)
        fresh.removeDisplayRegistrations()
    }

    /// Registering, removing and re-registering must not leave a stale box behind: the
    /// retained context is released on removal, so this would over-release without the
    /// explicit `release()` in `removeDisplayRegistrations()`.
    func testReinstallAfterRemoveWorks() {
        let controller = DisplayController()
        for _ in 0..<3 {
            controller.installDisplayRegistrations()
            controller.removeDisplayRegistrations()
        }
        XCTAssertEqual(controller.displayCallbackRegistrations, 0)
        controller.installDisplayRegistrations()
        XCTAssertEqual(controller.displayCallbackRegistrations, 1)
        controller.removeDisplayRegistrations()
    }
}