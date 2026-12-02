import Foundation
import ServiceManagement
import BatteryHarborCore

/// The login item is owned by the system: `SMAppService` is the only source of truth for
/// whether the app really starts at login. `Preferences.autoStart` stores the user's
/// *intent* so the switch reacts instantly and survives a system that is still deciding
/// (`.requiresApproval`) or cannot register this copy at all (`.notFound`, e.g. a build
/// running outside /Applications).
enum LoginItem {
    static var service: SMAppService { .mainApp }

    static var status: SMAppService.Status { service.status }

    /// Registered and approved.
    static var isEnabled: Bool { status == .enabled }

    /// Registered, but macOS wants the user to confirm it in System Settings.
    static var needsApproval: Bool { status == .requiresApproval }

    /// The bundle cannot be registered at all — almost always "not in /Applications".
    static var isUnavailable: Bool { status == .notFound }

    /// Applies an intent and returns the status afterwards, so the caller can report why
    /// nothing changed instead of silently dropping the click.
    @discardableResult
    static func setEnabled(_ enabled: Bool) -> SMAppService.Status {
        do {
            if enabled {
                if status == .notRegistered || status == .notFound { try service.register() }
            } else if status != .notRegistered {
                try service.unregister()
            }
        } catch {
            // Keep going: the status read below is what the UI shows.
        }
        return status
    }

    static func openSettings() { SMAppService.openSystemSettingsLoginItems() }

    /// Registers the login item once, on the first launch of a build that knows about it.
    /// Re-registering on every launch would fight a user who turned the item off in System
    /// Settings, because that also reports `.notRegistered`.
    static func applyStoredPreference() {
        guard !Preferences.loginItemInitialized else { return }
        Preferences.loginItemInitialized = true
        guard Preferences.autoStart, status == .notRegistered else { return }
        try? service.register()
    }
}
