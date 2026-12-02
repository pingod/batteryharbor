import BatteryHarborCore
import Foundation
import IOKit.hid

/// Fixed, plausible sample data for README screenshots and UI previews.
/// It never touches HID, DDC, Bluetooth or user defaults.
@MainActor
enum DemoData {
    enum Scene: String {
        case full, firstUse = "first-use", noDevices = "no-devices", permissions
        case offlinePanel = "offline-panel", ddcPanel = "ddc-panel", partial
        /// A denied Input Monitoring grant that belongs to another signature — the state the
        /// reset suggestion exists for. Only reachable on a real Mac by re-signing the app.
        case staleRead = "stale-read"
    }

    private static let updated = Date()

    private static func battery(
        id: String, kind: UIDevice.Kind, name: String, category: String, status: String,
        percent: Int?, charging: Bool? = nil, full: Bool? = nil, mapped: Bool, selectable: Bool = true,
        connected: Bool = true, fresh: Bool = true, updated: Date? = nil,
        link: WirelessPeripheralLink? = nil, readIssue: WirelessReadIssue? = nil, runtime: DeviceRuntime? = nil
    ) -> UIDevice {
        UIDevice(id: id, kind: kind, name: name, category: category, status: status,
                 percent: percent, charging: charging, full: full, fresh: fresh, connected: connected,
                 mapped: mapped, selectable: selectable, updated: percent == nil ? nil : updated ?? self.updated,
                 brightness: nil, volume: nil, brightnessEnabled: false, volumeEnabled: false, scanning: false,
                 peripheralLink: kind == .wireless ? link ?? (fresh && connected ? .online : .unconfirmed) : nil,
                 wirelessReadingAvailability: kind == .wireless
                    ? (percent == nil ? .unavailable : (fresh && connected ? .current : .cached)) : nil,
                 wirelessReadIssue: readIssue, systemPublished: kind == .wireless && mapped && fresh && connected,
                 runtime: runtime)
    }

    private static var displays: [UIDevice] {
        [UIDevice(id: "display:demo-dell-s2725qs", kind: .display, name: "Dell S2725QS",
                  category: "Display", status: "DDC 已读取", percent: nil, charging: nil, full: nil,
                  fresh: true, connected: true, mapped: true, selectable: true, updated: updated,
                  brightness: 65, volume: 40, brightnessEnabled: true, volumeEnabled: true, scanning: false)]
    }

    private static let minutesAgo = { (m: Double) in Date().addingTimeInterval(-m * 60) }

    private static var wireless: [UIDevice] {
        [
            // Charge state known and charging.
            battery(id: "demo:046d:c547:1", kind: .wireless, name: "G304 X LIGHTSPEED",
                    category: "Mouse", status: "已映射到系统电量", percent: 87, charging: true, mapped: true),
            // Razer: vendor dongle reports no charge state → no chip shown (not "未充电").
            battery(id: "demo:1532:00c1:0", kind: .wireless, name: "Razer Viper V3 Pro",
                    category: "Mouse", status: "已读取，未选择映射", percent: 18, mapped: false,
                    runtime: .estimate(hours: 4)),
            // Full is a protocol state bit here.
            battery(id: "demo:3837:1015:0", kind: .wireless, name: "MCHOSE K87 V3",
                    category: "Keyboard", status: "已映射到系统电量", percent: 100, full: true, mapped: true),
            // Discharging, known.
            battery(id: "demo:3710:5406:0", kind: .wireless, name: "Pulsar X2 CrazyLight Mini",
                    category: "Mouse", status: "已读取，未选择映射", percent: 64, charging: false, mapped: false,
                    runtime: .estimate(hours: 32)),
            // Offline: receiver present, device asleep; stale sample two hours old.
            battery(id: "demo:046d:c548:2", kind: .wireless, name: "MX Master 3S",
                    category: "Mouse", status: "上次读取", percent: 42, charging: false,
                    mapped: false, connected: true, fresh: false, updated: minutesAgo(122), link: .offline),
        ]
    }

    private static var bluetooth: [UIDevice] {
        [battery(id: "bt:demo-keychron-k3-max", kind: .bluetooth, name: "Keychron K3 Max",
                 category: "Keyboard", status: "已连接 · 蓝牙电量", percent: 76, mapped: false, selectable: false)]
    }

    /// Four devices for UI thumbnails (settings previews). Decorative only.
    static var previewDevices: [UIDevice] {
        [
            battery(id: "preview:1", kind: .wireless, name: "G304 X LIGHTSPEED", category: "Mouse",
                    status: "已映射到系统电量", percent: 87, charging: true, mapped: true),
            battery(id: "preview:2", kind: .wireless, name: "MCHOSE K87 V3", category: "Keyboard",
                    status: "已映射到系统电量", percent: 100, full: true, mapped: true),
            battery(id: "preview:3", kind: .wireless, name: "Razer Viper V3 Pro", category: "Mouse",
                    status: "已读取", percent: 18, charging: false, mapped: false),
            battery(id: "preview:4", kind: .bluetooth, name: "Keychron K3 Max", category: "Keyboard",
                    status: "已连接 · 蓝牙电量", percent: 76, mapped: false, selectable: false),
        ]
    }

    private static func fixtureDisplay(_ name: String, state: DisplayControlAvailability.State,
                                       brightness: Double? = nil, volume: Double? = nil) -> UIDevice {
        let hasLevel = brightness != nil || volume != nil
        let hint = state == .noRoute ? "未找到唯一 DDC 通道 · 可尝试直连后刷新" : "未取得有效读数 · 检查 DDC/CI 后刷新"
        return UIDevice(id: "display:fixture:\(name)", kind: .display, name: name, category: "Display", status: "",
                        percent: nil, charging: nil, full: nil, fresh: true, connected: true, mapped: false,
                        selectable: true, updated: hasLevel ? updated : nil, brightness: brightness, volume: volume,
                        brightnessEnabled: brightness != nil, volumeEnabled: volume != nil, scanning: false,
                        ddcState: state,
                        brightnessHint: brightness == nil ? hint : nil,
                        volumeHint: volume == nil ? hint : nil)
    }

    static func apply(to store: DeviceStore, scene: Scene = .full) {
        store.needsReadAuthorization = false
        store.needsShortcutAuthorization = false
        store.bluetoothScanState = .ready
        store.inputAccess = Int(kIOHIDAccessTypeGranted.rawValue)
        store.mediaKeysAuthorized = true
        store.reportInterval = 3600
        store.autoStart = true
        store.autoStartNeedsApproval = false
        store.autoStartUnavailable = false
        store.panelScope = .all
        switch scene {
        case .full:
            store.displays = displays
            store.wireless = wireless
            store.bluetooth = bluetooth
            store.mediaKeysConfigured = true
        case .firstUse, .permissions:
            store.wireless = [battery(id: "demo:unknown", kind: .wireless, name: "2.4G 接收器", category: "Accessory",
                                      status: "未识别该接收器的电量协议", percent: nil, mapped: false, selectable: false,
                                      fresh: false, readIssue: .unsupportedProtocol)]
            store.displays = [fixtureDisplay("示例显示器", state: .both, brightness: 65, volume: 40)]
            store.bluetoothScanState = .denied
            store.mediaKeysAuthorized = false
            store.panelScope = scene == .permissions ? .online : .all
        case .noDevices:
            store.inputAccess = Int(kIOHIDAccessTypeUnknown.rawValue)
            store.bluetoothScanState = .notDetermined
            store.mediaKeysAuthorized = false
            store.autoStart = false
        case .offlinePanel:
            store.panelScope = .online
            store.wireless = [
                battery(id: "demo:offline-mouse", kind: .wireless, name: "示例无线鼠标", category: "Mouse",
                        status: "接收器不在位", percent: 76, mapped: false, connected: false, fresh: false, updated: minutesAgo(100)),
                battery(id: "demo:sleeping-keyboard", kind: .wireless, name: "示例无线键盘", category: "Keyboard",
                        status: "明确离线", percent: 55, mapped: false, fresh: false, updated: minutesAgo(122), link: .offline),
            ]
            store.bluetooth = [battery(id: "demo:headphones", kind: .bluetooth, name: "示例蓝牙耳机", category: "Headset",
                                       status: "蓝牙未连接", percent: 24, mapped: false, selectable: false,
                                       connected: false, fresh: false, updated: minutesAgo(180))]
        case .ddcPanel:
            store.panelScope = .online
            store.displays = [fixtureDisplay("示例显示器 A", state: .noRoute),
                              fixtureDisplay("示例显示器 B", state: .brightnessOnly, brightness: 65)]
            store.wireless = [battery(id: "demo:online-mouse", kind: .wireless, name: "示例无线鼠标", category: "Mouse",
                                      status: "已读取，未选择映射", percent: 76, mapped: false)]
        case .partial:
            store.panelScope = .online
            store.displays = [fixtureDisplay("示例显示器", state: .volumeOnly, volume: 34)]
            store.wireless = [
                battery(id: "demo:online-mouse", kind: .wireless, name: "示例无线鼠标", category: "Mouse",
                        status: "已读取", percent: 81, mapped: false),
                battery(id: "demo:silent-keyboard", kind: .wireless, name: "示例无线键盘", category: "Keyboard",
                        status: "未收到新读数", percent: 12, mapped: false, fresh: false,
                        updated: minutesAgo(32), readIssue: .noResponse),
            ]
        case .staleRead:
            // Denied, and the pane has already been tried: the banner and the settings row
            // must both offer the reset instead of pointing at that switch again.
            store.inputAccess = Int(kIOHIDAccessTypeDenied.rawValue)
            store.needsReadAuthorization = true
            store.readAuthorizationNeedsReset = true
            store.displays = displays
            store.mediaKeysConfigured = true
            store.wireless = [
                battery(id: "demo:046d:c548:3", kind: .wireless, name: "PRO X Wireless", category: "Mouse",
                        status: "需输入监控 · 上次读取 23:07", percent: 94, mapped: false, fresh: false,
                        updated: minutesAgo(720), readIssue: .inputMonitoringDenied),
            ]
        }
    }
}
