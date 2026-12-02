import Foundation

protocol PreferenceValues {
    func object(forKey key: String) -> Any?
    func set(_ value: Any?, forKey key: String)
}

extension UserDefaults: PreferenceValues {}

/// Shared settings and persisted snapshots for the HID receiver engine. A replay uses the
/// same preference rules with an isolated store, not the user's live defaults.
struct ReceiverPreferences {
    let defaults: any PreferenceValues

    static var system: Self { Self(defaults: UserDefaults.standard) }

    var interval: TimeInterval {
        ReportPolicy.interval(defaults.object(forKey: Preferences.intervalKey))
    }

    var deletedDevices: [String: Bool] {
        get {
            let raw = defaults.object(forKey: Preferences.deletedDevicesKey) as? [String: Any] ?? [:]
            return raw.compactMapValues { value in
                if let number = value as? NSNumber { return number.boolValue }
                return value as? Bool
            }
        }
        nonmutating set { defaults.set(newValue, forKey: Preferences.deletedDevicesKey) }
    }

    func migrateHiddenDevicesIfNeeded() {
        guard let legacy = defaults.object(forKey: Preferences.hiddenDevicesKey) as? [String],
              !legacy.isEmpty else { return }
        var deleted = deletedDevices
        for identity in legacy where deleted[identity] == nil {
            deleted[identity] = false
        }
        deletedDevices = deleted
        defaults.set(nil, forKey: Preferences.hiddenDevicesKey)
    }

    func moveDeletion(from old: String, to new: String) {
        var deleted = deletedDevices
        guard let wasOnline = deleted.removeValue(forKey: old) else { return }
        deleted[new] = wasOnline
        deletedDevices = deleted
    }

    var deviceNames: [String: String] {
        get { defaults.object(forKey: Preferences.deviceNamesKey) as? [String: String] ?? [:] }
        nonmutating set { defaults.set(newValue, forKey: Preferences.deviceNamesKey) }
    }

    func mapped(_ identity: String) -> Bool {
        let enabled = (defaults.object(forKey: Preferences.mappedKey) as? [String: Any])?[identity]
        return (enabled as? NSNumber)?.boolValue ?? false
    }

    func setMapped(_ identity: String, _ enabled: Bool) {
        var choices = defaults.object(forKey: Preferences.mappedKey) as? [String: Any] ?? [:]
        choices[identity] = enabled
        defaults.set(choices, forKey: Preferences.mappedKey)
    }
}
