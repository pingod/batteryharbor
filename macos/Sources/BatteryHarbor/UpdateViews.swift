import SwiftUI
import AppKit
import BatteryHarborCore

// MARK: - Update dialog (main window)

struct UpdateDialogView: View {
    @ObservedObject var updates: UpdateStore
    var palette: ThemePalette = ThemePreset.harbor.palette
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            content
            Spacer(minLength: 16)
            Divider().overlay(HarborColor.hairline)
            footer.padding(.top, 14)
        }
        .padding(22)
        .frame(width: 492, height: 360)
        .background {
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .fill(HarborColor.surface)
                .overlay {
                    RoundedRectangle(cornerRadius: 20, style: .continuous)
                        .fill(LinearGradient(colors: [palette.accent.opacity(0.045), .clear],
                                             startPoint: .topLeading, endPoint: .center))
                }
        }
        .overlay {
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .strokeBorder(HarborColor.hairline, lineWidth: 1)
        }
        .shadow(color: .black.opacity(0.24), radius: 34, y: 18)
        .accessibilityElement(children: .contain)
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 14) {
            ZStack(alignment: .bottomTrailing) {
                HarborAppMark(size: 56)
                if case .ready = updates.phase {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 18, weight: .bold))
                        .foregroundStyle(.white, Color.harborGreen)
                        .background(Circle().fill(.white).frame(width: 20, height: 20))
                        .offset(x: 3, y: 3)
                }
            }
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) {
                    Text(title)
                        .font(.system(size: 17, weight: .bold))
                        .foregroundStyle(HarborColor.ink)
                    if case .ready = updates.phase {
                        HarborStatusChip(text: "已验证", tint: .harborGreen, symbol: "checkmark.shield.fill")
                    }
                }
                Text(subtitle)
                    .font(.system(size: 11.5))
                    .foregroundStyle(HarborColor.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            Button {
                updates.dismissPrompt()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(HarborColor.tertiary)
                    .frame(width: 22, height: 22)
                    .background(Circle().fill(HarborColor.ink.opacity(0.05)))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("关闭更新提示")
            .disabled(isInstalling)
            .opacity(isInstalling ? 0.4 : 1)
        }
    }

    @ViewBuilder
    private var content: some View {
        switch updates.phase {
        case .checking:
            checkingContent
        case .upToDate:
            upToDateContent
        case .available:
            availableContent
        case .downloading:
            downloadingContent
        case .verifying:
            verifyingContent
        case .ready:
            readyContent
        case .installing:
            installingContent
        case .failed(let message):
            failedContent(message)
        case .idle:
            checkingContent
        }
    }

    private var checkingContent: some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Text("正在检查更新…")
                .font(.system(size: 12))
                .foregroundStyle(HarborColor.secondary)
        }
        .padding(.top, 18)
    }

    private var upToDateContent: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 9) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Color.harborGreen)
                Text("当前已是最新版本")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(HarborColor.ink)
            }
            Text("当前版本 \(updates.currentVersion) (\(updates.currentBuild))")
                .font(.system(size: 11.5).monospacedDigit())
                .foregroundStyle(HarborColor.secondary)
        }
        .padding(.top, 18)
    }

    private var availableContent: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("本次更新").font(HarborType.caption).foregroundStyle(HarborColor.tertiary)
            if let notes = updates.manifest?.notes, !notes.highlights.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(Array(notes.highlights.enumerated()), id: \.offset) { _, item in
                        HStack(alignment: .top, spacing: 9) {
                            Image(systemName: "sparkles")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(palette.accent)
                                .frame(width: 18, height: 18)
                                .background(RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .fill(palette.accent.opacity(0.10)))
                            Text(item)
                                .font(.system(size: 12))
                                .foregroundStyle(HarborColor.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 0)
                        }
                    }
                }
            } else {
                Text(updates.manifest?.notes?.title ?? "此版本包含稳定性改进与修复。")
                    .font(.system(size: 12))
                    .foregroundStyle(HarborColor.secondary)
            }
            HStack(spacing: 12) {
                if updates.manifest?.notes?.url != nil {
                    Button("查看完整更新日志") { updates.openReleaseNotes() }
                        .buttonStyle(.plain)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(palette.textColor(for: scheme))
                }
                Button("跳过此版本") { updates.skipCurrentVersion() }
                    .buttonStyle(.plain)
                    .font(.system(size: 11))
                    .foregroundStyle(HarborColor.tertiary)
            }
        }
        .padding(.top, 18)
    }

    private var downloadingContent: some View {
        VStack(alignment: .leading, spacing: 12) {
            UpdateProgressBar(progress: updates.progress, tint: palette.accent)
            HStack {
                Text("\(updates.formatBytes(updates.receivedBytes)) / \(updates.formatBytes(updates.expectedBytes))")
                    .font(.system(size: 11, weight: .medium).monospacedDigit())
                    .foregroundStyle(HarborColor.secondary)
                Spacer()
                Text("\(Int(updates.progress * 100))%")
                    .font(.system(size: 11, weight: .semibold).monospacedDigit())
                    .foregroundStyle(palette.textColor(for: scheme))
            }
            Text("下载完成后会自动验证签名并安装，BatteryHarbor 将重新启动。")
                .font(.system(size: 11))
                .foregroundStyle(HarborColor.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.top, 18)
    }

    private var verifyingContent: some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Text("正在校验更新包签名与版本信息…")
                .font(.system(size: 12))
                .foregroundStyle(HarborColor.secondary)
        }
        .padding(.top, 18)
    }

    private var readyContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            UpdateStepRow(current: .restart)
            HStack(spacing: 10) {
                ZStack {
                    Circle().strokeBorder(HarborColor.ink.opacity(0.08), lineWidth: 3)
                    Circle()
                        .trim(from: 0, to: updates.countdown == nil ? 1 : 0.82)
                        .stroke(palette.accent, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                    Text(updates.countdown.map(String.init) ?? "✓")
                        .font(.system(size: 15, weight: .bold).monospacedDigit())
                        .foregroundStyle(HarborColor.ink)
                }
                .frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(updates.countdown == nil ? "更新已准备好" : "将在 \(updates.countdown ?? 5) 秒后重新启动完成安装")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(HarborColor.ink)
                    Text("更新已通过 Ed25519 签名与代码签名校验，输入监控授权会保留。")
                        .font(.system(size: 10.5))
                        .foregroundStyle(HarborColor.tertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.top, 16)
    }

    private var installingContent: some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Text("正在安装更新，应用即将重新启动…")
                .font(.system(size: 12))
                .foregroundStyle(HarborColor.secondary)
        }
        .padding(.top, 18)
    }

    private func failedContent(_ message: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(Color.harborAmberText)
                Text("更新没有完成")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(HarborColor.ink)
            }
            Text(message)
                .font(.system(size: 11.5))
                .foregroundStyle(HarborColor.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.top, 18)
    }

    private var title: String {
        switch updates.phase {
        case .available: return "有新版本可用"
        case .downloading: return "正在下载更新"
        case .verifying: return "正在验证更新"
        case .ready: return "更新已准备好"
        case .installing: return "正在安装更新"
        case .upToDate: return "已是最新版本"
        case .failed: return "更新失败"
        case .checking, .idle: return "正在检查更新"
        }
    }

    private var subtitle: String {
        if let manifest = updates.manifest {
            let date = manifest.publishedAt?.prefix(10) ?? ""
            let size = manifest.download.map { updates.formatBytes($0.size) } ?? ""
            return "BatteryHarbor \(manifest.version)\(date.isEmpty ? "" : " · \(date)")\(size.isEmpty ? "" : " · \(size)")"
        }
        return "当前 \(updates.currentVersion) (\(updates.currentBuild))"
    }

    private var isInstalling: Bool {
        if case .installing = updates.phase { return true }
        return false
    }

    private var footer: some View {
        HStack(spacing: 8) {
            Image(systemName: footerSymbol)
                .font(.system(size: 11))
                .foregroundStyle(footerTint)
            Text(footerText)
                .font(.system(size: 10.5))
                .foregroundStyle(HarborColor.tertiary)
            Spacer()
            footerButtons
        }
    }

    private var footerSymbol: String {
        switch updates.phase {
        case .ready: return "checkmark.seal"
        case .downloading, .verifying: return "arrow.down.circle"
        case .failed: return "arrow.clockwise"
        default: return "checkmark.seal"
        }
    }

    private var footerTint: Color {
        if case .failed = updates.phase { return .harborAmberText }
        if case .ready = updates.phase { return .harborGreen }
        return .harborGreen
    }

    private var footerText: String {
        switch updates.phase {
        case .ready: return "自动更新已开启"
        case .downloading, .verifying: return "可关闭此窗口，下载会在后台继续"
        case .failed: return "更新失败不会影响当前版本"
        default: return "自动更新已开启"
        }
    }

    @ViewBuilder
    private var footerButtons: some View {
        switch updates.phase {
        case .available:
            Button("稍后提醒") { updates.dismissPrompt() }
                .buttonStyle(HarborGlassButtonStyle(height: 30))
            Button("下载并安装") { updates.beginDownload() }
                .buttonStyle(HarborPrimaryButtonStyle(tint: palette.selectionFill(for: scheme), height: 30))
        case .downloading:
            Button("取消下载") { updates.cancelDownload() }
                .buttonStyle(HarborGlassButtonStyle(height: 30))
            Button("后台继续") { updates.dismissPrompt() }
                .buttonStyle(HarborPrimaryButtonStyle(tint: palette.selectionFill(for: scheme), height: 30))
        case .verifying:
            Button("后台继续") { updates.dismissPrompt() }
                .buttonStyle(HarborPrimaryButtonStyle(tint: palette.selectionFill(for: scheme), height: 30))
        case .ready:
            Button("稍后重启") { updates.postponeRestart(); updates.dismissPrompt() }
                .buttonStyle(HarborGlassButtonStyle(height: 30))
            Button("立即重启") { updates.installNow() }
                .buttonStyle(HarborPrimaryButtonStyle(tint: palette.selectionFill(for: scheme), height: 30))
        case .upToDate:
            Button("完成") { updates.dismissPrompt() }
                .buttonStyle(HarborGlassButtonStyle(height: 30))
        case .failed:
            Button("稍后") { updates.dismissPrompt() }
                .buttonStyle(HarborGlassButtonStyle(height: 30))
            Button("重试") { updates.retry() }
                .buttonStyle(HarborPrimaryButtonStyle(tint: palette.selectionFill(for: scheme), height: 30))
        default:
            EmptyView()
        }
    }
}

private struct UpdateProgressBar: View {
    var progress: Double
    var tint: Color

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(HarborColor.ink.opacity(0.08))
                Capsule()
                    .fill(LinearGradient(colors: [tint.opacity(0.62), tint],
                                         startPoint: .leading, endPoint: .trailing))
                    .frame(width: max(8, geo.size.width * min(max(progress, 0), 1)))
            }
        }
        .frame(height: 8)
        .accessibilityValue("\(Int(progress * 100))%")
    }
}

private struct UpdateStepRow: View {
    enum Step: Int, CaseIterable {
        case download, verify, install, restart
        var title: String {
            switch self {
            case .download: return "下载"
            case .verify: return "验证"
            case .install: return "安装"
            case .restart: return "重启"
            }
        }
    }

    var current: Step

    var body: some View {
        HStack(spacing: 0) {
            ForEach(Step.allCases, id: \.rawValue) { step in
                let done = step.rawValue < current.rawValue
                let active = step == current
                HStack(spacing: 6) {
                    ZStack {
                        Circle()
                            .fill(done || active ? Color.harborGreen : HarborColor.ink.opacity(0.08))
                            .frame(width: 18, height: 18)
                        if done {
                            Image(systemName: "checkmark")
                                .font(.system(size: 8, weight: .bold))
                                .foregroundStyle(.white)
                        } else if active {
                            Circle().fill(.white).frame(width: 5, height: 5)
                        } else {
                            Text("\(step.rawValue + 1)")
                                .font(.system(size: 8, weight: .bold).monospacedDigit())
                                .foregroundStyle(HarborColor.tertiary)
                        }
                    }
                    Text(step.title)
                        .font(.system(size: 10.5, weight: active ? .semibold : .regular))
                        .foregroundStyle(active ? HarborColor.ink : HarborColor.tertiary)
                }
                if step != .restart {
                    Rectangle()
                        .fill(done ? Color.harborGreen.opacity(0.45) : HarborColor.hairline)
                        .frame(height: 1)
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, 7)
                }
            }
        }
    }
}

// MARK: - Update strip in menu bar panel

struct UpdatePanelStrip: View {
    @ObservedObject var updates: UpdateStore
    let palette: ThemePalette
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 10) {
            Button {
                updates.panelPrimaryAction()
            } label: {
                ring
            }
            .buttonStyle(.plain)
            .accessibilityLabel(ringAccessibilityLabel)

            VStack(alignment: .leading, spacing: 1) {
                Text(panelTitle)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(panelTitleColor)
                Text(panelSubtitle)
                    .font(.system(size: 9.5).monospacedDigit())
                    .foregroundStyle(HarborColor.tertiary)
            }
            Spacer(minLength: 8)
            Button(panelActionTitle) {
                panelAction()
            }
            .buttonStyle(.plain)
            .font(.system(size: 10.5, weight: .semibold))
            .foregroundStyle(palette.textColor(for: scheme))
        }
        .padding(.horizontal, 14)
        .frame(height: 54)
        .background(palette.accent.opacity(0.045))
        .accessibilityElement(children: .contain)
    }

    private var ring: some View {
        ZStack {
            Circle()
                .strokeBorder(palette.accent.opacity(0.55),
                              style: StrokeStyle(lineWidth: 1.3, dash: [3.2, 3.2]))
            switch updates.phase {
            case .downloading, .verifying:
                Circle()
                    .trim(from: 0, to: updates.phase == .verifying ? 1 : updates.progress)
                    .stroke(palette.accent, style: StrokeStyle(lineWidth: 2.4, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .padding(1.5)
                Text(updates.phase == .verifying ? "✓" : "\(Int(updates.progress * 100))%")
                    .font(.system(size: 7.5, weight: .bold).monospacedDigit())
                    .foregroundStyle(palette.textColor(for: scheme))
            case .ready:
                Circle().fill(Color.harborGreen.opacity(0.12))
                Image(systemName: "checkmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(Color.harborGreen)
            default:
                Image(systemName: "arrow.up")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(palette.textColor(for: scheme))
            }
        }
        .frame(width: 30, height: 30)
    }

    private var panelTitle: String {
        switch updates.phase {
        case .downloading: return "正在下载 \(updates.manifest?.version ?? "")…"
        case .verifying: return "正在验证更新…"
        case .ready: return "更新已就绪"
        case .installing: return "正在安装更新…"
        default: return "\(updates.manifest?.version ?? "") 可用"
        }
    }

    private var panelSubtitle: String {
        switch updates.phase {
        case .downloading:
            return "\(updates.formatBytes(updates.receivedBytes)) / \(updates.formatBytes(updates.expectedBytes))"
        case .verifying: return "签名与版本校验中"
        case .ready: return "点击圆圈重启并完成安装"
        case .installing: return "应用即将重新启动"
        default: return "点击虚线圆圈自动下载"
        }
    }

    private var panelTitleColor: Color {
        if case .ready = updates.phase { return .harborGreen }
        return HarborColor.ink
    }

    private var panelActionTitle: String {
        switch updates.phase {
        case .available: return "升级"
        case .downloading: return "取消"
        case .ready: return "重启"
        default: return ""
        }
    }

    private func panelAction() {
        switch updates.phase {
        case .available: updates.beginDownload()
        case .downloading: updates.cancelDownload()
        case .ready: updates.installNow()
        default: break
        }
    }

    private var ringAccessibilityLabel: String {
        switch updates.phase {
        case .available: return "下载更新 \(updates.manifest?.version ?? "")"
        case .ready: return "重启并完成更新"
        default: return "更新进度"
        }
    }
}
