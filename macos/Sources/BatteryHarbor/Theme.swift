import AppKit
import SwiftUI
import BatteryHarborCore

// MARK: - Color helpers

extension Color {
    init(hex: UInt32, opacity: Double = 1) {
        self.init(.sRGB,
                  red: Double((hex >> 16) & 0xFF) / 255,
                  green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255,
                  opacity: opacity)
    }

    static func adaptive(light: UInt32, dark: UInt32, opacity: Double = 1) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            return NSColor(hex: isDark ? dark : light, alpha: opacity)
        })
    }
}

extension NSColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1) {
        self.init(srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
                  green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255,
                  alpha: alpha)
    }
}

private struct HarborOnBackdropKey: EnvironmentKey {
    static let defaultValue = false
}

/// Whether ambient (repeat-forever) animations should run. False when the hosting window is
/// occluded or minimised, so a panel left open behind another app stops animating instead of
/// compositing forever. `onDisappear` cannot express this: an occluded window keeps its views.
private struct HarborAnimationsEnabledKey: EnvironmentKey {
    static let defaultValue = true
}

/// The three ink levels a surface needs, resolved once per page. Over a wallpaper the page
/// chrome sits directly on a photo, where the adaptive `HarborColor` greys lose their contrast:
/// a light photo needs near-black secondary text, a dark one needs 70 % white.
struct HarborInk {
    var primary: Color
    var secondary: Color
    var tertiary: Color
    var hairline: Color
    var shadow: Color

    /// Normal window background: everything follows the system appearance.
    static let standard = HarborInk(primary: HarborColor.ink,
                                    secondary: HarborColor.secondary,
                                    tertiary: HarborColor.tertiary,
                                    hairline: HarborColor.hairline,
                                    shadow: .clear)

    /// Bright wallpaper behind: fixed dark ink, no shadow needed.
    static let onLightBackdrop = HarborInk(primary: Color(hex: 0x121212),
                                           secondary: Color(hex: 0x3A3A3C),
                                           tertiary: Color(hex: 0x55555A),
                                           hairline: Color(hex: 0x121212).opacity(0.14),
                                           // A white halo, not a dark one: dark ink on a busy
                                           // photo needs light behind it to stay crisp.
                                           shadow: .white.opacity(0.90))

    /// Dark wallpaper behind: white ink with a soft shadow for the busiest photos.
    static let onDarkBackdrop = HarborInk(primary: .white,
                                          secondary: .white.opacity(0.86),
                                          tertiary: .white.opacity(0.70),
                                          hairline: .white.opacity(0.16),
                                          shadow: .black.opacity(0.55))
}

private struct HarborInkKey: EnvironmentKey {
    static let defaultValue = HarborInk.standard
}

extension EnvironmentValues {
    /// True while any wallpaper (photo or built-in wash) is behind the window. Cards and
    /// controls use it to raise their veil: over a bright wallpaper in dark mode a 0.56
    /// surface turns into grey soup, so the content layer has to be more opaque than usual.
    var harborOnBackdrop: Bool {
        get { self[HarborOnBackdropKey.self] }
        set { self[HarborOnBackdropKey.self] = newValue }
    }

    /// Ambient animations (breathing bolt, watch bars) run only while their window is visible.
    var harborAnimationsEnabled: Bool {
        get { self[HarborAnimationsEnabledKey.self] }
        set { self[HarborAnimationsEnabledKey.self] = newValue }
    }

    /// Ink for anything drawn directly on the page background rather than inside a card.
    var harborInk: HarborInk {
        get { self[HarborInkKey.self] }
        set { self[HarborInkKey.self] = newValue }
    }
}

// MARK: - Palette

/// One accent family. The accent itself is used for fills (bars, switches, selection);
/// `deep` / `light` are used for text so the same palette works on light and dark surfaces.
struct ThemePalette: Identifiable, Equatable {
    let id: String
    let name: String
    let caption: String
    let accent: Color
    /// Light-mode accent as raw hex. White-text fills derive their darkened selection
    /// color from it at call time, so presets and custom colors share one correction
    /// path and the accent itself keeps its identity for icons, dots and gradients.
    let lightHex: UInt32
    /// Dark-mode fill hex (also light-mode text color source); corrected the same way.
    let deepHex: UInt32
    let deep: Color
    let light: Color
    let soft: Color

    static func == (lhs: ThemePalette, rhs: ThemePalette) -> Bool { lhs.id == rhs.id }

    func textColor(for scheme: ColorScheme) -> Color {
        scheme == .dark ? light : deep
    }

    func tintedSurface(for scheme: ColorScheme) -> Color {
        scheme == .dark ? accent.opacity(0.20) : soft
    }

    /// Solid fill for controls that carry white text (sidebar selection, primary button).
    /// Both appearances darken their base hex until white text meets the contrast target
    /// even on the fill's lightest composite pixel; hue is preserved so the theme keeps
    /// its identity while the raw accent stays untouched for icons, dots and gradients.
    func selectionFill(for scheme: ColorScheme) -> Color {
        let target = Self.whiteTextTarget
        return scheme == .dark
            ? Color(hex: Self.legibleFill(deepHex, backdrop: 0x202024, target: target))
            : Color(hex: Self.legibleFill(lightHex, target: target))
    }

    /// WCAG target for white text on a fill: 7:1 while 系统设置 → 辅助功能 → 增强对比度
    /// is on, otherwise 4.5:1 with a small margin for the gradient-top composite.
    static var whiteTextTarget: Double {
        NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? 7.0 : 4.55
    }

    func gradient(for scheme: ColorScheme) -> LinearGradient {
        LinearGradient(colors: [scheme == .dark ? accent.opacity(0.85) : accent,
                                scheme == .dark ? light : deep],
                       startPoint: .topLeading, endPoint: .bottomTrailing)
    }

    static func custom(hex: UInt32) -> ThemePalette {
        ThemePalette(id: "custom",
                     name: "自定义",
                     caption: String(format: "#%06X", hex),
                     accent: Color.adaptive(light: hex,
                                           dark: mix(hex, with: 0xFFFFFF, amount: 0.36)),
                     lightHex: hex,
                     deepHex: mix(hex, with: 0x000000, amount: 0.24),
                     deep: Color(hex: legibleFill(mix(hex, with: 0x000000, amount: 0.24),
                                                  lighten: 0, target: 4.5)),
                     light: Color(hex: mix(hex, with: 0xFFFFFF, amount: 0.36)),
                     soft: Color(hex: mix(hex, with: 0xFFFFFF, amount: 0.91)))
    }

    /// Darkens `hex` toward black until white text meets `target:1` both on the flat
    /// fill and on its lightest composite pixel: a fill drawn as `color.opacity(1 -
    /// lighten)` over `backdrop` (the primary button's gradient top is 0.92 tint over
    /// the page; over a light page the composite is lighter than the fill, over a dark
    /// page the flat fill binds). Hue is preserved; only lightness drops. Binary search
    /// instead of fixed steps so the result is the minimal darkening that passes.
    static func legibleFill(_ hex: UInt32, text: UInt32 = 0xFFFFFF, backdrop: UInt32 = 0xFFFFFF,
                            lighten: Double = 0.08, target: Double = 4.55) -> UInt32 {
        func passes(_ color: UInt32) -> Bool {
            contrast(text, color) >= target
                && contrast(text, mix(color, with: backdrop, amount: lighten)) >= target
        }
        guard !passes(hex) else { return hex }
        var lo = 0.0, hi = 1.0
        for _ in 0..<24 {
            let mid = (lo + hi) / 2
            if passes(mix(hex, with: 0, amount: mid)) { hi = mid } else { lo = mid }
        }
        return mix(hex, with: 0, amount: hi)
    }

    /// WCAG contrast ratio between two sRGB colors.
    static func contrast(_ a: UInt32, _ b: UInt32) -> Double {
        let la = luminance(a), lb = luminance(b)
        let (hi, lo) = la > lb ? (la, lb) : (lb, la)
        return (hi + 0.05) / (lo + 0.05)
    }

    static func luminance(_ color: UInt32) -> Double {
        func channel(_ shift: UInt32) -> Double {
            let c = Double((color >> shift) & 0xFF) / 255
            return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    static func mix(_ a: UInt32, with b: UInt32, amount: Double) -> UInt32 {
        func channel(_ shift: UInt32) -> UInt32 {
            let av = Double((a >> shift) & 0xFF)
            let bv = Double((b >> shift) & 0xFF)
            return UInt32((av + (bv - av) * amount).rounded())
        }
        return (channel(16) << 16) | (channel(8) << 8) | channel(0)
    }
}

/// Four BoardUI accents, defaulting to Harbor Blue. Low battery keeps amber, critical
/// keeps red, so the theme never hides a warning.
enum ThemePreset: String, CaseIterable, Identifiable {
    case harbor
    case lagoon
    case coral
    case iris

    var id: String { rawValue }

    var name: String {
        switch self {
        case .harbor: return "港湾蓝"
        case .lagoon: return "潟湖青"
        case .coral: return "珊瑚粉"
        case .iris: return "暮光紫"
        }
    }

    var caption: String {
        switch self {
        case .harbor: return "Harbor Blue"
        case .lagoon: return "Lagoon Cyan"
        case .coral: return "Coral Pink"
        case .iris: return "Iris"
        }
    }

    /// Light-mode accent hex; the palette derives its white-text selection fill from it.
    var lightHex: UInt32 {
        switch self {
        case .harbor: return 0x437EF7
        case .lagoon: return 0x1BB4CE
        case .coral: return 0xE34798
        case .iris: return 0x8554F6
        }
    }

    /// Dark-mode selection fill (also light-mode text), already legible on white.
    var deepHex: UInt32 {
        switch self {
        case .harbor: return 0x004DE9
        case .lagoon: return 0x007E95
        case .coral: return 0xC20064
        case .iris: return 0x3E00CD
        }
    }

    /// Dark-mode accent hex.
    var darkAccentHex: UInt32 {
        switch self {
        case .harbor: return 0x8DB2FF
        case .lagoon: return 0x72D9E7
        case .coral: return 0xF59CC5
        case .iris: return 0xB7A5FF
        }
    }

    var palette: ThemePalette {
        switch self {
        case .harbor:
            return ThemePalette(id: rawValue, name: name, caption: caption,
                                accent: Color.adaptive(light: lightHex, dark: darkAccentHex),
                                lightHex: lightHex,
                                deepHex: deepHex,
                                deep: Color(hex: deepHex),
                                light: Color(hex: darkAccentHex), soft: Color(hex: 0xE9F0FF))
        case .lagoon:
            return ThemePalette(id: rawValue, name: name, caption: caption,
                                accent: Color.adaptive(light: lightHex, dark: darkAccentHex),
                                lightHex: lightHex,
                                deepHex: deepHex,
                                deep: Color(hex: deepHex),
                                light: Color(hex: darkAccentHex), soft: Color(hex: 0xE4F8FB))
        case .coral:
            return ThemePalette(id: rawValue, name: name, caption: caption,
                                accent: Color.adaptive(light: lightHex, dark: darkAccentHex),
                                lightHex: lightHex,
                                deepHex: deepHex,
                                deep: Color(hex: deepHex),
                                light: Color(hex: darkAccentHex), soft: Color(hex: 0xFCE9F3))
        case .iris:
            return ThemePalette(id: rawValue, name: name, caption: caption,
                                accent: Color.adaptive(light: lightHex, dark: darkAccentHex),
                                lightHex: lightHex,
                                deepHex: deepHex,
                                deep: Color(hex: deepHex),
                                light: Color(hex: darkAccentHex), soft: Color(hex: 0xF0EBFF))
        }
    }
}

extension Color {
    /// The accent is a moving target; these are semantic and never themed.
    static let harborGreen = Color.adaptive(light: 0x009040, dark: 0x55BA82)
    static let harborAmber = Color.adaptive(light: 0xFF9801, dark: 0xFFB340)
    /// A deeper amber for small warning text on light surfaces; the bright tier colour
    /// stays for numbers, rings and bars.
    static let harborAmberText = Color.adaptive(light: 0xC46A00, dark: 0xFFB340)
    static let harborRed = Color.adaptive(light: 0xCF0100, dark: 0xFF6B6B)
}

// MARK: - Layout / navigation

enum DeviceLayout: String, CaseIterable, Identifiable {
    case list
    case cards

    var id: String { rawValue }

    var title: String { self == .list ? "列表" : "卡片" }
    var detail: String { self == .list ? "每台设备一行" : "每台设备一张卡片" }
    var symbol: String { self == .list ? "list.bullet" : "square.grid.2x2" }
}

enum PanelDeviceScope: String, CaseIterable, Identifiable {
    case all
    case online

    var id: String { rawValue }

    var title: String {
        self == .all ? "全部设备" : "仅在线"
    }

    var detail: String {
        self == .all ? "离线设备也保留在列表里" : "列表只显示正在上报的设备"
    }
}

enum DeviceGrouping: String, CaseIterable, Identifiable {
    case connection
    case category

    var id: String { rawValue }

    var title: String {
        self == .connection ? "按连接方式" : "按设备类型"
    }

    var detail: String {
        self == .connection ? "2.4G、蓝牙、显示器" : "鼠标、键盘、耳机、手柄…"
    }

    var symbol: String {
        self == .connection ? "cable.connector" : "square.grid.2x2"
    }
}

/// Follow the system, or pin the whole app to one appearance.
enum AppearanceMode: String, CaseIterable, Identifiable {
    case system
    case light
    case dark

    var id: String { rawValue }

    var title: String {
        switch self {
        case .system: return "跟随系统"
        case .light: return "浅色"
        case .dark: return "深色"
        }
    }

    var symbol: String {
        switch self {
        case .system: return "circle.lefthalf.filled"
        case .light: return "sun.max"
        case .dark: return "moon"
        }
    }

    /// `nil` hands the decision back to macOS.
    var nsAppearance: NSAppearance? {
        switch self {
        case .system: return nil
        case .light: return NSAppearance(named: .aqua)
        case .dark: return NSAppearance(named: .darkAqua)
        }
    }
}

/// One soft light source inside a wash. `radius` is a fraction of the window's short side,
/// so the composition holds at every size.
struct WashBloom {
    let color: Color
    let center: UnitPoint
    let radius: Double
    let opacity: Double
}

/// Built-in backgrounds for the main window. Four washes that sit behind the paper cards and
/// cost nothing to ship: no image assets, no disk copy.
enum BackgroundWash: String, CaseIterable, Identifiable {
    case dawn
    case deepSea
    case dune
    case polar

    var id: String { rawValue }

    var title: String {
        switch self {
        case .dawn: return "晨雾"
        case .deepSea: return "深海"
        case .dune: return "沙丘"
        case .polar: return "极夜"
        }
    }

    var caption: String {
        switch self {
        case .dawn: return "冷雾里的一线晨光"
        case .deepSea: return "光落进很深的水"
        case .dune: return "被晒暖的沙脊"
        case .polar: return "极光下的雪原"
        }
    }

    /// Dark washes need white page ink; light ones keep the normal ink.
    var isDark: Bool { nominalLuminance < 0.40 }

    /// Measured mean luminance of the shipped artwork. Used to pick the ink when the user
    /// dims a light wallpaper far enough that it starts behaving like a dark one.
    var nominalLuminance: Double {
        switch self {
        case .dawn: return 0.73
        case .deepSea: return 0.12
        case .dune: return 0.78
        case .polar: return 0.31
        }
    }

    /// Bundled 2560×1707 artwork and its 640×400 gallery crop.
    var artworkName: String { "wallpaper-\(rawValue)" }
    var thumbnailName: String { "wallpaper-\(rawValue)-thumb" }

    /// A representative mid-tone, used behind the artwork so a rebuilt backdrop never
    /// flashes the near-white canvas.
    var fallbackColor: Color {
        switch self {
        case .dawn: return Color(hex: 0xBFD3E8)
        case .deepSea: return Color(hex: 0x072437)
        case .dune: return Color(hex: 0xDCB185)
        case .polar: return Color(hex: 0x0B1230)
        }
    }

    /// The base field: four stops along one axis. Everything else is light on top of it.
    var baseGradient: LinearGradient {
        switch self {
        case .dawn:
            return LinearGradient(colors: [Color(hex: 0xD7E5F4), Color(hex: 0xF2E3D6),
                                           Color(hex: 0xBFD3E8), Color(hex: 0x9DB6CE)],
                                  startPoint: .topLeading, endPoint: .bottomTrailing)
        case .deepSea:
            return LinearGradient(colors: [Color(hex: 0x04121C), Color(hex: 0x072437),
                                           Color(hex: 0x0A3A4E), Color(hex: 0x03101A)],
                                  startPoint: .top, endPoint: .bottomTrailing)
        case .dune:
            return LinearGradient(colors: [Color(hex: 0xFDF3E3), Color(hex: 0xF1DBB9),
                                           Color(hex: 0xDCB185), Color(hex: 0xA87B52)],
                                  startPoint: .topLeading, endPoint: .bottomTrailing)
        case .polar:
            return LinearGradient(colors: [Color(hex: 0x05070F), Color(hex: 0x0B1230),
                                           Color(hex: 0x17224A), Color(hex: 0x070B18)],
                                  startPoint: .top, endPoint: .bottom)
        }
    }

    var blooms: [WashBloom] {
        switch self {
        case .dawn:
            return [WashBloom(color: Color(hex: 0xFFCE9E), center: .init(x: 0.28, y: 0.34),
                              radius: 0.70, opacity: 0.60),
                    WashBloom(color: Color(hex: 0x7E9CB8), center: .init(x: 0.92, y: 0.88),
                              radius: 0.80, opacity: 0.38),
                    WashBloom(color: .white, center: .init(x: 0.52, y: 0.44),
                              radius: 0.45, opacity: 0.22)]
        case .deepSea:
            return [WashBloom(color: Color(hex: 0x37E0CE), center: .init(x: 0.40, y: 0.00),
                              radius: 0.55, opacity: 0.26),
                    WashBloom(color: Color(hex: 0x0B4C6B), center: .init(x: 0.86, y: 0.34),
                              radius: 0.75, opacity: 0.55),
                    WashBloom(color: Color(hex: 0x02080D), center: .init(x: 0.08, y: 0.94),
                              radius: 0.65, opacity: 0.55)]
        case .dune:
            return [WashBloom(color: Color(hex: 0xFFF3DC), center: .init(x: 0.10, y: 0.05),
                              radius: 0.75, opacity: 0.65),
                    WashBloom(color: Color(hex: 0xB07C4E), center: .init(x: 0.96, y: 0.96),
                              radius: 0.70, opacity: 0.45)]
        case .polar:
            return [WashBloom(color: Color(hex: 0x2E6E7E), center: .init(x: 0.28, y: 0.12),
                              radius: 0.85, opacity: 0.38),
                    WashBloom(color: Color(hex: 0x4B3F72), center: .init(x: 0.82, y: 0.30),
                              radius: 0.70, opacity: 0.38)]
        }
    }

    /// A representative colour for chips, check marks and the "no wallpaper" comparison.
    var accent: Color {
        switch self {
        case .dawn: return Color(hex: 0xE9B486)
        case .deepSea: return Color(hex: 0x1C7C8C)
        case .dune: return Color(hex: 0xC08B5C)
        case .polar: return Color(hex: 0x3D6E86)
        }
    }
}

/// How the appearance page is laid out. `preview` puts a live window at the top,
/// `compact` is the System Settings-style row card for people who want less chrome.
enum AppearancePageStyle: String, CaseIterable, Identifiable {
    case preview
    case compact

    var id: String { rawValue }

    var title: String { self == .preview ? "预览优先" : "精简" }

    var detail: String {
        self == .preview ? "顶部一扇实时预览窗，下面分组设置" : "一行一项，密度更高"
    }

    var symbol: String { self == .preview ? "rectangle.inset.filled" : "list.bullet" }
}

enum MainSection: String, CaseIterable, Identifiable {
    case overview
    case devices
    case displays
    case appearance
    case general

    var id: String { rawValue }

    var title: String {
        switch self {
        case .overview: return "概览"
        case .devices: return "全部设备"
        case .displays: return "显示器"
        case .appearance: return "外观与主题"
        case .general: return "通用设置"
        }
    }

    var symbol: String {
        switch self {
        case .overview: return "square.grid.2x2"
        case .devices: return "battery.75percent"
        case .displays: return "display"
        case .appearance: return "paintpalette"
        case .general: return "gearshape"
        }
    }

    var isPreference: Bool { self == .appearance || self == .general }
}

@MainActor
final class AppRouter: ObservableObject {
    @Published var section: MainSection
    /// Only meaningful while `section == .devices`; display groups use `.displays`.
    @Published var group: DeviceGroupKey?

    init(section: MainSection = .overview, group: DeviceGroupKey? = nil) {
        self.section = section
        self.group = group
    }
}

// MARK: - Appearance store

/// Which ink a backdrop needs. A photo is not automatically dark: a bright sky needs dark
/// text, and the old "any image ⇒ white ink" rule is what made the appearance page unreadable
/// over a light wallpaper.
enum BackdropTone {
    case light
    case dark

    var needsLightInk: Bool { self == .dark }
}

extension NSImage {
    /// Relative luminance (0…1) of the image, sampled on a 12×12 grid. Cheap enough to run
    /// once when a wallpaper is chosen, accurate enough to pick an ink colour.
    func harborLuminance() -> Double {
        guard let cgImage = cgImage(forProposedRect: nil, context: nil, hints: nil) else { return 0.5 }
        let side = 12
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        let space = CGColorSpaceCreateDeviceRGB()
        let info = CGImageAlphaInfo.premultipliedLast.rawValue
        let luminance: Double? = pixels.withUnsafeMutableBytes { buffer -> Double? in
            guard let base = buffer.baseAddress,
                  let context = CGContext(data: base, width: side, height: side,
                                          bitsPerComponent: 8, bytesPerRow: side * 4,
                                          space: space, bitmapInfo: info) else { return nil }
            context.interpolationQuality = .medium
            context.draw(cgImage, in: CGRect(x: 0, y: 0, width: side, height: side))
            let bytes = buffer.bindMemory(to: UInt8.self)
            var total = 0.0
            for index in 0..<(side * side) {
                let offset = index * 4
                let r = Double(bytes[offset]) / 255
                let g = Double(bytes[offset + 1]) / 255
                let b = Double(bytes[offset + 2]) / 255
                total += 0.2126 * r + 0.7152 * g + 0.0722 * b
            }
            return total / Double(side * side)
        }
        return luminance ?? 0.5
    }
}

/// Theme + device layout, persisted independently from the battery engine.
@MainActor
final class AppearanceStore: ObservableObject {
    @Published private(set) var preset: ThemePreset
    @Published private(set) var customHex: UInt32?
    @Published var layout: DeviceLayout {
        didSet { persistLayout() }
    }
    @Published var grouping: DeviceGrouping {
        didSet { persistGrouping() }
    }
    @Published private(set) var revision = 0
    /// The chosen photo, stored as two downsampled bitmaps. A full-resolution `NSImage` here
    /// meant a 24 MP photo stayed decoded (~96 MB) for the whole session; the proxy is capped
    /// at 2560 px and the thumbnail at 800 px.
    @Published private(set) var background: WallpaperImage?
    @Published private(set) var backgroundPath: String?

    /// The image behind the window. A view of `background.proxy`, so a cheap accessor rather
    /// than a stored full-size image.
    var backgroundImage: NSImage? { background?.proxyImage }
    /// Small copy for gallery tiles and the mini-window preview; `backgroundImage` there
    /// decoded a 2560 px bitmap to fill a 392 pt box.
    var backgroundThumbImage: NSImage? { background?.thumbImage }
    /// Average luminance of the chosen photo; decides which ink the window uses.
    var backgroundLuminance: Double { background?.luminance ?? 0.5 }
    @Published private(set) var wash: BackgroundWash?
    @Published private(set) var mode: AppearanceMode
    @Published var pageStyle: AppearancePageStyle {
        didSet { persistPageStyle() }
    }
    @Published var backgroundBlur: Double {
        didSet { persistBackground() }
    }
    @Published var backgroundDim: Double {
        didSet { persistBackground() }
    }

    private let persists: Bool

    var isCustom: Bool { customHex != nil }

    var palette: ThemePalette {
        if let customHex { return .custom(hex: customHex) }
        return preset.palette
    }

    var customColor: Color { palette.accent }

    init(preset: ThemePreset = .harbor, layout: DeviceLayout = .list,
         grouping: DeviceGrouping = .connection, customHex: UInt32? = nil,
         persist: Bool = true, previewBackground: WallpaperImage? = nil,
         mode: AppearanceMode = .system, wash: BackgroundWash? = nil,
         pageStyle: AppearancePageStyle = .preview) {
        self.persists = persist
        self.preset = preset
        self.layout = layout
        self.grouping = grouping
        self.customHex = customHex
        self.mode = mode
        self.wash = wash
        HarborWashAssets.select(wash)
        self.pageStyle = pageStyle
        self.background = nil
        self.backgroundPath = nil
        self.backgroundBlur = persist ? Preferences.backgroundBlur : 0
        self.backgroundDim = persist ? Preferences.backgroundDim : Preferences.backgroundDimDefault
        if let previewBackground {
            self.background = previewBackground
        } else if persist, let path = Preferences.backgroundImagePath,
                  let prepared = WallpaperPipeline.prepareImmediately(url: URL(fileURLWithPath: path)) {
            // Launched with a wallpaper: downsample synchronously once so the first frame has
            // its backdrop, but never decode the original.
            self.background = prepared
            self.backgroundPath = path
        }
    }

    convenience init(readingDefaults: Bool) {
        self.init(preset: ThemePreset(rawValue: Preferences.themePreset) ?? .harbor,
                  layout: DeviceLayout(rawValue: Preferences.deviceLayout) ?? .list,
                  grouping: DeviceGrouping(rawValue: Preferences.deviceGrouping) ?? .connection,
                  customHex: Preferences.themeCustomHex,
                  mode: AppearanceMode(rawValue: Preferences.appearanceMode) ?? .system,
                  wash: Preferences.backgroundWash.flatMap(BackgroundWash.init(rawValue:)),
                  pageStyle: AppearancePageStyle(rawValue: Preferences.appearancePageStyle) ?? .preview)
    }

    /// A photo wins over a built-in wash; the wash is the fallback that ships with the app.
    var hasBackground: Bool { background != nil || wash != nil }

    /// The tone of whatever is behind the window. For a photo it comes from the measured
    /// luminance; for a built-in wash from the artwork's known luminance. Both are dimmed by
    /// the same amount the view applies, so the ink follows the actual backdrop instead of
    /// assuming every image is dark.
    /// Above this effective luminance the window uses dark ink. 0.40, not 0.50: with the
    /// header scrim in place the dark-ink path is safe from here up, while white ink on a
    /// mid-grey backdrop is the case that actually fails. Shared with `--image-tone` so the
    /// diagnostic cannot drift from the runtime decision again.
    static let darkInkThreshold: Double = 0.40

    var backdropTone: BackdropTone {
        let luminance: Double
        if background != nil {
            luminance = backgroundLuminance
        } else if let wash {
            luminance = wash.nominalLuminance
        } else {
            return .light
        }
        let effective = luminance * (1 - backgroundDim)
        return effective > Self.darkInkThreshold ? .light : .dark
    }

    /// True when the background is dark enough that page chrome has to switch to white ink.
    var needsLightInk: Bool { backdropTone.needsLightInk }

    /// The window's base color. With a wallpaper this is the photo's average tone, so a
    /// rebuilt backdrop never flashes the near-white `canvas` between frames; without one
    /// it stays the normal canvas.
    var backdropFallbackColor: Color {
        guard hasBackground else { return HarborColor.canvas }
        if let background {
            return Color(nsColor: background.averageColor.harborDimmed(by: backgroundDim))
        }
        if let wash {
            return wash.fallbackColor
        }
        return HarborColor.canvas
    }

    func setMode(_ mode: AppearanceMode) {
        guard self.mode != mode else { return }
        self.mode = mode
        persistMode()
        AppearanceModeApplier.apply(mode)
    }

    func setWash(_ wash: BackgroundWash?) {
        guard self.wash != wash else { return }
        if wash != nil {
            // A wash and a photo are mutually exclusive: only one can be behind the window.
            clearBackground(animated: false)
        }
        // Only the selected wash keeps its full-size bitmap; the gallery only needs thumbs.
        HarborWashAssets.select(wash)
        withAnimation(HarborMotion.value) {
            self.wash = wash
        }
        persistWash()
    }

    func setPageStyle(_ style: AppearancePageStyle) {
        guard pageStyle != style else { return }
        withAnimation(HarborMotion.value) {
            pageStyle = style
        }
    }

    /// Switching to a photo drops the wash, so the window never shows both.
    private func clearWash() {
        guard wash != nil else { return }
        wash = nil
        HarborWashAssets.select(nil)
        persistWash()
    }

    func select(_ preset: ThemePreset) {
        guard self.preset != preset || customHex != nil else { return }
        withAnimation(HarborMotion.value) {
            self.preset = preset
            customHex = nil
            revision &+= 1
        }
        persistTheme()
    }

    func selectCustom(_ color: Color) {
        guard let hex = Self.hexValue(color) else { return }
        withAnimation(HarborMotion.value) {
            customHex = hex
            revision &+= 1
        }
        persistTheme()
    }

    func setLayout(_ layout: DeviceLayout) {
        guard self.layout != layout else { return }
        withAnimation(HarborMotion.selection) {
            self.layout = layout
        }
    }

    func setBackgroundImage(_ url: URL) {
        guard persists else { return }
        let manager = FileManager.default
        guard let support = manager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return }
        let folder = support.appendingPathComponent("BatteryHarbor", isDirectory: true)
        try? manager.createDirectory(at: folder, withIntermediateDirectories: true)
        let ext = url.pathExtension.isEmpty ? "img" : url.pathExtension.lowercased()
        let destination = folder.appendingPathComponent("Background.\(ext)")
        if let existing = backgroundPath, isManagedBackground(existing) {
            try? manager.removeItem(atPath: existing)
        }
        do {
            try manager.copyItem(at: url, to: destination)
        } catch {
            return
        }
        // Decode off the main thread: a 24 MP photo took long enough to hitch the gallery,
        // and the synchronous path also kept the full-resolution bitmap alive.
        let path = destination.path
        clearWash()
        Task { [weak self] in
            guard let prepared = await WallpaperPipeline.prepare(url: destination) else {
                try? FileManager.default.removeItem(at: destination)
                return
            }
            guard let self else { return }
            withAnimation(HarborMotion.value) {
                self.backgroundPath = path
                self.background = prepared
            }
            Preferences.backgroundImagePath = path
        }
    }

    func clearBackground(animated: Bool = true) {
        if persists, let backgroundPath, isManagedBackground(backgroundPath) {
            try? FileManager.default.removeItem(atPath: backgroundPath)
        }
        if animated {
            withAnimation(HarborMotion.value) {
                backgroundPath = nil
                background = nil
            }
        } else {
            backgroundPath = nil
            background = nil
        }
        if persists { Preferences.backgroundImagePath = nil }
    }

    /// One entry point for the "no background" tile in the gallery.
    func clearAnyBackground() {
        clearBackground()
        setWash(nil)
    }

    /// Only delete files this app copied into its own Application Support folder. A
    /// persisted path could otherwise point at a user document from an older version.
    private func isManagedBackground(_ path: String) -> Bool {
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory,
                                                     in: .userDomainMask).first else { return false }
        return path.hasPrefix(support.appendingPathComponent("BatteryHarbor").path + "/")
    }

    func setBackgroundBlur(_ value: Double) {
        backgroundBlur = min(max(value, 0), 30)
    }

    func setBackgroundDim(_ value: Double) {
        backgroundDim = min(max(value, 0), 0.7)
    }

    func setGrouping(_ grouping: DeviceGrouping) {
        guard self.grouping != grouping else { return }
        withAnimation(HarborMotion.value) {
            self.grouping = grouping
        }
    }

    private func persistTheme() {
        guard persists else { return }
        Preferences.themePreset = preset.rawValue
        Preferences.themeCustomHex = customHex
    }

    private func persistLayout() {
        guard persists else { return }
        Preferences.deviceLayout = layout.rawValue
    }

    private func persistGrouping() {
        guard persists else { return }
        Preferences.deviceGrouping = grouping.rawValue
    }

    private func persistBackground() {
        guard persists else { return }
        Preferences.backgroundBlur = backgroundBlur
        Preferences.backgroundDim = backgroundDim
    }

    private func persistWash() {
        guard persists else { return }
        Preferences.backgroundWash = wash?.rawValue
    }

    private func persistMode() {
        guard persists else { return }
        Preferences.appearanceMode = mode.rawValue
    }

    private func persistPageStyle() {
        guard persists else { return }
        Preferences.appearancePageStyle = pageStyle.rawValue
    }

    private static func hexValue(_ color: Color) -> UInt32? {
        guard let srgb = NSColor(color).usingColorSpace(.sRGB) else { return nil }
        let r = UInt32((srgb.redComponent * 255).rounded())
        let g = UInt32((srgb.greenComponent * 255).rounded())
        let b = UInt32((srgb.blueComponent * 255).rounded())
        return (r << 16) | (g << 8) | b
    }
}