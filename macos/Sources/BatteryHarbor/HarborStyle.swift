import AppKit
import SwiftUI
import BatteryHarborCore

// MARK: - Tokens (BoardUI neutral scale + semantic feedback colors)

enum HarborColor {
    static let canvas = Color.adaptive(light: 0xF4F5F7, dark: 0x121214)
    static let surface = Color.adaptive(light: 0xFFFFFF, dark: 0x202024)
    static let surfaceSubtle = Color.adaptive(light: 0xF7F8FA, dark: 0x26262B)
    static let surfaceRaised = Color.adaptive(light: 0xFFFFFF, dark: 0x2B2B31)
    static let ink = Color.adaptive(light: 0x121212, dark: 0xF5F5F5)
    static let secondary = Color.adaptive(light: 0x5C5C5C, dark: 0xA8A8A8)
    static let tertiary = Color.adaptive(light: 0x8A8A8E, dark: 0x8A8A8E)
    static let hairline = Color.dynamic(light: NSColor(hex: 0x121212, alpha: 0.08),
                                       dark: NSColor(hex: 0xFFFFFF, alpha: 0.14))
    static let hairlineStrong = Color.dynamic(light: NSColor(hex: 0x121212, alpha: 0.14),
                                              dark: NSColor(hex: 0xFFFFFF, alpha: 0.22))
    static let sidebar = Color.dynamic(light: NSColor(hex: 0xFFFFFF, alpha: 0.58),
                                       dark: NSColor(hex: 0x1A1A1D, alpha: 0.62))
    static let innerGlass = Color.dynamic(light: NSColor(hex: 0xFFFFFF, alpha: 0.30),
                                          dark: NSColor(hex: 0xFFFFFF, alpha: 0.08))
    static let shadow = Color.black.opacity(0.08)

    /// Battery tiers shared by rows, cards and the menu bar panel:
    /// below 20 % red, 20…60 % orange, above 60 % green.
    static func battery(percent: Int?) -> Color {
        guard let percent else { return tertiary }
        if percent < 20 { return .harborRed }
        if percent <= 60 { return .harborAmber }
        return .harborGreen
    }

    static func level(_ device: UIDevice) -> Color {
        battery(percent: device.percent)
    }
}

extension Color {
    static func dynamic(light: NSColor, dark: NSColor) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
        })
    }
}

// MARK: - Environment

private struct HarborMaterialOnlyKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Offscreen `cacheDisplay` cannot composite native Liquid Glass; snapshots use material.
    var harborMaterialOnly: Bool {
        get { self[HarborMaterialOnlyKey.self] }
        set { self[HarborMaterialOnlyKey.self] = newValue }
    }
}

private struct HarborOffscreenKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var harborOffscreen: Bool {
        get { self[HarborOffscreenKey.self] }
        set { self[HarborOffscreenKey.self] = newValue }
    }
}

/// ImageRenderer cannot capture the platform scroll host. Reuse the same content, laid
/// out and clipped at the top of the viewport, for static offscreen snapshots only.
struct HarborScrollSurface<Content: View>: View {
    @Environment(\.harborOffscreen) private var offscreen
    @ViewBuilder var content: () -> Content

    var body: some View {
        if offscreen {
            GeometryReader { viewport in
                content().frame(width: viewport.size.width, alignment: .topLeading)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(width: viewport.size.width, height: viewport.size.height, alignment: .topLeading)
                    .clipped()
            }
        } else {
            ScrollView {
                content()
                    .background(HarborScrollViewConfigurator())
            }
        }
    }
}

/// SwiftUI's macOS `ScrollView` is an `NSScrollView`, and an `NSScrollView` draws its opaque
/// `controlBackgroundColor` until SwiftUI clears it. During a page swap that first frame can
/// surface as a white band over the wallpaper; clear the flag as soon as the host joins the
/// hierarchy. Zero-sized and invisible: it exists only to reach the ancestor scroll view.
private struct HarborScrollViewConfigurator: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        DispatchQueue.main.async { [weak view] in
            guard let view else { return }
            var ancestor = view.superview
            while let current = ancestor {
                if let scroll = current as? NSScrollView {
                    scroll.drawsBackground = false
                    scroll.backgroundColor = .clear
                    break
                }
                ancestor = current.superview
            }
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}

/// Holds the value a DDC slider is showing while the hardware is still catching up.
///
/// DDC writes are serial and verified with a read-back, so the measured value can be a
/// second behind the mouse. Binding a slider directly to the measured value makes the
/// thumb jump back to that stale number every time the store publishes. This state keeps
/// the requested value on screen immediately, follows any measured confirmation, and
/// clears itself after a short grace period if the display never confirms.
@MainActor
final class DDCSliderState: ObservableObject {
    @Published private(set) var requestedValue: Double?
    private(set) var isEditing = false
    private var settleTask: Task<Void, Never>?
    private let settleDelay: Duration

    init(settleDelay: Duration = .seconds(2)) {
        self.settleDelay = settleDelay
    }

    var isPending: Bool { requestedValue != nil }

    func displayed(measured: Double?) -> Double? {
        requestedValue ?? measured
    }

    func userChanged(to value: Double) {
        requestedValue = value
        if !isEditing { scheduleSettle() }
    }

    func beginEditing() {
        isEditing = true
        settleTask?.cancel()
        settleTask = nil
    }

    func endEditing() {
        guard isEditing else { return }
        isEditing = false
        scheduleSettle()
    }

    /// A measured value wins only when it confirms the request or the control goes away.
    /// Stale readings that arrive while the user is still dragging must not move the thumb.
    func synchronize(with measured: Double?) {
        guard let requestedValue else { return }
        guard let measured else { clear(); return }
        // A matching reading is a real confirmation even while the drag is still active;
        // clearing to the same value cannot move the thumb. A different reading is stale
        // until the user lets go, so it must not pull the thumb backwards.
        if abs(measured - requestedValue) <= 0.75 {
            clear()
        }
    }

    private func scheduleSettle() {
        settleTask?.cancel()
        let delay = settleDelay
        settleTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled, let self, !self.isEditing else { return }
            self.requestedValue = nil
            self.settleTask = nil
        }
    }

    private func clear() {
        settleTask?.cancel()
        settleTask = nil
        requestedValue = nil
    }
}

/// Interactive on macOS; a read-only drawing of the confirmed value in demo PNGs.
struct HarborDDCSlider: View {
    @Environment(\.harborOffscreen) private var offscreen
    @Binding var value: Double
    let label: String
    let tint: Color
    var mini = false
    var onEditingChanged: (Bool) -> Void = { _ in }

    var body: some View {
        if offscreen {
            let thumb: CGFloat = mini ? 5 : 10
            GeometryReader { proxy in
                let range = max(0, proxy.size.width - thumb)
                let fraction = min(1, max(0, value / 100))
                let progress = range * fraction
                ZStack(alignment: .leading) {
                    Capsule().fill(HarborColor.hairlineStrong).frame(height: 4)
                    Capsule().fill(tint).frame(width: progress + thumb / 2, height: 4)
                    Circle().fill(HarborColor.surface).frame(width: thumb, height: thumb)
                        .shadow(color: .black.opacity(0.16), radius: 1).offset(x: progress)
                }
                .frame(maxHeight: .infinity)
            }
            .frame(height: mini ? 14 : 18)
        } else {
            Slider(value: $value, in: 0...100, onEditingChanged: onEditingChanged) { Text(label) }
                .labelsHidden()
                .controlSize(mini ? .mini : .small)
                .tint(tint)
        }
    }
}

/// A small, shared motion vocabulary. macOS animates its own chrome at 0.25s, so the
/// value changes land there; hover has to be quicker than the rest, and selection moves
/// keep a short spring so they still feel physical.
///
/// There is deliberately no "page transition" token. Switching sections is navigation:
/// the sidebar pill carries the movement, the page itself arrives at once. Anything
/// applied to the whole page — a fade, a rise, a lens blur — has to composite two
/// material-heavy pages at the same time, which is what made the old swap flicker.
enum HarborMotion {
    static let hover = Animation.easeOut(duration: 0.16)
    static let value = Animation.easeInOut(duration: 0.25)
    static let selection = Animation.spring(response: 0.26, dampingFraction: 0.90)
    static let list = Animation.spring(response: 0.26, dampingFraction: 0.90)
}

// MARK: - Aurora

struct HarborAurora: View {
    let palette: ThemePalette
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            HarborColor.canvas
            RadialGradient(colors: [palette.accent.opacity(scheme == .dark ? 0.18 : 0.14), .clear],
                           center: .topLeading, startRadius: 20, endRadius: 620)
            RadialGradient(colors: [Color(hex: 0x1BB4CE).opacity(scheme == .dark ? 0.10 : 0.10), .clear],
                           center: .topTrailing, startRadius: 10, endRadius: 600)
            RadialGradient(colors: [Color(hex: 0xF09E38).opacity(scheme == .dark ? 0.05 : 0.07), .clear],
                           center: .bottomTrailing, startRadius: 10, endRadius: 540)
            LinearGradient(colors: [.white.opacity(scheme == .dark ? 0.02 : 0.24), .clear],
                           startPoint: .top, endPoint: .center)
        }
        .ignoresSafeArea()
    }
}

/// A user-selected photo behind the whole window. A scrim and a palette wash keep the
/// glass cards and sidebar readable over busy photographs.
struct HarborCustomBackground: View {
    let image: NSImage
    let blur: Double
    let dim: Double
    let palette: ThemePalette

    var body: some View {
        GeometryReader { geo in
            Image(nsImage: image)
                .resizable()
                .scaledToFill()
                .frame(width: geo.size.width, height: geo.size.height)
                .clipped()
                .blur(radius: blur)
                .overlay(Color.black.opacity(dim))
                .overlay {
                    LinearGradient(colors: [palette.accent.opacity(0.10), .clear,
                                            Color.black.opacity(0.12)],
                                   startPoint: .topLeading, endPoint: .bottomTrailing)
                }
        }
        .clipped()
        .ignoresSafeArea()
    }
}

/// A built-in wallpaper behind the whole window. The artwork carries its own contrast budget
/// (graded black point, vignette, grain), so no extra scrim is layered on; the blur and dim
/// the user set in the gallery apply here exactly as they do to a custom photo.
struct HarborWashBackground: View {
    let wash: BackgroundWash
    var blur: Double = 0
    var dim: Double = 0

    var body: some View {
        GeometryReader { geo in
            HarborWashArtwork(wash: wash)
                // Overscan so a heavy blur never fades the window edges.
                .frame(width: geo.size.width + blur * 2, height: geo.size.height + blur * 2)
                .offset(x: -blur, y: -blur)
                .blur(radius: blur)
                .overlay(Color.black.opacity(dim))
        }
        .clipped()
        .ignoresSafeArea()
    }
}

// MARK: - Glass

struct HarborGlass: ViewModifier {
    var radius: CGFloat = 20
    var tint: Color = .white
    var tintOpacity: Double = 0.34
    var shadow: Double = 0.10
    var borderOpacity: Double = 1
    var interactive = false

    @Environment(\.colorScheme) private var scheme
    @Environment(\.harborMaterialOnly) private var materialOnly
    @Environment(\.harborOnBackdrop) private var onBackdrop
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content
            .background {
                if #available(macOS 26.0, *), !materialOnly, !reduceTransparency {
                    shape
                        .fill(.clear)
                        .glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
                        .overlay {
                            // Over a wallpaper the veil has to be heavier than usual: a bright
                            // photo behind 0.18 of surface turns white ink into grey soup.
                            shape.fill(HarborColor.surface.opacity(onBackdrop
                                                                   ? (scheme == .dark ? 0.34 : 0.40)
                                                                   : (scheme == .dark ? 0.24 : 0.32)))
                        }
                        .overlay {
                            shape.fill(tint.opacity(scheme == .dark ? tintOpacity * 0.25 : tintOpacity * 0.30))
                        }
                } else if reduceTransparency {
                    ZStack {
                        shape.fill(HarborColor.surface)
                        shape.fill(tint.opacity(0.10))
                    }
                } else if materialOnly {
                    // Offscreen snapshots cannot composite a material, so the card is drawn
                    // with a measured fill that matches how the glass reads on screen.
                    // Without this the dark pages render as flat grey plastic.
                    ZStack {
                        shape.fill(HarborColor.surface.opacity(scheme == .dark
                                                               ? (onBackdrop ? 0.74 : 0.60)
                                                               : (onBackdrop ? 0.88 : 0.82)))
                        shape.fill(Color.white.opacity(scheme == .dark ? 0.04 : 0.08))
                    }
                } else {
                    ZStack {
                        shape.fill(.ultraThinMaterial)
                        // Over a wallpaper the card keeps its glass but carries a heavier
                        // veil, so the scene shows through without washing the ink out.
                        shape.fill(HarborColor.surface.opacity(onBackdrop
                                                               ? (scheme == .dark ? 0.32 : 0.36)
                                                               : (scheme == .dark ? 0.22 : 0.30)))
                        shape.fill(tint.opacity(onBackdrop
                                                ? (scheme == .dark ? tintOpacity * 0.14 : tintOpacity * 0.18)
                                                : (scheme == .dark ? tintOpacity * 0.32 : tintOpacity)))
                    }
                }
            }
            .overlay {
                shape.strokeBorder(
                    LinearGradient(colors: contrast == .increased
                                   ? [.white.opacity(0.95), .white.opacity(0.5), .black.opacity(0.2)]
                                   : [.white.opacity(0.82), .white.opacity(0.14), .black.opacity(0.05)],
                                   startPoint: .topLeading, endPoint: .bottomTrailing),
                    lineWidth: contrast == .increased ? 1.5 : 1
                )
                .opacity(borderOpacity)
            }
            .overlay(alignment: .topLeading) {
                Capsule()
                    .fill(LinearGradient(colors: [.white.opacity(0.55), .white.opacity(0)],
                                         startPoint: .leading, endPoint: .trailing))
                    .frame(height: 1)
                    .padding(.horizontal, radius * 0.85)
                    .padding(.top, 1)
            }
            .clipShape(shape)
            .shadow(color: .black.opacity(shadow), radius: shadow * 160, y: shadow * 72)
    }
}

/// See `harborCard`: material + strong veil + hairline, no gradient stroke and no top
/// highlight. Those two flourishes are what made a dark page look like grey plastic.
struct HarborPaper: ViewModifier {
    var radius: CGFloat = 16
    var base: Color = HarborColor.surface

    @Environment(\.colorScheme) private var scheme
    @Environment(\.harborMaterialOnly) private var materialOnly
    @Environment(\.harborOnBackdrop) private var onBackdrop
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    /// How much of the surface colour sits on top of the material. Over a wallpaper the card
    /// has to stay a card: at the old 0.52 in dark mode a bright photo turned it pale grey
    /// while the ink stayed light, which is exactly the unreadable state this fixes.
    private var veil: Double {
        if onBackdrop { return scheme == .dark ? 0.80 : 0.84 }
        return scheme == .dark ? 0.56 : 0.72
    }

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content
            .background {
                ZStack {
                    if reduceTransparency {
                        shape.fill(base)
                    } else if materialOnly {
                        // Offscreen snapshots cannot composite a material.
                        shape.fill(base.opacity(onBackdrop ? (scheme == .dark ? 0.88 : 0.92) : 0.90))
                        shape.fill(Color.white.opacity(scheme == .dark ? 0.03 : 0.04))
                    } else {
                        shape.fill(.ultraThinMaterial)
                        shape.fill(base.opacity(veil))
                        shape.fill(Color.white.opacity(scheme == .dark ? 0.03 : 0.05))
                    }
                }
            }
            .overlay {
                shape.strokeBorder(contrast == .increased ? HarborColor.hairlineStrong : HarborColor.hairline,
                                   lineWidth: contrast == .increased ? 1.5 : 1)
            }
            .clipShape(shape)
            .shadow(color: .black.opacity(0.06), radius: 8, y: 3)
    }
}

extension View {
    func harborGlass(radius: CGFloat = 20, tint: Color = .white, tintOpacity: Double = 0.34,
                     shadow: Double = 0.10, borderOpacity: Double = 1, interactive: Bool = false) -> some View {
        modifier(HarborGlass(radius: radius, tint: tint, tintOpacity: tintOpacity,
                             shadow: shadow, borderOpacity: borderOpacity, interactive: interactive))
    }

    /// Content-layer card. Glass is the language of the chrome layer (sidebar, menu bar
    /// panel, hero, floating buttons); a settings page or a device list is content, so it
    /// gets a material with a strong veil and a hairline instead of the full glass stack.
    /// The result is the same card in both appearances and over a wallpaper.
    func harborCard(radius: CGFloat = 16, fill: Color = HarborColor.surface) -> some View {
        modifier(HarborPaper(radius: radius, base: fill))
    }
}

struct HarborVisualEffect: NSViewRepresentable {
    var material: NSVisualEffectView.Material = .sidebar
    var blending: NSVisualEffectView.BlendingMode = .withinWindow
    var cornerRadius: CGFloat = 0

    func makeNSView(context: Context) -> NSVisualEffectView {
        let view = NSVisualEffectView()
        view.material = material
        view.blendingMode = blending
        view.state = .followsWindowActiveState
        if cornerRadius > 0 {
            view.wantsLayer = true
            view.layer?.cornerRadius = cornerRadius
            view.layer?.cornerCurve = .continuous
            view.layer?.masksToBounds = true
        }
        return view
    }

    func updateNSView(_ view: NSVisualEffectView, context: Context) {
        view.material = material
        view.blendingMode = blending
        if cornerRadius > 0 {
            view.wantsLayer = true
            view.layer?.cornerRadius = cornerRadius
            view.layer?.cornerCurve = .continuous
            view.layer?.masksToBounds = true
        }
    }
}

// MARK: - Controls

struct HarborLevelBar: View {
    let percent: Int?
    var color: Color
    var height: CGFloat = 4
    var width: CGFloat? = nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geo in
            let total = width ?? geo.size.width
            ZStack(alignment: .leading) {
                Capsule().fill(HarborColor.ink.opacity(0.075))
                if let percent {
                    Capsule()
                        .fill(LinearGradient(colors: [color.opacity(0.68), color],
                                             startPoint: .leading, endPoint: .trailing))
                        .frame(width: max(height, total * CGFloat(percent) / 100))
                        .animation(reduceMotion ? nil : HarborMotion.selection, value: percent)
                }
            }
            .frame(width: total, height: height, alignment: .leading)
        }
        .frame(width: width, height: height)
        .accessibilityHidden(true)
    }
}

struct HarborSlider: View {
    @Binding var value: Double
    var tint: Color
    var enabled = true
    var label: String
    var range: ClosedRange<Double> = 0...100

    @State private var dragging = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        GeometryReader { geo in
            let knob: CGFloat = 12
            let span = max(1, geo.size.width - knob)
            let fraction = (value - range.lowerBound) / (range.upperBound - range.lowerBound)
            let x = span * min(max(fraction, 0), 1)
            ZStack(alignment: .leading) {
                Capsule().fill(HarborColor.ink.opacity(0.08)).frame(height: 4)
                Capsule()
                    .fill(LinearGradient(colors: [tint.opacity(0.72), tint],
                                         startPoint: .leading, endPoint: .trailing))
                    .frame(width: knob / 2 + x, height: 4)
                Circle()
                    .fill(.white)
                    .overlay(Circle().strokeBorder(.black.opacity(0.06), lineWidth: 0.5))
                    .shadow(color: .black.opacity(dragging ? 0.22 : 0.14), radius: dragging ? 3 : 2, y: 1)
                    .frame(width: knob, height: knob)
                    .offset(x: x)
            }
            .frame(height: 18)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { event in
                        guard enabled else { return }
                        dragging = true
                        let position = min(max(event.location.x - knob / 2, 0), span)
                        value = range.lowerBound + (position / span) * (range.upperBound - range.lowerBound)
                    }
                    .onEnded { _ in dragging = false }
            )
        }
        .frame(height: 18)
        .opacity(enabled ? 1 : 0.42)
        .allowsHitTesting(enabled)
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityValue("\(Int(value))%")
        .accessibilityAdjustableAction { direction in
            guard enabled else { return }
            switch direction {
            case .increment: value = min(range.upperBound, value + 5)
            case .decrement: value = max(range.lowerBound, value - 5)
            @unknown default: break
            }
        }
    }
}

struct HarborIconTile: View {
    let device: UIDevice
    var size: CGFloat = 38
    var tint: Color

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.31, style: .continuous)
            .fill(tint.opacity(0.12))
            .overlay {
                RoundedRectangle(cornerRadius: size * 0.31, style: .continuous)
                    .strokeBorder(tint.opacity(0.08), lineWidth: 1)
            }
            .frame(width: size, height: size)
            .overlay(DeviceGlyph(device: device, size: size * 0.56, tint: tint))
            .accessibilityHidden(true)
    }
}

struct HarborRing: View {
    let progress: Double
    var tint: Color
    var lineWidth: CGFloat = 6.5
    var size: CGFloat = 68

    /// Starts at zero and sweeps to the first real reading, then follows updates.
    @State private var drawn: Double = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var target: Double { max(0, min(progress, 1)) }

    var body: some View {
        ZStack {
            Circle().strokeBorder(HarborColor.ink.opacity(0.11), lineWidth: lineWidth)
            Circle()
                .inset(by: lineWidth / 2)
                .trim(from: 0, to: max(0.0001, drawn))
                .stroke(LinearGradient(colors: [tint.opacity(0.55), tint],
                                       startPoint: .top, endPoint: .bottom),
                        style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }
        .frame(width: size, height: size)
        .onAppear {
            if reduceMotion {
                drawn = target
            } else {
                drawn = 0
                withAnimation(.easeOut(duration: 0.85)) { drawn = target }
            }
        }
        .onChange(of: target) { _, newValue in
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.25)) { drawn = newValue }
        }
    }
}

struct HarborGlassButtonStyle: ButtonStyle {
    var tint: Color = .white
    var height: CGFloat = 30
    @Environment(\.harborOnBackdrop) private var onBackdrop

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 11, weight: .medium))
            .foregroundStyle(HarborColor.ink)
            .padding(.horizontal, 11)
            .frame(height: height)
            .background {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(HarborColor.surface.opacity(onBackdrop ? 1 : 0.96))
                    .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(tint.opacity(onBackdrop ? 0.04 : 0.10)))
                    .shadow(color: .black.opacity(0.10), radius: 5, y: 2)
            }
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous)
                .strokeBorder(HarborColor.hairline, lineWidth: 1))
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

struct HarborPrimaryButtonStyle: ButtonStyle {
    var tint: Color
    var height: CGFloat = 30

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 13)
            .frame(height: height)
            .background(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(LinearGradient(colors: [tint.opacity(0.92), tint],
                                         startPoint: .top, endPoint: .bottom))
            )
            .shadow(color: tint.opacity(0.28), radius: 6, y: 3)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.spring(response: 0.22, dampingFraction: 0.8), value: configuration.isPressed)
    }
}

/// A small themed switch. Native `Toggle(.switch)` renders grey when the hosting
/// window is not key, which made the mapping state unreadable in snapshots.
struct HarborSwitch: View {
    @Binding var isOn: Bool
    var tint: Color
    var label: String = "开关"
    var height: CGFloat = 18
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            withAnimation(reduceMotion ? nil : HarborMotion.selection) {
                isOn.toggle()
            }
        } label: {
            Capsule()
                .fill(isOn ? tint : HarborColor.ink.opacity(0.14))
                .frame(width: height * 1.72, height: height)
                .overlay(alignment: isOn ? .trailing : .leading) {
                    Circle()
                        .fill(.white)
                        .frame(width: height - 4, height: height - 4)
                        .shadow(color: .black.opacity(0.18), radius: 1.2, y: 0.8)
                        .padding(.horizontal, 2)
                }
                .overlay(Capsule().strokeBorder(.black.opacity(0.04), lineWidth: 0.5))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityValue(isOn ? "开" : "关")
        .accessibilityAddTraits(isOn ? [.isSelected] : [])
    }
}

/// Detail on demand: a 16pt ⓘ that explains itself in a native popover.
///
/// The page-level rule this belongs to: a row says what it is and offers its control. The
/// reason, the caveat or the tradeoff lives one click away, not as a permanent grey
/// paragraph under every control. Warnings that need attention never move here — they stay
/// inline and amber.
struct HarborInfoButton: View {
    let title: String
    let message: String
    var symbol = "info.circle"
    var width: CGFloat = 264
    @State private var showing = false

    var body: some View {
        Button { showing.toggle() } label: {
            Image(systemName: symbol)
                .font(.system(size: 11, weight: .regular))
                .foregroundStyle(HarborColor.tertiary)
                .frame(width: 16, height: 16)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(title)
        .popover(isPresented: $showing, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 5) {
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(HarborColor.ink)
                Text(message)
                    .font(.system(size: 11))
                    .foregroundStyle(HarborColor.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .lineSpacing(1.5)
            }
            .padding(12)
            .frame(width: width, alignment: .leading)
        }
        .accessibilityLabel(title)
        .accessibilityHint(message)
    }
}

// MARK: - Section

struct HarborSectionHeader<Trailing: View>: View {
    let title: String
    var count: Int? = nil
    @ViewBuilder var trailing: () -> Trailing
    @Environment(\.harborInk) private var ink

    init(_ title: String, count: Int? = nil, @ViewBuilder trailing: @escaping () -> Trailing) {
        self.title = title
        self.count = count
        self.trailing = trailing
    }

    var body: some View {
        HStack(spacing: 7) {
            Text(title).font(HarborType.section)
                .foregroundStyle(ink.primary)
                .shadow(color: ink.shadow, radius: 7, y: 1)
            if let count {
                Text("\(count)")
                    .font(HarborType.chipSemibold.monospacedDigit())
                    .foregroundStyle(ink.secondary)
                    .padding(.horizontal, 6).padding(.vertical, 1.5)
                    .background(Capsule().fill(ink.primary.opacity(0.10)))
            }
            Spacer()
            HStack(spacing: 6) { trailing() }
        }
        .padding(.horizontal, 2)
    }
}

/// An icon-only control for a section header. Sections own their data source (HID receivers,
/// CoreBluetooth, DDC), so each one can be refreshed on its own instead of only from the
/// page header that may already be scrolled out of view.
struct HarborSectionActionButton: View {
    let symbol: String
    let help: String
    /// Spin the glyph once per click, so a refresh that returns the same numbers still
    /// looks like it did something.
    var rotates = false
    var action: () -> Void

    @State private var angle = 0.0
    @State private var hover = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            if rotates {
                withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.45)) { angle += 360 }
            }
            action()
        } label: {
            Image(systemName: symbol)
                .font(.system(size: 10.5, weight: .semibold))
                .rotationEffect(.degrees(angle))
                .foregroundStyle(hover ? HarborColor.ink : HarborColor.secondary)
                .frame(width: 24, height: 22)
                .background(RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(HarborColor.surface.opacity(hover ? 0.98 : 0.88)))
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(HarborColor.hairline, lineWidth: 1))
                .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .help(help)
        .accessibilityLabel(help)
    }
}

extension HarborSectionHeader where Trailing == EmptyView {
    init(_ title: String, count: Int? = nil) {
        self.init(title, count: count) { EmptyView() }
    }
}
/// A single green bolt marking a device that is on power. No badge, no text: "正在充电" pulses
/// (a slow breathing glow so it reads as live without being noisy), "已充满" is steady. Anything
/// else — not charging, or a protocol that cannot report charge state — draws nothing at all.
struct HarborChargeBolt: View {
    let charge: ChargeState
    var size: CGFloat = 12
    /// Only the charging state breathes; "full" stays calm so a desk full of fully-charged gear
    /// is not a field of pulsing lights.
    private var breathing: Bool { charge == .charging }

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.harborAnimationsEnabled) private var animationsEnabled
    @Environment(\.harborOffscreen) private var offscreen

    private var animating: Bool { breathing && !reduceMotion && animationsEnabled }

    var body: some View {
        // The live path is a CALayer animation in AmbientAnimationViews.swift. The SwiftUI
        // `repeatForever` this replaces invalidated the entire hosting view every frame; even
        // a row of charging devices kept the window rendering non-stop.
        Group {
            if offscreen {
                // ImageRenderer cannot capture NSViewRepresentable. Keep the static SwiftUI
                // bolt (same glow as before) for README/CI snapshots.
                HarborBoltGlow(size: size, progress: 0)
            } else if animating {
                HarborBoltPulse(size: size)
            } else if breathing {
                BoltShape(progress: 0, size: size)
            } else {
                HarborBoltGlow(size: size, progress: 0)
            }
        }
        .help(charge == .charging ? "正在充电" : "已充满")
    }
}

/// The breathing bolt with a fixed-radius glow. Opacity and scale are composite-only; animating
/// `shadowRadius` instead forces an offscreen pass per device per frame, which is what a panel
/// full of charging gear was doing.
struct HarborBoltGlow: View {
    var size: CGFloat = 12
    /// 0 = trough, 1 = peak; same curve as `BoltShape` minus the radius swell.
    var progress: Double = 0

    var body: some View {
        Image(systemName: "bolt.fill")
            .font(.system(size: size, weight: .bold))
            .foregroundStyle(Color.harborGreen)
            .shadow(color: Color.harborGreen.opacity(0.85), radius: size * 0.55)
            .opacity(0.55 + 0.45 * progress)
            .scaleEffect(0.94 + 0.18 * progress)
    }
}

/// The bolt's visual at a given 0…1 breathing progress, drawn without any animation so the same
/// styling can be rendered at an exact phase (snapshots, GIF frames). `progress` == 0 is the dim
/// trough, 1 the bright peak: opacity 0.55→1, glow 0.15→0.85, scale 0.94→1.12.
struct BoltShape: View {
    var progress: Double
    var size: CGFloat = 12

    var body: some View {
        Image(systemName: "bolt.fill")
            .font(.system(size: size, weight: .bold))
            .foregroundStyle(Color.harborGreen)
            .shadow(color: Color.harborGreen.opacity(0.15 + 0.70 * progress),
                    radius: size * (0.15 + 0.40 * progress))
            .opacity(0.55 + 0.45 * progress)
            .scaleEffect(0.94 + 0.18 * progress)
    }
}

// MARK: - Typography

/// The settings pages follow the macOS text ladder measured in System Settings:
/// 13pt body, 11pt explanation, 10.5pt caption. Nothing below 10pt — the old pages
/// ran 9pt captions, which is under the platform's readability floor.
enum HarborType {
    static let pageTitle = Font.system(size: 26, weight: .bold)
    static let pageSubtitle = Font.system(size: 11.5)
    static let section = Font.system(size: 13, weight: .semibold)
    static let rowTitle = Font.system(size: 13, weight: .medium)
    static let rowTitleSemibold = Font.system(size: 13, weight: .semibold)
    static let rowDetail = Font.system(size: 11)
    static let caption = Font.system(size: 10.5)
    static let chip = Font.system(size: 10.5, weight: .medium)
    static let chipSemibold = Font.system(size: 10.5, weight: .semibold)
    static let number = Font.system(size: 13, weight: .bold).monospacedDigit()
    static let bigNumber = Font.system(size: 16, weight: .bold).monospacedDigit()

    /// Settings row height: title + explanation on two lines.
    static let rowHeight: CGFloat = 58
    /// Every control that sits in a page header is this tall, so the trailing cluster of
    /// two pages can never drift apart again.
    static let headerControlHeight: CGFloat = 30
    /// Inner height of a segmented control; its 2pt trough padding brings it to 30.
    static let segmentHeight: CGFloat = 26
    /// Vertical rhythm between sections.
    static let sectionGap: CGFloat = 22
    static let cardRadius: CGFloat = 14
}

// MARK: - Segmented control

/// Two to four mutually exclusive choices. Drawn in the app's own language instead of
/// AppKit's grey trough, and it keeps the sliding selection the rest of the app uses.
struct HarborSegmented<Item: Hashable>: View {
    let items: [Item]
    @Binding var selection: Item
    var label: (Item) -> String
    var symbol: ((Item) -> String)? = nil
    /// Spoken label when the visible label is empty (icon-only segments).
    var itemLabel: ((Item) -> String)? = nil
    var tint: Color
    var height: CGFloat = 26
    var compact = false
    @Namespace private var pill
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.harborOnBackdrop) private var onBackdrop

    var body: some View {
        HStack(spacing: 2) {
            ForEach(items, id: \.self) { item in
                let active = item == selection
                Button {
                    withAnimation(reduceMotion ? nil : HarborMotion.selection) { selection = item }
                } label: {
                    HStack(spacing: 5) {
                        if let symbol {
                            Image(systemName: symbol(item)).font(.system(size: 10, weight: .semibold))
                        }
                        Text(label(item)).font(HarborType.chip)
                    }
                    .foregroundStyle(active ? Color.white : HarborColor.secondary)
                    .padding(.horizontal, compact ? 8 : 10)
                    .frame(height: height)
                    .background {
                        if active {
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(tint)
                                .shadow(color: tint.opacity(0.28), radius: 4, y: 1.5)
                                .matchedGeometryEffect(id: "harbor-segment", in: pill)
                        }
                    }
                    .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityLabel((itemLabel ?? label)(item))
                .accessibilityAddTraits(active ? [.isSelected] : [])
            }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: 9, style: .continuous)
            .fill(onBackdrop ? HarborColor.surface.opacity(0.86)
                          : HarborColor.ink.opacity(scheme == .dark ? 0.10 : 0.055)))
        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous)
            .strokeBorder(HarborColor.hairline, lineWidth: 1))
        .fixedSize()
        .accessibilityElement(children: .contain)
    }
}

// MARK: - Popup

/// A value control for lists that are too long to show as segments (refresh interval,
/// charge threshold). The menu is native, the closed state is drawn here.
struct HarborPopup<Item: Hashable>: View {
    let items: [Item]
    @Binding var selection: Item
    var label: (Item) -> String
    var width: CGFloat = 128

    var body: some View {
        Button {
            let titles = items.map(label)
            let current = items.firstIndex(of: selection) ?? 0
            HarborMenuPresenter.shared.present(titles: titles, selected: current) { index in
                guard items.indices.contains(index) else { return }
                selection = items[index]
            }
        } label: {
            HStack(spacing: 6) {
                Text(label(selection))
                    .font(HarborType.chip)
                    .foregroundStyle(HarborColor.ink)
                Spacer(minLength: 2)
                Image(systemName: "chevron.down")
                    .font(.system(size: 8, weight: .semibold))
                    .foregroundStyle(HarborColor.tertiary)
            }
            .padding(.horizontal, 9)
            .frame(width: width, height: 26)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(HarborColor.surface.opacity(0.92)))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(HarborColor.hairline, lineWidth: 1))
            .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(.plain)
        .fixedSize()
        .accessibilityLabel(label(selection))
        .accessibilityAddTraits(.isButton)
    }
}

/// Pops a native menu at the pointer and reports the chosen index.
@MainActor
final class HarborMenuPresenter: NSObject, NSMenuDelegate {
    static let shared = HarborMenuPresenter()
    private var handler: ((Int) -> Void)?

    func present(titles: [String], selected: Int, onPick: @escaping (Int) -> Void) {
        handler = onPick
        let menu = NSMenu()
        menu.autoenablesItems = false
        for (index, title) in titles.enumerated() {
            let item = NSMenuItem(title: title, action: #selector(pick(_:)), keyEquivalent: "")
            item.target = self
            item.tag = index
            item.state = index == selected ? .on : .off
            menu.addItem(item)
        }
        menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    @objc private func pick(_ sender: NSMenuItem) {
        handler?(sender.tag)
        handler = nil
    }
}

// MARK: - Status chip

struct HarborStatusChip: View {
    let text: String
    let tint: Color
    var symbol: String? = nil
    var filled = true

    var body: some View {
        HStack(spacing: 4) {
            if let symbol {
                Image(systemName: symbol).font(.system(size: 9, weight: .bold))
            } else {
                Circle().fill(tint).frame(width: 5, height: 5)
            }
            Text(text).font(HarborType.chip).foregroundStyle(tint)
        }
        .padding(.horizontal, 7).padding(.vertical, 3)
        .background(Capsule().fill(tint.opacity(filled ? 0.12 : 0)))
    }
}

// MARK: - Settings group

/// One card holding settings rows, separated by hairlines. Every settings group on the
/// two preference pages is built from this so the rhythm can never drift again.
struct HarborSettingsGroup<Content: View>: View {
    var radius: CGFloat = HarborType.cardRadius
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(spacing: 0) { content() }
            .harborCard(radius: radius)
    }
}

struct HarborSettingsRow<Trailing: View>: View {
    let title: String
    /// Only for text a person must read to use the row correctly: a state the control
    /// cannot show (waiting for approval) or a warning. An explanation of how the setting
    /// works belongs in `help`, which costs no vertical space.
    var detail: String? = nil
    /// Warnings (a permission that was denied, a login item the system refuses) read in
    /// amber; ordinary explanations stay tertiary.
    var detailTint: Color? = nil
    /// Detail on demand for a row that needs no permanent second line.
    var help: String? = nil
    var symbol: String? = nil
    var tint: Color = HarborColor.tertiary
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 12) {
            if let symbol {
                Image(systemName: symbol)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(tint)
                    .frame(width: 22, height: 22)
                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(tint.opacity(0.12)))
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(HarborType.rowTitle)
                    .foregroundStyle(HarborColor.ink)
                if let detail {
                    Text(detail)
                        .font(HarborType.rowDetail)
                        .foregroundStyle(detailTint ?? HarborColor.tertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 12)
            trailing()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: detail == nil ? 44 : HarborType.rowHeight)
        .help(help ?? "")
    }
}

struct HarborSettingsDivider: View {
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        Rectangle()
            .fill(contrast == .increased ? HarborColor.hairlineStrong : HarborColor.hairline)
            .frame(height: contrast == .increased ? 1.5 : 1)
            .padding(.leading, 14)
    }
}

/// Section title + one-line explanation, used above every settings group.
struct HarborSettingsSectionLabel: View {
    let title: String
    var detail: String? = nil
    @Environment(\.harborInk) private var ink

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(title)
                .font(HarborType.section)
                .foregroundStyle(ink.primary)
            if let detail {
                Text(detail)
                    .font(HarborType.caption)
                    .foregroundStyle(ink.secondary)
            }
            Spacer(minLength: 0)
        }
        .shadow(color: ink.shadow, radius: 5, y: 0)
        .padding(.horizontal, 2)
    }
}

/// Applies a pinned appearance to the whole app; `system` hands it back to macOS.
enum AppearanceModeApplier {
    @MainActor
    static func apply(_ mode: AppearanceMode) {
        NSApp.appearance = mode.nsAppearance
    }
}
