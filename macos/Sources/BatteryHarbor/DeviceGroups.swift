import Foundation

/// One entry in the device list of the sidebar. Connection mode uses the first three
/// cases; category mode groups 2.4G + Bluetooth devices by their category.
enum DeviceGroupKey: Hashable {
    case wireless
    case bluetooth
    case display
    case category(String)
}

/// A resolved sidebar entry: title, icon, count and a stable id.
struct DeviceGroup: Identifiable, Hashable {
    let key: DeviceGroupKey
    let title: String
    let symbol: String
    let count: Int

    var id: String {
        switch key {
        case .wireless: return "wireless"
        case .bluetooth: return "bluetooth"
        case .display: return "display"
        case .category(let category): return "category-\(category)"
        }
    }

    var isDisplay: Bool {
        if case .display = key { return true }
        return false
    }

    var category: String? {
        if case .category(let category) = key { return category }
        return nil
    }
}

enum DeviceCategoryCatalog {
    /// Tie-break order when two categories have the same number of devices.
    static let rank: [String] = [
        "Mouse", "Keyboard", "Headset", "Gamepad", "Trackpad",
        "Joystick", "Remote", "Speaker", "Camera", "Receiver", "Display",
    ]

    /// Headphones/Audio are the same accessory category for the sidebar, and the
    /// receiver's "System" pseudo-device belongs with the receiver.
    static func canonical(_ raw: String) -> String {
        switch raw {
        case "Headphones", "Audio": return "Headset"
        case "System": return "Receiver"
        default: return raw
        }
    }

    static func title(_ raw: String) -> String {
        switch canonical(raw) {
        case "Mouse": return "鼠标"
        case "Keyboard": return "键盘"
        case "Headset": return "耳机"
        case "Gamepad": return "手柄"
        case "Joystick": return "摇杆"
        case "Remote": return "遥控器"
        case "Trackpad": return "触控板"
        case "Speaker": return "音箱"
        case "Camera": return "摄像头"
        case "Receiver": return "接收器"
        case "Display": return "显示器"
        default: return raw
        }
    }

    static func symbol(_ raw: String) -> String {
        switch canonical(raw) {
        case "Mouse": return "computermouse"
        case "Keyboard": return "keyboard"
        case "Headset": return "headphones"
        case "Gamepad": return "gamecontroller"
        case "Joystick": return "arcade.stick.console"
        case "Remote": return "appletvremote.gen1"
        case "Trackpad": return "rectangle.and.hand.point.up.left"
        case "Speaker": return "hifispeaker"
        case "Camera": return "camera"
        case "Receiver": return "cable.connector"
        case "Display": return "display"
        default: return "cable.connector"
        }
    }

    static func order(_ raw: String) -> Int {
        rank.firstIndex(of: canonical(raw)) ?? rank.count
    }
}

extension DeviceStore {
    /// Sidebar groups in display order. Empty groups are never returned; category mode
    /// sorts by device count (desc) and uses the catalog order for ties.
    func groups(for grouping: DeviceGrouping) -> [DeviceGroup] {
        switch grouping {
        case .connection:
            var items: [DeviceGroup] = []
            if !wireless.isEmpty {
                items.append(DeviceGroup(key: .wireless, title: "2.4G 设备",
                                         symbol: "dot.radiowaves.left.and.right",
                                         count: wireless.count))
            }
            if !bluetooth.isEmpty {
                items.append(DeviceGroup(key: .bluetooth, title: "蓝牙设备",
                                         symbol: "bluetooth", count: bluetooth.count))
            }
            if !displays.isEmpty {
                items.append(DeviceGroup(key: .display, title: "显示器",
                                         symbol: "display", count: displays.count))
            }
            return items

        case .category:
            var buckets: [String: [UIDevice]] = [:]
            for device in wireless + bluetooth {
                buckets[DeviceCategoryCatalog.canonical(device.category), default: []].append(device)
            }
            var items = buckets.map { category, devices in
                DeviceGroup(key: .category(category),
                            title: DeviceCategoryCatalog.title(category),
                            symbol: DeviceCategoryCatalog.symbol(category),
                            count: devices.count)
            }
            if !displays.isEmpty {
                items.append(DeviceGroup(key: .display, title: "显示器",
                                         symbol: "display", count: displays.count))
            }
            return items.sorted { lhs, rhs in
                if lhs.count != rhs.count { return lhs.count > rhs.count }
                let lhsRank = lhs.category.map(DeviceCategoryCatalog.order)
                    ?? DeviceCategoryCatalog.rank.count
                let rhsRank = rhs.category.map(DeviceCategoryCatalog.order)
                    ?? DeviceCategoryCatalog.rank.count
                return lhsRank < rhsRank
            }
        }
    }

    func devices(in key: DeviceGroupKey) -> [UIDevice] {
        switch key {
        case .wireless: return wireless
        case .bluetooth: return bluetooth
        case .display: return displays
        case .category(let category):
            return (wireless + bluetooth).filter {
                DeviceCategoryCatalog.canonical($0.category) == category
            }
        }
    }

    func mappedCount(in devices: [UIDevice]) -> Int {
        devices.filter(\.systemPublished).count
    }
}