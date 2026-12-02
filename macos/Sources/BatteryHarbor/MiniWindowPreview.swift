import AppKit
import SwiftUI
import BatteryHarborCore

/// A miniature of the real main window, drawn at its own proportions rather than a
/// scaled screenshot: at thumbnail size a scaled 1000×800 page turns into grey mush,
/// while this keeps the sidebar, the device rows and the accent readable.
///
/// It is a preview, not a control: everything is decorative and hidden from VoiceOver.
struct HarborMiniWindow: View {
    let palette: ThemePalette
    var scheme: ColorScheme = .light
    var layout: DeviceLayout = .list
    var devices: [UIDevice] = []
    var wash: BackgroundWash?
    var image: NSImage?
    var dim: Double = 0.30
    var blur: Double = 0
    /// Tone of the backdrop, measured by the store for a photo and declared for a wash.
    var tone: BackdropTone = .light
    var width: CGFloat = 392
    var height: CGFloat = 248

    private var accent: Color { palette.accent }
    private var onPhoto: Bool { image != nil || wash != nil }
    private var lightInk: Bool { onPhoto && tone == .dark }
    private var ink: Color {
        if lightInk { return .white }
        return scheme == .dark && !onPhoto ? .white : Color(hex: 0x121212)
    }
    private var canvas: Color { scheme == .dark ? Color(hex: 0x121214) : Color(hex: 0xF4F5F7) }
    private var surface: Color { scheme == .dark ? Color(hex: 0x26262B) : .white }
    private var sidebarInk: Color { onPhoto ? ink : (scheme == .dark ? .white : ink) }
    /// Text that sits inside a row or card follows the app appearance, exactly like the real
    /// cards; only the page chrome follows the wallpaper's tone.
    private var contentInk: Color { scheme == .dark ? .white : Color(hex: 0x121212) }
    private var rowFill: Color {
        (scheme == .dark ? Color(hex: 0x26262B) : Color.white).opacity(0.88)
    }
    private var sidebarSub: Color { sidebarInk.opacity(0.62) }
    private var sidebarWidth: CGFloat { (width * 0.26).rounded() }

    /// Real devices when the store has them, otherwise a plausible sample so the preview
    /// is never empty on a fresh install.
    private var sampleDevices: [UIDevice] {
        // Displays have no battery: a preview of the battery rows should not start with
        // a row whose percentage is a dash.
        let batteryDevices = devices.filter { $0.percent != nil }
        if !batteryDevices.isEmpty { return Array(batteryDevices.prefix(6)) }
        return Array(DemoData.previewDevices.prefix(6))
    }

    var body: some View {
        HStack(spacing: 0) {
            sidebar
            content
        }
        .frame(width: width, height: height)
        .background { backdrop }
        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous)
            .strokeBorder(.white.opacity(scheme == .dark ? 0.16 : 0.75), lineWidth: 1))
        .shadow(color: .black.opacity(0.14), radius: 10, y: 5)
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var backdrop: some View {
        ZStack {
            canvas
            if let image {
                Image(nsImage: image).resizable().scaledToFill()
                    .frame(width: width, height: height).clipped()
                    .blur(radius: blur)
                    .overlay(Color.black.opacity(dim))
            } else if let wash {
                HarborWashArtwork(wash: wash, detailed: false)
            } else {
                RadialGradient(colors: [accent.opacity(scheme == .dark ? 0.20 : 0.15), .clear],
                               center: .topLeading, startRadius: 6, endRadius: width * 1.1)
                RadialGradient(colors: [Color(hex: 0x1BB4CE).opacity(0.10), .clear],
                               center: .topTrailing, startRadius: 4, endRadius: width * 0.9)
            }
        }
    }

    // MARK: sidebar

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 4) {
                Circle().fill(Color(hex: 0xFF5F57)).frame(width: 5.5, height: 5.5)
                Circle().fill(Color(hex: 0xFEBC2E)).frame(width: 5.5, height: 5.5)
                Circle().fill(Color(hex: 0x28C840)).frame(width: 5.5, height: 5.5)
                Spacer(minLength: 0)
            }
            .padding(.top, 8)
            .padding(.leading, 8)
            .padding(.bottom, 7)

            HStack(spacing: 5) {
                RoundedRectangle(cornerRadius: 4.5, style: .continuous)
                    .fill(scheme == .dark ? Color(hex: 0x0B1220) : Color(hex: 0x111318))
                    .frame(width: 16, height: 16)
                    .overlay(Image(systemName: "battery.75percent")
                        .font(.system(size: 7.5, weight: .bold))
                        .foregroundStyle(Color(hex: 0x9DBBFF)))
                VStack(alignment: .leading, spacing: 0) {
                    Text("BatteryHarbor")
                        .font(.system(size: 7, weight: .bold))
                        .lineLimit(1).minimumScaleFactor(0.8)
                        .foregroundStyle(sidebarInk)
                    Text("ONE HARBOR")
                        .font(.system(size: 4.5, weight: .semibold)).tracking(0.4)
                        .foregroundStyle(sidebarSub)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 7)

            sectionLabel("工作台").padding(.top, 11)
            navRow("square.grid.2x2", "概览", selected: false)
            navRow("dot.radiowaves.left.and.right", "2.4G 设备", count: 5, selected: false)
            navRow("bluetooth", "蓝牙设备", count: 1, selected: false)
            navRow("display", "显示器", count: 1, selected: false)

            sectionLabel("偏好").padding(.top, 9)
            navRow("paintpalette", "外观与主题", selected: true)
            navRow("gearshape", "通用设置", selected: false)

            Spacer(minLength: 0)
        }
        .frame(width: sidebarWidth)
        .background {
            if onPhoto {
                // Same rule as the real sidebar: a tinted sheet over the backdrop, chosen by
                // the measured tone, never a material (which would sample the desktop).
                ZStack {
                    Rectangle().fill(tone == .dark ? Color.black.opacity(0.42)
                                                   : Color.white.opacity(0.55))
                    LinearGradient(colors: [.white.opacity(tone == .dark ? 0.10 : 0.22), .clear],
                                   startPoint: .topLeading, endPoint: .bottomTrailing)
                }
            } else {
                Rectangle().fill(scheme == .dark ? Color.white.opacity(0.05) : Color.white.opacity(0.55))
            }
        }
        .overlay(alignment: .trailing) {
            Rectangle().fill(ink.opacity(0.07)).frame(width: 0.5)
        }
    }

    private func sectionLabel(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 5, weight: .semibold)).tracking(0.4)
            .foregroundStyle(sidebarSub)
            .padding(.leading, 9)
            .padding(.bottom, 3)
    }

    private func navRow(_ symbol: String, _ title: String, count: Int? = nil, selected: Bool) -> some View {
        HStack(spacing: 5) {
            Group {
                if symbol == "bluetooth" {
                    BluetoothRune()
                        .stroke(selected ? Color.white : sidebarSub,
                                style: StrokeStyle(lineWidth: 1.2, lineCap: .round, lineJoin: .round))
                        .frame(width: 6.5, height: 9.5)
                } else {
                    Image(systemName: symbol).font(.system(size: 7, weight: .medium))
                }
            }
            .frame(width: 11, alignment: .center)
            Text(title).font(.system(size: 7, weight: selected ? .semibold : .medium)).lineLimit(1)
            Spacer(minLength: 0)
            if let count {
                Text("\(count)")
                    .font(.system(size: 5.8, weight: .semibold).monospacedDigit())
                    .foregroundStyle(selected ? .white.opacity(0.82) : sidebarSub)
            }
        }
        .foregroundStyle(selected ? .white : sidebarSub)
        .padding(.horizontal, 5)
        .frame(height: 17)
        .background {
            if selected {
                RoundedRectangle(cornerRadius: 4.5, style: .continuous)
                    .fill(accent)
                    .shadow(color: accent.opacity(0.35), radius: 3.5, y: 1.5)
            }
        }
        .padding(.horizontal, 4)
        .padding(.vertical, 0.8)
    }

    // MARK: content

    private var content: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text("外观与主题").font(.system(size: 11, weight: .bold)).foregroundStyle(ink)
            HStack(spacing: 5) {
                swatchDot(accent, selected: true)
                swatchDot(Color(hex: 0x1BB4CE), selected: false)
                swatchDot(Color(hex: 0xE34798), selected: false)
                swatchDot(Color(hex: 0x8554F6), selected: false)
                Spacer(minLength: 0)
            }
            if layout == .list {
                VStack(spacing: 4) {
                    ForEach(sampleDevices) { device in
                        miniListRow(device)
                    }
                }
            } else {
                HStack(spacing: 5) {
                    ForEach(sampleDevices.prefix(2)) { device in
                        miniCard(device)
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 9)
        .padding(.top, 15)
        .padding(.bottom, 8)
    }

    private func swatchDot(_ color: Color, selected: Bool) -> some View {
        Circle()
            .fill(color)
            .frame(width: 9, height: 9)
            .padding(1.5)
            .overlay(Circle().strokeBorder(color.opacity(selected ? 0.5 : 0), lineWidth: 1))
    }

    private func miniListRow(_ device: UIDevice) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 4, style: .continuous)
                .fill(accent.opacity(0.14))
                .frame(width: 16, height: 16)
                .overlay(DeviceGlyph(device: device, size: 9, tint: accent))
            VStack(alignment: .leading, spacing: 2.5) {
                Text(device.name)
                    .font(.system(size: 6.6, weight: .medium))
                    .foregroundStyle(contentInk)
                    .lineLimit(1)
                HarborMiniBar(percent: device.percent ?? 0,
                              color: HarborColor.battery(percent: device.percent),
                              width: 56, height: 2)
            }
            Spacer(minLength: 0)
            Text(device.percent.map { "\($0)%" } ?? "—")
                .font(.system(size: 7.4, weight: .bold).monospacedDigit())
                .foregroundStyle(HarborColor.battery(percent: device.percent))
        }
        .padding(.horizontal, 6)
        .frame(height: 25)
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous)
            .fill(rowFill))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous)
            .strokeBorder(ink.opacity(0.05), lineWidth: 0.5))
    }

    private func miniCard(_ device: UIDevice) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            RoundedRectangle(cornerRadius: 4, style: .continuous)
                .fill(accent.opacity(0.14))
                .frame(width: 17, height: 17)
                .overlay(DeviceGlyph(device: device, size: 10, tint: accent))
            Text(device.name).font(.system(size: 6.6, weight: .medium)).foregroundStyle(contentInk).lineLimit(1)
            Text(device.percent.map { "\($0)%" } ?? "—")
                .font(.system(size: 10, weight: .bold).monospacedDigit())
                .foregroundStyle(HarborColor.battery(percent: device.percent))
            HarborMiniBar(percent: device.percent ?? 0,
                          color: HarborColor.battery(percent: device.percent),
                          width: 50, height: 2)
        }
        .padding(6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous)
            .fill(rowFill))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous)
            .strokeBorder(ink.opacity(0.05), lineWidth: 0.5))
    }
}

struct HarborMiniBar: View {
    let percent: Int
    var color: Color
    var width: CGFloat
    var height: CGFloat = 4

    var body: some View {
        ZStack(alignment: .leading) {
            Capsule().fill(HarborColor.ink.opacity(0.10))
            Capsule()
                .fill(LinearGradient(colors: [color.opacity(0.7), color],
                                     startPoint: .leading, endPoint: .trailing))
                .frame(width: max(height, width * CGFloat(min(max(percent, 0), 100)) / 100))
        }
        .frame(width: width, height: height)
    }
}
