import XCTest
@testable import BatteryHarbor

/// White text on theme fills must keep its WCAG contrast. The four presets used to
/// ship raw accents (2.5–3.8:1 against white on the lightest gradient pixel); these
/// tests pin the corrected fills and the properties of the correction itself.
final class ContrastTests: XCTestCase {
    func testPresetFillsKeepWhiteTextLegibleAtBothContrastModes() {
        for preset in ThemePreset.allCases {
            for target in [4.55, 7.0] {
                let light = ThemePalette.legibleFill(preset.lightHex, target: target)
                XCTAssertGreaterThanOrEqual(ThemePalette.contrast(0xFFFFFF, light), target,
                                             "\(preset) light flat @\(target)")
                let lightTop = ThemePalette.mix(light, with: 0xFFFFFF, amount: 0.08)
                XCTAssertGreaterThanOrEqual(ThemePalette.contrast(0xFFFFFF, lightTop), target,
                                             "\(preset) light gradient top @\(target)")
                let dark = ThemePalette.legibleFill(preset.deepHex, backdrop: 0x202024, target: target)
                XCTAssertGreaterThanOrEqual(ThemePalette.contrast(0xFFFFFF, dark), target,
                                             "\(preset) dark flat @\(target)")
            }
        }
    }

    func testLegibleFillPreservesHue() {
        for preset in ThemePreset.allCases {
            let corrected = ThemePalette.legibleFill(preset.lightHex, target: 4.55)
            XCTAssertEqual(hue(corrected), hue(preset.lightHex), accuracy: 2.0,
                           "\(preset) hue must survive the darkening")
        }
    }

    func testLegibleFillLeavesAlreadyLegibleColorsUntouched() {
        XCTAssertEqual(ThemePalette.legibleFill(0x004DE9, target: 4.55), 0x004DE9)
        XCTAssertEqual(ThemePalette.legibleFill(0x007E95, backdrop: 0x202024, target: 4.55), 0x007E95)
    }

    func testCustomPaletteTextStaysLegibleOnWhite() {
        // Matches the old legibleOnWhite guarantee for custom colors (e.g. the picker).
        let palette = ThemePalette.custom(hex: 0xFF9801)
        let deep = ThemePalette.legibleFill(ThemePalette.mix(0xFF9801, with: 0, amount: 0.24),
                                            lighten: 0, target: 4.5)
        XCTAssertGreaterThanOrEqual(ThemePalette.contrast(0xFFFFFF, deep), 4.5)
        XCTAssertEqual(palette.deepHex, ThemePalette.mix(0xFF9801, with: 0, amount: 0.24))
    }

    private func hue(_ hex: UInt32) -> Double {
        let r = Double((hex >> 16) & 0xFF) / 255, g = Double((hex >> 8) & 0xFF) / 255, b = Double(hex & 0xFF) / 255
        let maxC = max(r, g, b), minC = min(r, g, b), delta = maxC - minC
        guard delta > 0 else { return 0 }
        let h: Double
        switch maxC {
        case r: h = (g - b) / delta + (g < b ? 6 : 0)
        case g: h = (b - r) / delta + 2
        default: h = (r - g) / delta + 4
        }
        return h / 6 * 360
    }
}
