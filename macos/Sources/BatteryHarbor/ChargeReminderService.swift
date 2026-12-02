import Foundation
import UserNotifications
import BatteryHarborCore

/// Owns the macOS notification permission, the persisted reminder state, and the actual
/// `UNUserNotificationCenter` requests. Kept out of `DeviceStore` on purpose: headless
/// commands and preview snapshots create a `DeviceStore` without an App bundle, and
/// `UNUserNotificationCenter.current()` is only valid inside a properly signed `.app`.
@MainActor
final class ChargeReminderService: NSObject, ObservableObject {
    private static let categoryIdentifier = "batteryharbor.charge-reminder"
    private static let notificationIdentifierPrefix = "batteryharbor.charge-reminder."

    @Published private(set) var permission: SystemNotificationPermission = .unknown
    @Published private(set) var lastError: String?

    /// Called after the system permission changes, so `DeviceStore` can keep its published
    /// UI state in sync without the service knowing about SwiftUI.
    var onPermissionChange: ((SystemNotificationPermission) -> Void)?
    /// Called when the user clicks a notification. `AppDelegate` supplies the window router.
    var onOpen: (() -> Void)?

    private let center = UNUserNotificationCenter.current()
    private let defaults: UserDefaults
    private var state: ChargeReminderState
    private var configured = false

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        if let data = defaults.data(forKey: Preferences.chargeReminderStateKey),
           let saved = try? JSONDecoder().decode(ChargeReminderState.self, from: data) {
            state = saved
        } else {
            state = ChargeReminderState()
        }
        super.init()
    }

    /// Must be called once from `applicationDidFinishLaunching`, before any notification is
    /// scheduled. Assigning the delegate early also makes a notification click that cold-
    /// launches the app reach `didReceive`.
    func configure() {
        guard !configured else { return }
        configured = true
        center.delegate = self
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Self.categoryIdentifier,
                                   actions: [],
                                   intentIdentifiers: [],
                                   options: [])
        ])
    }

    @discardableResult
    func refreshPermission() async -> SystemNotificationPermission {
        let settings = await center.notificationSettings()
        let mapped = Self.map(settings.authorizationStatus)
        updatePermission(mapped)
        return mapped
    }

    /// First call shows the system prompt when the user has never decided; later calls only
    /// read the stored setting. A denial cannot be re-prompted, so the settings UI offers
    /// the system-settings route instead.
    @discardableResult
    func requestAuthorizationIfNeeded() async -> SystemNotificationPermission {
        let current = await refreshPermission()
        guard current == .notDetermined else { return current }
        do {
            _ = try await center.requestAuthorization(options: [.alert, .sound])
        } catch {
            lastError = error.localizedDescription
        }
        return await refreshPermission()
    }

    func sendTestNotification() async {
        let current = await refreshPermission()
        guard current == .authorized || current == .provisional else { return }
        let content = UNMutableNotificationContent()
        content.title = "BatteryHarbor 通知测试"
        content.body = "如果你看到这条消息，说明系统通知已经开启。"
        content.sound = .default
        content.threadIdentifier = Self.categoryIdentifier
        content.categoryIdentifier = Self.categoryIdentifier
        let request = UNNotificationRequest(identifier: "batteryharbor.notification-test",
                                            content: content,
                                            trigger: nil)
        do {
            try await center.add(request)
        } catch {
            lastError = error.localizedDescription
        }
    }

    /// Called from `DeviceStore.reload()` at 1 Hz. It is deliberately cheap when the
    /// feature is off or unauthorized; actual hardware polling stays in `BatteryEngine`.
    func evaluate(devices: [UIDevice], threshold: Int) {
        guard Preferences.systemNotificationsEnabled,
              permission == .authorized || permission == .provisional else { return }
        let candidates = devices.compactMap(\.chargeReminderDevice)
        let before = state
        let due = ChargeReminderPolicy.evaluate(devices: candidates, threshold: threshold,
                                                state: &state)
        if state != before { saveState() }
        guard !due.isEmpty else { return }
        deliver(due, threshold: threshold)
    }

    func forget(deviceID: String) {
        if state.records.removeValue(forKey: deviceID) != nil {
            saveState()
        }
        let identifier = Self.notificationIdentifierPrefix + deviceID
        center.removeDeliveredNotifications(withIdentifiers: [identifier])
        center.removePendingNotificationRequests(withIdentifiers: [identifier])
    }

    private func deliver(_ devices: [ChargeReminderDevice], threshold: Int) {
        for device in devices {
            let content = UNMutableNotificationContent()
            content.title = "\(device.name) 电量偏低"
            var body = "电量 \(device.approximate ? "≈" : "")\(device.percent)%，低于 \(threshold)% 提醒阈值"
            if let detail = device.detail, !detail.isEmpty {
                body += " · \(detail)"
            }
            content.body = body
            content.sound = .default
            content.threadIdentifier = Self.categoryIdentifier
            content.categoryIdentifier = Self.categoryIdentifier
            content.userInfo = ["deviceID": device.id]
            let request = UNNotificationRequest(
                identifier: Self.notificationIdentifierPrefix + device.id,
                content: content,
                trigger: nil)
            center.add(request) { [weak self] error in
                guard let error else { return }
                Task { @MainActor in self?.lastError = error.localizedDescription }
            }
        }
    }

    private func updatePermission(_ value: SystemNotificationPermission) {
        permission = value
        onPermissionChange?(value)
    }

    private func saveState() {
        guard let data = try? JSONEncoder().encode(state) else { return }
        defaults.set(data, forKey: Preferences.chargeReminderStateKey)
    }

    private static func map(_ status: UNAuthorizationStatus) -> SystemNotificationPermission {
        switch status {
        case .notDetermined: return .notDetermined
        case .denied: return .denied
        case .authorized: return .authorized
        case .provisional: return .provisional
        @unknown default: return .unknown
        }
    }
}

extension ChargeReminderService: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        // Without this, a notification posted while the settings window is open is silent.
        completionHandler([.banner, .sound])
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let action = response.actionIdentifier
        Task { @MainActor [weak self] in
            if action == UNNotificationDefaultActionIdentifier || action == "open" {
                self?.onOpen?()
            }
        }
        completionHandler()
    }
}

private extension UIDevice {
    var chargeReminderDevice: ChargeReminderDevice? {
        guard kind != .display, let percent = currentBatteryPercent else { return nil }
        return ChargeReminderDevice(id: id,
                                    name: name,
                                    percent: percent,
                                    approximate: approximate,
                                    charging: charging,
                                    full: full,
                                    detail: batteryDetail)
    }
}
