import XCTest
@testable import BatteryHarborCore

final class AppearancePreferencesTests: XCTestCase {
    func testAppearancePreferencesRoundTrip() {
        let preferences = StoredAppearance(defaults: MemoryPreferenceValues())
        XCTAssertEqual(preferences.themePreset, "harbor")
        XCTAssertEqual(preferences.deviceLayout, "list")
        preferences.themePreset = "lagoon"
        XCTAssertEqual(preferences.themePreset, "lagoon")

        preferences.themeCustomHex = 0x12AB34
        XCTAssertEqual(preferences.themeCustomHex, 0x12AB34)

        preferences.themeCustomHex = nil
        XCTAssertNil(preferences.themeCustomHex)

        preferences.deviceLayout = "cards"
        XCTAssertEqual(preferences.deviceLayout, "cards")
    }

    func testUnknownStoredValuesAreReadBackVerbatim() {
        // The app validates and falls back to defaults; preferences only store strings.
        let preferences = StoredAppearance(defaults: MemoryPreferenceValues())
        preferences.themePreset = "not-a-theme"
        XCTAssertEqual(preferences.themePreset, "not-a-theme")
        preferences.deviceLayout = "not-a-layout"
        XCTAssertEqual(preferences.deviceLayout, "not-a-layout")
    }
}
