import AppKit
import SwiftUI

/// Bundled brand glyphs for device categories, with SF Symbols as the fallback.
@MainActor
enum DeviceIcon {
    private static let names: [String: String] = [
        "Mouse": "mouse",
        "Keyboard": "keyboard",
        "Display": "display",
        "Gamepad": "gamepad",
        "Joystick": "gamepad",
        "Headset": "headset",
        "Headphones": "headset",
        "Audio": "headset",
        "Speaker": "speaker",
        "Camera": "camera",
        "Trackpad": "trackpad",
        "Receiver": "dongle",
        "System": "dongle",
    ]

    /// Decoded once per category: the rows re-render on every `DeviceStore.reload()`, and
    /// re-reading the PNG each time kept handing ImageIO new image sources.
    private static var cache: [String: NSImage] = [:]

    static func image(for category: String) -> NSImage? {
        if let cached = cache[category] { return cached }
        guard let name = names[category],
              let url = Bundle.main.url(forResource: name, withExtension: "png", subdirectory: "DeviceIcons"),
              let image = NSImage(contentsOf: url)
        else { return nil }
        cache[category] = image
        return image
    }
}

/// Draws a bundled device glyph, falling back to the SF Symbol for unknown categories.
struct DeviceGlyph: View {
    let device: UIDevice
    var size: CGFloat = 24
    var tint: Color = Color(hex: 0x437EF7)

    var body: some View {
        if let image = DeviceIcon.image(for: device.category) {
            Image(nsImage: image)
                .renderingMode(.template)
                .resizable()
                .interpolation(.high)
                .scaledToFit()
                .foregroundStyle(tint)
                .frame(width: size, height: size)
                .opacity(device.connected ? 1 : 0.45)
                .accessibilityHidden(true)
        } else {
            Image(systemName: device.symbol)
                .font(.system(size: size * 0.82))
                .foregroundStyle(tint)
                .opacity(device.connected ? 1 : 0.5)
                .accessibilityHidden(true)
        }
    }
}
/// The Bluetooth bind rune, used where SF Symbols has no official Bluetooth glyph.
struct BluetoothRune: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        let w = rect.width, h = rect.height
        // The classic bind rune: a vertical spine crossed by two diagonals.
        // The diagonals span nearly the full box so the glyph reads at the same
        // optical width as the neighbouring SF Symbols.
        let upperLeft = CGPoint(x: 0.02 * w, y: 0.26 * h)
        let lowerRight = CGPoint(x: 0.98 * w, y: 0.74 * h)
        let bottom = CGPoint(x: 0.50 * w, y: 0.97 * h)
        let top = CGPoint(x: 0.50 * w, y: 0.03 * h)
        let upperRight = CGPoint(x: 0.98 * w, y: 0.26 * h)
        let lowerLeft = CGPoint(x: 0.02 * w, y: 0.74 * h)
        path.move(to: upperLeft)
        path.addLine(to: lowerRight)
        path.addLine(to: bottom)
        path.addLine(to: top)
        path.addLine(to: upperRight)
        path.addLine(to: lowerLeft)
        return path
    }
}
