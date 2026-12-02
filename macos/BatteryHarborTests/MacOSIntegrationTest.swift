import Foundation
import XCTest

/// Test cases that touch the host's HID devices or system battery menu are opt-in.
/// Running `swift test` on a developer Mac or CI must not perform those operations.
enum MacOSIntegrationTest {
    static func requireOptIn() throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["BATTERYHARBOR_RUN_MACOS_INTEGRATION_TESTS"] == "1",
            "Touches host IOKit state; opt in with BATTERYHARBOR_RUN_MACOS_INTEGRATION_TESTS=1."
        )
    }
}
