import SwiftUI
import BatteryHarborCore

let harborAppVersion = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.9.3"

// MARK: - Root

struct RootView: View {
    @ObservedObject var store: DeviceStore
    @ObservedObject var appearance: AppearanceStore
    @ObservedObject var router: AppRouter
    @ObservedObject private var updates = UpdateStore.shared

    var body: some View {
        ZStack {
            MainWindowView(store: store, appearance: appearance, router: router)
                .environmentObject(appearance)
                .frame(minWidth: 920, minHeight: 640)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(appearance.backdropFallbackColor)

            if updates.promptVisible {
                Color.black.opacity(0.26)
                    .ignoresSafeArea()
                UpdateDialogView(updates: updates, palette: appearance.palette)
                    .transition(.opacity.combined(with: .scale(scale: 0.98)))
            }
        }
        .animation(.easeOut(duration: 0.18), value: updates.promptVisible)
    }
}

struct MainWindowView: View {
    @ObservedObject var store: DeviceStore
    @ObservedObject var appearance: AppearanceStore
    @ObservedObject var router: AppRouter

    var body: some View {
        ZStack {
            // Its own view, so a router change re-evaluates the page but not the photo.
            // The window body reads `appearance` for the scrim and ink; without this
            // boundary every section switch also re-ran the background subtree.
            HarborWindowBackdrop(appearance: appearance)
            HStack(spacing: 0) {
                HarborSidebar(store: store, appearance: appearance, router: router)
                ZStack {
                    if !appearance.hasBackground {
                        HarborAurora(palette: appearance.palette)
                    } else {
                        headerScrim
                    }
                    // Sections swap in one transaction: the old page leaves as the new one
                    // is committed, so no two pages are ever composited together. The
                    // movement belongs to the sidebar pill, not to the page.
                    //
                    // `.identity` is load-bearing, not decoration. `withAnimation` around
                    // the selection (which is what makes the pill slide) would otherwise
                    // apply SwiftUI's default cross-fade to the incoming page, and a
                    // half-faded page lets the wallpaper through: the window visibly
                    // brightens and dims mid-switch.
                    page
                        .id(pageID)
                        .transition(.identity)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(appearance.backdropFallbackColor)
        .environment(\.harborOnBackdrop, appearance.hasBackground)
        .environment(\.harborInk, inkSet)
        .ignoresSafeArea(.container, edges: .top)
        .onChange(of: appearance.grouping) { _, _ in
            // Only device pages depend on the grouping; changing it from Settings keeps
            // the user where they are.
            if router.section == .devices || router.section == .displays {
                router.group = nil
                router.section = .overview
            }
        }
    }

    /// One ink set for the whole window, resolved from what is actually behind it.
    private var inkSet: HarborInk {
        guard appearance.hasBackground else { return .standard }
        return appearance.backdropTone == .dark ? .onDarkBackdrop : .onLightBackdrop
    }

    /// Section switches get a fresh page. Group switches inside the device page update it in
    /// place: rebuilding that page recreated every glass card and scroll view, and that
    /// rebuild is what let the wallpaper show a white frame mid-switch.
    private var pageID: String { router.section.rawValue }

    /// A soft wash behind the page title, in the direction of the ink it carries. Photos vary
    /// wildly in brightness; this is what guarantees the header reads on any of them.
    private var headerScrim: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [appearance.backdropTone == .dark
                                    ? Color.black.opacity(0.42)
                                    : Color.white.opacity(0.42),
                                    .clear],
                           startPoint: .top, endPoint: .bottom)
                .frame(height: 148)
            Spacer(minLength: 0)
        }
        .allowsHitTesting(false)
    }

    @ViewBuilder
    private var page: some View {
        switch router.section {
        case .overview:
            HarborOverviewPage(store: store, appearance: appearance)
        case .devices:
            HarborDeviceGroupPage(store: store, appearance: appearance, router: router)
        case .displays:
            HarborDisplaysPage(store: store, appearance: appearance)
        case .appearance:
            HarborAppearancePage(store: store, appearance: appearance)
        case .general:
            HarborGeneralPage(store: store, appearance: appearance)
        }
    }
}

/// The photo or built-in wash behind the window. Kept separate from `MainWindowView` so
/// navigation only invalidates the page; the backdrop's body depends on `appearance` alone.
private struct HarborWindowBackdrop: View {
    @ObservedObject var appearance: AppearanceStore

    var body: some View {
        Group {
            if let background = appearance.backgroundImage {
                HarborCustomBackground(image: background,
                                       blur: appearance.backgroundBlur,
                                       dim: appearance.backgroundDim,
                                       palette: appearance.palette)
            } else if let wash = appearance.wash {
                HarborWashBackground(wash: wash,
                                     blur: appearance.backgroundBlur,
                                     dim: appearance.backgroundDim)
            }
        }
    }
}

// MARK: - Sidebar

struct HarborSidebar: View {
    @ObservedObject var store: DeviceStore
    @ObservedObject var appearance: AppearanceStore
    @ObservedObject var router: AppRouter
    @ObservedObject private var updates = UpdateStore.shared
    @Environment(\.colorScheme) private var scheme
    @Namespace private var navSelection
    @State private var hovered: String?
    @Environment(\.harborOffscreen) private var offscreen
    @Environment(\.harborMaterialOnly) private var materialOnly
    @Environment(\.harborInk) private var ink
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    private var groups: [DeviceGroup] { store.groups(for: appearance.grouping) }
    private var preferences: [MainSection] { [.appearance, .general] }

    /// True while any backdrop (photo or built-in wash) is behind the window. The sidebar then
    /// becomes a tinted sheet over that backdrop instead of the system material, which would
    /// sample the desktop and turn a wash into flat grey.
    private var onBackdrop: Bool { appearance.hasBackground }
    /// Which ink the backdrop needs — measured for a photo, declared for a wash.
    private var lightInk: Bool { onBackdrop && appearance.backdropTone == .dark }

    private var sidebarInk: Color { ink.primary }
    private var sidebarSecondary: Color { ink.secondary }
    private var sidebarTertiary: Color { ink.tertiary }
    private var sidebarHairline: Color { ink.hairline }
    private var sidebarHoverFill: Color {
        onBackdrop ? sidebarInk.opacity(0.08) : HarborColor.ink.opacity(0.055)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Color.clear.frame(height: 38)
            brand
                .padding(.horizontal, 10)
                .padding(.bottom, 26)

            groupLabel("工作台")
            VStack(spacing: 3) {
                navItem(id: "overview", title: "概览", symbol: "square.grid.2x2",
                        count: nil, selected: router.section == .overview) {
                    select(.overview)
                }
                ForEach(groups) { group in
                    navItem(id: group.id, title: group.title, symbol: group.symbol,
                            count: group.count, selected: isSelected(group)) {
                        select(group)
                    }
                }
            }

            groupLabel("偏好")
                .padding(.top, 22)
            VStack(spacing: 3) {
                ForEach(preferences) { section in
                    navItem(id: section.rawValue, title: section.title, symbol: section.symbol,
                            count: nil, selected: router.section == section,
                            badge: section == .general && updates.hasUpdateBadge) {
                        select(section)
                    }
                }
            }

            Spacer(minLength: 22)
            statusCard
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 14)
        .frame(width: 218)
        .frame(maxHeight: .infinity)
        .background {
            if onBackdrop {
                HarborBackdropSidebar(tone: appearance.backdropTone)
            } else if reduceTransparency || offscreen {
                // Respect "Reduce transparency": a solid sidebar instead of a material.
                ZStack {
                    HarborColor.surface
                    LinearGradient(colors: [.white.opacity(scheme == .dark ? 0.03 : 0.30),
                                            .white.opacity(scheme == .dark ? 0.01 : 0.10)],
                                   startPoint: .topLeading, endPoint: .bottomTrailing)
                }
            } else {
                ZStack {
                    HarborVisualEffect(material: .sidebar, blending: .withinWindow)
                    LinearGradient(colors: [.white.opacity(scheme == .dark ? 0.03 : 0.42),
                                            .white.opacity(scheme == .dark ? 0.01 : 0.16)],
                                   startPoint: .topLeading, endPoint: .bottomTrailing)
                }
            }
        }
        .overlay(alignment: .trailing) {
            Rectangle().fill(sidebarHairline).frame(width: 1)
        }
    }

    private var brand: some View {
        HStack(spacing: 10) {
            HarborAppMark(size: 34)
            VStack(alignment: .leading, spacing: 1) {
                Text("BatteryHarbor")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(sidebarInk)
                Text("ONE HARBOR")
                    .font(.system(size: 9, weight: .semibold))
                    .tracking(1.1)
                    .foregroundStyle(sidebarTertiary)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .onTapGesture { select(.overview) }
        .accessibilityAddTraits(.isButton)
    }

    private func isSelected(_ group: DeviceGroup) -> Bool {
        if group.isDisplay { return router.section == .displays }
        return router.section == .devices && router.group == group.key
    }

    private func groupLabel(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 10, weight: .semibold))
            .tracking(0.8)
            .foregroundStyle(sidebarTertiary)
            .padding(.leading, 10)
            .padding(.bottom, 7)
    }

    private func navItem(id: String, title: String, symbol: String, count: Int?,
                         selected: Bool, badge: Bool = false,
                         action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 9) {
                navIcon(symbol, selected: selected)
                Text(title)
                    .font(.system(size: 13, weight: selected ? .semibold : .medium))
                    .lineLimit(1)
                Spacer(minLength: 0)
                if badge {
                    Circle()
                        .fill(Color.harborGreen)
                        .frame(width: 6, height: 6)
                        .overlay(Circle().strokeBorder(selected ? Color.white.opacity(0.9) : .clear,
                                                       lineWidth: 1))
                        .accessibilityLabel("有可用更新")
                }
                if let count, count > 0 {
                    Text("\(count)")
                        .font(.system(size: 10, weight: .semibold).monospacedDigit())
                        // Solid white: the 90% tint missed 4.5:1 on some fills; the
                        // badge keeps hierarchy through its 10pt size instead of opacity.
                        .foregroundStyle(selected ? Color.white : sidebarTertiary)
                }
            }
            .foregroundStyle(selected ? Color.white : sidebarSecondary)
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background {
                ZStack {
                    if selected {
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .fill(appearance.palette.selectionFill(for: scheme))
                            .shadow(color: appearance.palette.accent.opacity(0.32), radius: 7, y: 3)
                            .matchedGeometryEffect(id: "nav-selection", in: navSelection)
                    } else if hovered == id {
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .fill(sidebarHoverFill)
                    }
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering in
            if hovering { hovered = id } else if hovered == id { hovered = nil }
        }
        .accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    @ViewBuilder
    private func navIcon(_ symbol: String, selected: Bool) -> some View {
        if symbol == "bluetooth" {
            BluetoothRune()
                .stroke(selected ? Color.white : sidebarSecondary,
                        style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
                .frame(width: 9.2, height: 13.6)
                .frame(width: 16)
        } else {
            Image(systemName: symbol)
                .font(.system(size: 12.5, weight: .medium))
                .frame(width: 16)
        }
    }

    /// The selection pill is the only thing that travels between sections, so the
    /// animation wraps the navigation and nothing else: the page itself is swapped in the
    /// same transaction and is never faded, slid or blurred.
    private func select(_ section: MainSection) {
        guard router.section != section || router.group != nil else { return }
        withAnimation(HarborMotion.selection) {
            router.group = nil
            router.section = section
        }
    }

    private func select(_ group: DeviceGroup) {
        withAnimation(HarborMotion.selection) {
            if group.isDisplay {
                router.group = nil
                router.section = .displays
            } else {
                router.group = group.key
                router.section = .devices
            }
        }
    }

    /// The small "harbor watch" card at the bottom-left. It replaces the old version
    /// line with three live readings: interval, device count and last sync.
    private var statusCard: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 5) {
                Text("HARBOR WATCH")
                    .font(.system(size: 9, weight: .semibold))
                    .tracking(1.2)
                    .foregroundStyle(sidebarTertiary)
                Spacer()
                HarborWatchBars()
            }
            HStack(alignment: .firstTextBaseline) {
                Text("守护中")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(sidebarInk)
                Spacer()
                Text("v\(harborAppVersion)")
                    .font(.system(size: 9).monospacedDigit())
                    .foregroundStyle(sidebarTertiary)
            }
            Divider().overlay(sidebarHairline)
            HStack(spacing: 0) {
                watchStat("间隔", ReportPolicy.label(store.reportInterval))
                Rectangle().fill(sidebarHairline).frame(width: 1, height: 17)
                watchStat("设备", "\(store.all.count)")
                Rectangle().fill(sidebarHairline).frame(width: 1, height: 17)
                watchStat("上次", lastSyncText)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            ZStack {
                if onBackdrop {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(lightInk ? Color.black.opacity(0.30) : Color.white.opacity(0.52))
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(lightInk ? Color.white.opacity(0.04) : Color.white.opacity(0.12))
                } else if materialOnly {
                    // Offscreen snapshots cannot composite a material; without a measured
                    // fill the watch card turns light grey on the dark pages.
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(HarborColor.surface.opacity(scheme == .dark ? 0.10 : 0.55))
                } else {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(.ultraThinMaterial)
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(Color.white.opacity(0.34))
                }
            }
        }
        .overlay {
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(sidebarHairline, lineWidth: 1)
        }
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .shadow(color: .black.opacity(lightInk ? 0.18 : 0.05), radius: 8, y: 3)
    }

    private var lastSyncText: String {
        let dates = store.all.compactMap(\.updated)
        guard let latest = dates.max() else { return "尚未读取" }
        let seconds = max(0, Date().timeIntervalSince(latest))
        if seconds < 90 { return "刚刚" }
        let minutes = Int(seconds / 60)
        if minutes < 60 { return "\(minutes) 分钟前" }
        let hours = Int(seconds / 3600)
        if hours < 48 { return "\(hours) 小时前" }
        return "\(Int(seconds / 86400)) 天前"
    }

    private func watchStat(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label)
                .font(.system(size: 9))
                .foregroundStyle(sidebarTertiary)
            Text(value)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(sidebarInk)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, 6)
    }
}

/// The sidebar over a wallpaper. Deliberately a real translucent sheet instead of the system
/// `.sidebar` material: the backdrop lives *inside* this window, and `NSVisualEffectView`
/// samples the window's backdrop (the desktop), which turned every wash into flat grey.
///
/// The tint is chosen from the measured tone of the backdrop, so a warm dune wallpaper gets a
/// warm cream sidebar and a bright photo gets a light sheet with dark ink.
private struct HarborBackdropSidebar: View {
    let tone: BackdropTone

    private var light: Bool { tone == .light }

    var body: some View {
        ZStack {
            Rectangle().fill(light ? Color.white.opacity(0.55) : Color.black.opacity(0.42))
            Rectangle().fill(light ? Color(hex: 0xFFF6EC).opacity(0.10) : Color.white.opacity(0.04))
            LinearGradient(colors: [.white.opacity(light ? 0.22 : 0.10), .clear,
                                    .black.opacity(light ? 0.03 : 0.10)],
                           startPoint: .topLeading, endPoint: .bottomTrailing)
        }
    }
}

/// Four tiny live bars in the watch card; they stand still when Reduce Motion is on or when
/// the window is not visible (an occluded window keeps its views alive, so `onDisappear` is
/// not enough to stop the work). The animation itself lives in `AmbientAnimationViews.swift`
/// as a `CALayer` animation: a SwiftUI `repeatForever` here rebuilt the whole window's display
/// list on every frame and cost ~30% CPU on an M4.
private struct HarborWatchBars: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.harborAnimationsEnabled) private var animationsEnabled
    @Environment(\.harborOffscreen) private var offscreen
    private let heights: [CGFloat] = [5, 9, 6, 11]

    private var animating: Bool { !reduceMotion && animationsEnabled }

    var body: some View {
        if offscreen {
            // ImageRenderer cannot capture NSViewRepresentable; the README/CI snapshot path
            // gets a static SwiftUI drawing of the same four bars.
            HStack(alignment: .bottom, spacing: 2) {
                ForEach(0..<4, id: \.self) { index in
                    Capsule()
                        .fill(Color.harborGreen.opacity(0.55 + Double(index) * 0.10))
                        .frame(width: 2, height: heights[index])
                }
            }
            .frame(width: 14, height: 11, alignment: .bottom)
            .accessibilityHidden(true)
        } else {
            HarborWatchBarsLayer(animating: animating)
                .frame(width: 14, height: 11)
                .accessibilityHidden(true)
        }
    }
}

// MARK: - Page shell

struct HarborPageHeader<Trailing: View>: View {
    let title: String
    let subtitle: String
    @ViewBuilder var trailing: () -> Trailing
    @Environment(\.harborInk) private var ink

    init(_ title: String, _ subtitle: String, @ViewBuilder trailing: @escaping () -> Trailing) {
        self.title = title
        self.subtitle = subtitle
        self.trailing = trailing
    }

    var body: some View {
        HStack(alignment: .center, spacing: 16) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(HarborType.pageTitle)
                    .foregroundStyle(ink.primary)
                    .shadow(color: ink.shadow, radius: 9, y: 1)
                Text(subtitle)
                    .font(HarborType.pageSubtitle)
                    .foregroundStyle(ink.secondary)
                    .shadow(color: ink.shadow, radius: 7, y: 1)
            }
            Spacer(minLength: 12)
            HStack(spacing: 8) { trailing() }
        }
    }
}

extension HarborPageHeader where Trailing == EmptyView {
    init(_ title: String, _ subtitle: String) {
        self.init(title, subtitle) { EmptyView() }
    }
}

struct HarborRefreshButton: View {
    @ObservedObject var store: DeviceStore
    @State private var angle = 0.0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            if !reduceMotion {
                withAnimation(.easeInOut(duration: 0.45)) { angle += 360 }
            }
            store.refreshAll()
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 10, weight: .semibold))
                    .rotationEffect(.degrees(angle))
                Text("刷新全部").font(.system(size: 11, weight: .medium))
            }
        }
        .buttonStyle(HarborGlassButtonStyle())
        .help("重新读取全部设备电量与显示器状态")
    }
}

struct HarborRescanButton: View {
    @ObservedObject var store: DeviceStore
    @State private var angle = 0.0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            if !reduceMotion {
                withAnimation(.easeInOut(duration: 0.45)) { angle += 360 }
            }
            store.rescan()
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "arrow.triangle.2.circlepath")
                    .font(.system(size: 10, weight: .semibold))
                    .rotationEffect(.degrees(angle))
                Text("重新扫描").font(.system(size: 11, weight: .medium))
            }
        }
        .buttonStyle(HarborGlassButtonStyle())
        .help("重新发现设备；只恢复当前在线、已删除的设备")
    }
}

// MARK: - Scoped feature notices and actions

struct HarborNextStepButton: View {
    let title: String
    let palette: ThemePalette
    let action: () -> Void
    @Environment(\.colorScheme) private var scheme
    @FocusState private var focused: Bool

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(title)
                Image(systemName: "arrow.up.right")
                    .font(.system(size: 8, weight: .semibold))
                    .accessibilityHidden(true)
            }
            .fixedSize()
        }
        .buttonStyle(HarborNextStepButtonStyle(tint: palette.textColor(for: scheme), focused: focused))
        .focused($focused)
        .accessibilityLabel(title)
    }
}

private struct HarborNextStepButtonStyle: ButtonStyle {
    let tint: Color
    let focused: Bool

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: 7, style: .continuous)
        configuration.label
            .font(HarborType.chipSemibold)
            .foregroundStyle(tint)
            .padding(.horizontal, 10)
            .frame(height: 26)
            .background(shape.fill(tint.opacity(configuration.isPressed ? 0.18 : 0.075)))
            .overlay(shape.strokeBorder(tint.opacity(focused ? 1 : 0.27), lineWidth: focused ? 2 : 1))
            .contentShape(shape)
    }
}

struct HarborFeatureGlyph: View {
    let symbol: String
    let tint: Color
    var size: CGFloat = 13

    var body: some View {
        Group {
            if symbol == "bluetooth" {
                BluetoothRune()
                    .stroke(tint, style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
                    .frame(width: size * 0.68, height: size)
            } else {
                Image(systemName: symbol)
                    .font(.system(size: size, weight: .medium))
                    .foregroundStyle(tint)
            }
        }
        .accessibilityHidden(true)
    }
}

private struct HarborFeatureNotice<Trailing: View>: View {
    let symbol: String
    let tint: Color
    let title: String
    let detail: String
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 11) {
            HarborFeatureGlyph(symbol: symbol, tint: tint, size: 16)
                .frame(width: 36, height: 36)
                .background(RoundedRectangle(cornerRadius: 11, style: .continuous).fill(tint.opacity(0.11)))
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(HarborType.rowTitleSemibold).foregroundStyle(HarborColor.ink)
                Text(detail).font(HarborType.rowDetail).foregroundStyle(HarborColor.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 6)
            trailing()
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .frame(minHeight: 72)
        .harborCard(radius: 14)
    }
}

struct HarborBluetoothFeature {
    enum Action { case activate, privacySettings, bluetoothSettings }
    struct Notice { let title: String; let detail: String }

    let badge: String
    var tint = HarborColor.secondary
    var notice: Notice? = nil
    var action: Action? = nil

    static func presentation(for state: BluetoothScanState) -> Self {
        switch state {
        case .notDetermined:
            return Self(badge: "尚未授权",
                        notice: Notice(title: "蓝牙尚未授权", detail: "用于读取蓝牙设备的电量。"),
                        action: .activate)
        case .denied:
            return Self(badge: "已拒绝", tint: .harborAmberText,
                        notice: Notice(title: "蓝牙授权被拒绝",
                                       detail: "在系统设置的「隐私与安全性 → 蓝牙」中允许本应用。"),
                        action: .privacySettings)
        case .restricted:
            return Self(badge: "受系统限制", tint: .harborAmberText,
                        notice: Notice(title: "蓝牙访问受系统限制", detail: "系统当前不允许读取蓝牙设备电量。"))
        case .poweredOff:
            return Self(badge: "蓝牙已关闭",
                        notice: Notice(title: "蓝牙已关闭", detail: "打开蓝牙后即可重新读取电量。"),
                        action: .bluetoothSettings)
        case .unsupported:
            return Self(badge: "不可用",
                        notice: Notice(title: "此 Mac 不支持低功耗蓝牙", detail: "无法通过低功耗蓝牙读取设备电量。"))
        case .initializing:
            return Self(badge: "准备中",
                        notice: Notice(title: "正在准备蓝牙", detail: "正在等待系统就绪。"))
        case .ready:
            return Self(badge: "已授权", tint: .harborGreen)
        }
    }
}

struct HarborBluetoothActionButton: View {
    let action: HarborBluetoothFeature.Action
    let palette: ThemePalette
    let activate: () -> Void
    @Environment(\.openURL) private var openURL

    private static let privacyURL = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth")!
    private static let bluetoothURL = URL(string: "x-apple.systempreferences:com.apple.BluetoothSettings")!

    var body: some View {
        switch action {
        case .activate:
            Button("允许蓝牙…", action: activate)
                .buttonStyle(HarborGlassButtonStyle(height: 26))
        case .privacySettings:
            HarborNextStepButton(title: "打开蓝牙权限设置", palette: palette) { openURL(Self.privacyURL) }
        case .bluetoothSettings:
            HarborNextStepButton(title: "打开蓝牙设置", palette: palette) { openURL(Self.bluetoothURL) }
        }
    }
}

private struct HarborBluetoothNotice: View {
    let store: DeviceStore
    let palette: ThemePalette
    let feature: HarborBluetoothFeature

    var body: some View {
        if let notice = feature.notice {
            HarborFeatureNotice(symbol: "bluetooth", tint: feature.tint, title: notice.title, detail: notice.detail) {
                if let action = feature.action {
                    HarborBluetoothActionButton(action: action, palette: palette) { store.activateBluetooth() }
                }
            }
        }
    }
}

private struct HarborInputMonitoringNotice: View {
    @ObservedObject var store: DeviceStore
    let palette: ThemePalette

    var body: some View {
        if store.needsReadAuthorization {
            let denied = store.inputMonitoringState == .denied
            let needsReset = store.readAuthorizationNeedsReset
            HarborFeatureNotice(symbol: "exclamationmark.shield", tint: .harborAmberText,
                                title: denied ? "输入监控授权被拒绝" : "2.4G 电量读取需要输入监控权限",
                                detail: needsReset
                                    ? "系统设置里已打开开关仍未生效？重置后重新请求一次授权。"
                                    : "仅用于读取 2.4G 接收器电量。") {
                if needsReset {
                    HarborNextStepButton(title: "重置并重新授权", palette: palette) { store.resetReadAuthorization() }
                } else if denied {
                    HarborNextStepButton(title: "打开输入监控设置", palette: palette) { store.authorizeRead() }
                } else {
                    Button("授权读取…") { store.authorizeRead() }
                        .buttonStyle(HarborGlassButtonStyle(height: 27))
                }
            }
        }
    }
}

private struct HarborMediaKeysNotice: View {
    @ObservedObject var store: DeviceStore
    let palette: ThemePalette
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        if store.needsShortcutAuthorization {
            HarborFeatureNotice(symbol: "keyboard", tint: .harborAmberText,
                                title: "媒体键需要辅助功能权限",
                                detail: "把亮度键与音量键转发给外接显示器。") {
                Button("授权快捷键…") { store.authorizeShortcut() }
                    .buttonStyle(HarborPrimaryButtonStyle(tint: palette.selectionFill(for: scheme), height: 27))
            }
        }
    }
}

// MARK: - Overview

struct HarborOverviewPage: View {
    @ObservedObject var store: DeviceStore
    @ObservedObject var appearance: AppearanceStore

    var body: some View {
        HarborScrollSurface {
            VStack(alignment: .leading, spacing: 17) {
                HarborPageHeader("概览", "所有设备，一个港湾") {
                    HarborRescanButton(store: store)
                    HarborRefreshButton(store: store)
                }
                HarborHeroCard(store: store, palette: appearance.palette)

                HarborSectionHeader("显示器", count: store.displays.count) {
                    HarborSectionActionButton(symbol: "arrow.clockwise",
                                              help: "重新读取显示器亮度与音量",
                                              rotates: true) { store.refreshDisplays() }
                }
                HarborMediaKeysNotice(store: store, palette: appearance.palette)
                if store.displays.isEmpty {
                    HarborEmptyState(symbol: "display", title: "暂无显示器",
                                     detail: "连接支持 DDC/CI 的外接显示器后会自动出现")
                } else {
                    ForEach(DeviceOrder.sorted(store.displays)) { device in
                        HarborDisplayCard(store: store, device: device, palette: appearance.palette)
                    }
                }

                HarborSectionHeader("2.4G 设备", count: store.wireless.count) {
                    HarborSectionActionButton(symbol: "arrow.clockwise",
                                              help: "重新读取 2.4G 设备电量",
                                              rotates: true) { store.refreshWireless() }
                    HarborLayoutSwitcher(appearance: appearance, palette: appearance.palette)
                }
                HarborInputMonitoringNotice(store: store, palette: appearance.palette)
                HarborDeviceCollection(store: store, devices: store.wireless,
                                       palette: appearance.palette, layout: appearance.layout)

                bluetoothSection
            }
            .padding(.horizontal, 26)
            .padding(.top, 18)
            .padding(.bottom, 28)
        }
        .scrollIndicators(.hidden)
    }

    @ViewBuilder
    private var bluetoothSection: some View {
        let feature = HarborBluetoothFeature.presentation(for: store.bluetoothScanState)
        if !store.bluetooth.isEmpty || feature.notice != nil {
            HarborSectionHeader("蓝牙设备", count: store.bluetooth.isEmpty ? nil : store.bluetooth.count) {
                HarborSectionActionButton(symbol: "arrow.clockwise",
                                          help: "重新读取蓝牙设备电量",
                                          rotates: true) { store.refreshBluetooth() }
                    .disabled(store.bluetoothScanState != .ready)
                    .opacity(store.bluetoothScanState == .ready ? 1 : 0.42)
            }
            HarborBluetoothNotice(store: store, palette: appearance.palette, feature: feature)
            if !store.bluetooth.isEmpty {
                HarborDeviceCollection(store: store, devices: store.bluetooth,
                                       palette: appearance.palette, layout: appearance.layout,
                                       showMapping: false)
            }
        }
    }
}

// MARK: - All devices

struct HarborDeviceGroupPage: View {
    @ObservedObject var store: DeviceStore
    @ObservedObject var appearance: AppearanceStore
    @ObservedObject var router: AppRouter
    @Environment(\.colorScheme) private var scheme

    private var groups: [DeviceGroup] { store.groups(for: appearance.grouping) }

    /// The selected group, or the first one when the CLI opened `--section devices`.
    private var current: DeviceGroup? {
        if let group = router.group {
            return groups.first { $0.key == group }
        }
        return groups.first
    }

    var body: some View {
        HarborScrollSurface {
            VStack(alignment: .leading, spacing: 17) {
                if let current {
                    HarborPageHeader(current.title, subtitle(current)) {
                        if !current.isDisplay {
                            HarborLayoutSwitcher(appearance: appearance, palette: appearance.palette)
                        }
                        HarborRescanButton(store: store)
                        HarborRefreshButton(store: store)
                    }
                    let devices = store.devices(in: current.key)
                    permissionNotices(for: current.key, devices: devices)

                    if current.isDisplay {
                        displays
                    } else {
                        HarborDeviceCollection(store: store,
                                               devices: devices,
                                               palette: appearance.palette,
                                               layout: appearance.layout,
                                               showMapping: !isBluetooth(current.key))
                    }
                } else {
                    HarborPageHeader("设备", "当前分组已经没有设备") {
                        HarborRescanButton(store: store)
                        HarborRefreshButton(store: store)
                    }
                    HarborEmptyState(symbol: "rectangle.stack.badge.minus",
                                     title: "分组已为空",
                                     detail: "设备断开或移除后，这个分组会自动隐藏；回到概览可以查看其他分组。")
                    Button("返回概览") {
                        router.section = .overview
                        router.group = nil
                    }
                        .buttonStyle(HarborPrimaryButtonStyle(tint: appearance.palette.selectionFill(for: scheme), height: 28))
                }
            }
            .padding(.horizontal, 26)
            .padding(.top, 18)
            .padding(.bottom, 28)
        }
        .scrollIndicators(.hidden)
    }

    @ViewBuilder
    private func permissionNotices(for key: DeviceGroupKey, devices: [UIDevice]) -> some View {
        let palette = appearance.palette
        switch key {
        case .wireless:
            HarborInputMonitoringNotice(store: store, palette: palette)
        case .bluetooth:
            HarborBluetoothNotice(store: store, palette: palette,
                                  feature: HarborBluetoothFeature.presentation(for: store.bluetoothScanState))
        case .display:
            HarborMediaKeysNotice(store: store, palette: palette)
        case .category:
            if devices.contains(where: {
                $0.wirelessReadIssue == .inputMonitoringRequired || $0.wirelessReadIssue == .inputMonitoringDenied
            }) {
                HarborInputMonitoringNotice(store: store, palette: palette)
            }
            if devices.contains(where: \.isBluetooth) {
                HarborBluetoothNotice(store: store, palette: palette,
                                      feature: HarborBluetoothFeature.presentation(for: store.bluetoothScanState))
            }
        }
    }

    @ViewBuilder
    private var displays: some View {
        ForEach(DeviceOrder.sorted(store.displays)) { device in
            HarborDisplayCard(store: store, device: device, palette: appearance.palette)
        }
        HarborDDCFootnote(palette: appearance.palette)
    }

    private func subtitle(_ group: DeviceGroup) -> String {
        if group.isDisplay { return "亮度与音量，直接写入显示器" }
        let devices = store.devices(in: group.key)
        let mapped = store.mappedCount(in: devices)
        switch group.key {
        case .wireless:
            return "\(group.count) 台 2.4G 设备 · \(mapped) 台映射到系统电量"
        case .bluetooth:
            return "\(group.count) 台蓝牙设备 · 只读电量"
        case .category:
            return "\(group.count) 台\(group.title) · \(mapped) 台映射到系统电量"
        case .display:
            return "亮度与音量，直接写入显示器"
        }
    }

    private func isBluetooth(_ key: DeviceGroupKey) -> Bool {
        if case .bluetooth = key { return true }
        return false
    }
}

/// One line instead of a paragraph: what to check, with the reasoning one click away.
/// DDC/CI advice only matters when a control is actually unavailable, and by then the
/// card itself says which control and why.
struct HarborDDCFootnote: View {
    let palette: ThemePalette

    var body: some View {
        HStack(spacing: 6) {
            Text("控制不可用？先在显示器 OSD 中开启 DDC/CI")
                .font(HarborType.caption)
                .foregroundStyle(HarborColor.secondary)
            HarborInfoButton(
                title: "关于 DDC/CI",
                message: "显示器需要在自身的 OSD 菜单中开启 DDC/CI 才能接受亮度与音量写入，并优先使用 HDMI、DisplayPort 或 USB-C 直连。\n\n写入失败或回读值与设定值不一致时，对应的滑块会自动停用，避免显示出与实际不符的数值。")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .frame(height: 34)
        .harborCard(radius: 12)
    }
}

// MARK: - Displays

struct HarborDisplaysPage: View {
    @ObservedObject var store: DeviceStore
    @ObservedObject var appearance: AppearanceStore

    var body: some View {
        HarborScrollSurface {
            VStack(alignment: .leading, spacing: 17) {
                HarborPageHeader("显示器", "亮度与音量，直接写入显示器") {
                    HarborRescanButton(store: store)
                    HarborRefreshButton(store: store)
                }
                HarborMediaKeysNotice(store: store, palette: appearance.palette)
                if store.displays.isEmpty {
                    HarborEmptyState(symbol: "display", title: "暂无显示器",
                                     detail: "连接支持 DDC/CI 的外接显示器后会自动出现")
                } else {
                    ForEach(DeviceOrder.sorted(store.displays)) { device in
                        HarborDisplayCard(store: store, device: device, palette: appearance.palette)
                    }
                }

                HarborDDCFootnote(palette: appearance.palette)
            }
            .padding(.horizontal, 26)
            .padding(.top, 18)
            .padding(.bottom, 28)
        }
        .scrollIndicators(.hidden)
    }
}