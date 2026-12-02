import Foundation

/// User defaults and stable identifiers.
public enum Preferences {
    public static let bundleIdentifier = "io.github.caigg188.batteryharbor"
    public static let identityPrefix = "app.batteryharbor."

    public static let intervalKey = "ReportInterval"
    public static let autoStartKey = "AutoStartEnabled"
    public static let loginItemInitializedKey = "LoginItemInitialized"
    public static let mappedKey = "MappedDevices"
    public static let knownKey = "KnownDevices"
    public static let samplesKey = "CachedReadings"
    public static let bluetoothKey = "BluetoothBatteryCache"
    public static let themePresetKey = "ThemePreset"
    public static let themeCustomHexKey = "ThemeCustomHex"
    public static let deviceLayoutKey = "DeviceLayoutStyle"
    public static let deviceGroupingKey = "DeviceGroupingStyle"
    public static let chargeThresholdKey = "ChargeReminderThreshold"
    public static let systemNotificationsEnabledKey = "SystemNotificationsEnabled"
    public static let chargeReminderStateKey = "ChargeReminderState"
    public static let panelScopeKey = "PanelDeviceScope"
    /// Legacy key; migrated into `deletedDevices` on launch.
    public static let hiddenDevicesKey = "HiddenDeviceIDs"
    public static let deletedDevicesKey = "DeletedDevices"
    public static let deviceNamesKey = "DeviceDisplayNames"
    public static let backgroundImagePathKey = "BackgroundImagePath"
    public static let backgroundBlurKey = "BackgroundBlur"
    public static let backgroundDimKey = "BackgroundDim"
    public static let backgroundWashKey = "BackgroundWash"
    public static let appearanceModeKey = "AppearanceMode"
    public static let appearancePageStyleKey = "AppearancePageStyle"
    public static let updateAutoCheckKey = "UpdateAutoCheckEnabled"
    public static let updateChannelKey = "UpdateChannel"
    public static let updateSkippedBuildKey = "UpdateSkippedBuild"
    public static let updateLastCheckKey = "UpdateLastCheckDate"
    public static var interval: TimeInterval {
        get { ReportPolicy.interval(UserDefaults.standard.object(forKey: intervalKey)) }
        set { UserDefaults.standard.set(newValue, forKey: intervalKey) }
    }
    /// Launch at login defaults to on: a menu-bar battery monitor that is not running is
    /// not monitoring anything. An explicit off is stored and always wins afterwards.
    public static var autoStart: Bool {
        get {
            guard let stored = UserDefaults.standard.object(forKey: autoStartKey) as? NSNumber else {
                return true
            }
            return stored.boolValue
        }
        set { UserDefaults.standard.set(newValue, forKey: autoStartKey) }
    }
    /// True once this install has made its one-time decision about the login item.
    public static var loginItemInitialized: Bool {
        get { UserDefaults.standard.bool(forKey: loginItemInitializedKey) }
        set { UserDefaults.standard.set(newValue, forKey: loginItemInitializedKey) }
    }
    public static var themePreset: String {
        get { StoredAppearance.system.themePreset }
        set { StoredAppearance.system.themePreset = newValue }
    }
    public static var themeCustomHex: UInt32? {
        get { StoredAppearance.system.themeCustomHex }
        set { StoredAppearance.system.themeCustomHex = newValue }
    }
    public static var deviceLayout: String {
        get { StoredAppearance.system.deviceLayout }
        set { StoredAppearance.system.deviceLayout = newValue }
    }
    public static var deviceGrouping: String {
        get { UserDefaults.standard.string(forKey: deviceGroupingKey) ?? "connection" }
        set { UserDefaults.standard.set(newValue, forKey: deviceGroupingKey) }
    }
    /// Devices below this percentage are counted in the menu bar panel as "needs charging".
    public static var chargeReminderThreshold: Int {
        get {
            let value = UserDefaults.standard.integer(forKey: chargeThresholdKey)
            return value == 0 ? 20 : value
        }
        set { UserDefaults.standard.set(newValue, forKey: chargeThresholdKey) }
    }
    /// Whether the user wants low-battery alerts. This is intent, not permission: macOS may
    /// still refuse the notification and the settings page says so separately.
    public static var systemNotificationsEnabled: Bool {
        get { UserDefaults.standard.bool(forKey: systemNotificationsEnabledKey) }
        set { UserDefaults.standard.set(newValue, forKey: systemNotificationsEnabledKey) }
    }
    public static var panelScope: String {
        get { UserDefaults.standard.string(forKey: panelScopeKey) ?? "all" }
        set { UserDefaults.standard.set(newValue, forKey: panelScopeKey) }
    }
    /// Devices removed by the user, keyed by stable identity.
    /// `true`  = deleted while connected: an explicit rescan may restore it.
    /// `false` = deleted while offline: it stays hidden until the device really connects again.
    public static var deletedDevices: [String: Bool] {
        get { ReceiverPreferences.system.deletedDevices }
        set { ReceiverPreferences.system.deletedDevices = newValue }
    }

    /// Move older hidden IDs to "keep hidden until it reconnects" without changing existing choices.
    public static func migrateHiddenDevicesIfNeeded() {
        ReceiverPreferences.system.migrateHiddenDevicesIfNeeded()
    }

    /// Keep a deletion attached to its device when a receiver moves to another USB port.
    public static func moveDeletion(from old: String, to new: String) {
        ReceiverPreferences.system.moveDeletion(from: old, to: new)
    }
    /// Display-name overrides keyed by stable device ID.
    public static var deviceNames: [String: String] {
        get { ReceiverPreferences.system.deviceNames }
        set { ReceiverPreferences.system.deviceNames = newValue }
    }
    public static var backgroundImagePath: String? {
        get { UserDefaults.standard.string(forKey: backgroundImagePathKey) }
        set { UserDefaults.standard.set(newValue, forKey: backgroundImagePathKey) }
    }
    public static var backgroundBlur: Double {
        get {
            UserDefaults.standard.object(forKey: backgroundBlurKey) == nil
                ? 0 : UserDefaults.standard.double(forKey: backgroundBlurKey)
        }
        set { UserDefaults.standard.set(newValue, forKey: backgroundBlurKey) }
    }
    /// The shipped wallpapers are already graded dark, so the default veil is light.
    public static let backgroundDimDefault: Double = 0.18

    public static var backgroundDim: Double {
        get {
            UserDefaults.standard.object(forKey: backgroundDimKey) == nil
                ? backgroundDimDefault : UserDefaults.standard.double(forKey: backgroundDimKey)
        }
        set { UserDefaults.standard.set(newValue, forKey: backgroundDimKey) }
    }
    /// A built-in gradient behind the main window, used when no photo is set.
    public static var backgroundWash: String? {
        get { UserDefaults.standard.string(forKey: backgroundWashKey) }
        set {
            if let newValue {
                UserDefaults.standard.set(newValue, forKey: backgroundWashKey)
            } else {
                UserDefaults.standard.removeObject(forKey: backgroundWashKey)
            }
        }
    }
    /// Follow the system appearance, or pin light / dark.
    public static var appearanceMode: String {
        get { UserDefaults.standard.string(forKey: appearanceModeKey) ?? "system" }
        set { UserDefaults.standard.set(newValue, forKey: appearanceModeKey) }
    }
    /// Which layout the appearance page uses: `preview` (hero + sections) or `compact` (rows).
    public static var appearancePageStyle: String {
        get { UserDefaults.standard.string(forKey: appearancePageStyleKey) ?? "preview" }
        set { UserDefaults.standard.set(newValue, forKey: appearancePageStyleKey) }
    }
    /// Automatic update checks are opt-out: a menu-bar utility that never looks for a new
    /// version is a utility the user has to remember to update by hand.
    public static var updateAutoCheck: Bool {
        get {
            guard let stored = UserDefaults.standard.object(forKey: updateAutoCheckKey) as? NSNumber else {
                return true
            }
            return stored.boolValue
        }
        set { UserDefaults.standard.set(newValue, forKey: updateAutoCheckKey) }
    }
    public static var updateChannel: String {
        get { UserDefaults.standard.string(forKey: updateChannelKey) ?? "preview" }
        set { UserDefaults.standard.set(newValue, forKey: updateChannelKey) }
    }
    /// A build the user explicitly skipped. It stays skipped until a newer build arrives.
    public static var updateSkippedBuild: Int {
        get { UserDefaults.standard.integer(forKey: updateSkippedBuildKey) }
        set { UserDefaults.standard.set(newValue, forKey: updateSkippedBuildKey) }
    }
    public static var updateLastCheck: Date? {
        get { UserDefaults.standard.object(forKey: updateLastCheckKey) as? Date }
        set {
            if let newValue { UserDefaults.standard.set(newValue, forKey: updateLastCheckKey) }
            else { UserDefaults.standard.removeObject(forKey: updateLastCheckKey) }
        }
    }
    public static func mapped(_ identity: String) -> Bool {
        ReceiverPreferences.system.mapped(identity)
    }
    public static func setMapped(_ identity: String, _ enabled: Bool) {
        ReceiverPreferences.system.setMapped(identity, enabled)
    }
}

/// Appearance keys use the same defaults adapter in the app and in an isolated test.
struct StoredAppearance {
    let defaults: any PreferenceValues
    static var system: Self { Self(defaults: UserDefaults.standard) }

    private func string(_ key: String) -> String? {
        let value = defaults.object(forKey: key)
        return (value as? String) ?? (value as? NSNumber)?.stringValue
    }

    var themePreset: String {
        get { string(Preferences.themePresetKey) ?? "harbor" }
        nonmutating set { defaults.set(newValue, forKey: Preferences.themePresetKey) }
    }
    var themeCustomHex: UInt32? {
        get { (defaults.object(forKey: Preferences.themeCustomHexKey) as? NSNumber)?.uint32Value }
        nonmutating set {
            if let newValue { defaults.set(Int(newValue), forKey: Preferences.themeCustomHexKey) }
            else { defaults.set(nil, forKey: Preferences.themeCustomHexKey) }
        }
    }
    var deviceLayout: String {
        get { string(Preferences.deviceLayoutKey) ?? "list" }
        nonmutating set { defaults.set(newValue, forKey: Preferences.deviceLayoutKey) }
    }
}

/// Publishes accessory batteries through the public IOKit power-source SPI so the system
/// battery menu can show them, exactly like the previous implementation did.
public final class PowerSourcePublisher {
    private typealias CreateFn = @convention(c) (UnsafeMutablePointer<Unmanaged<CFTypeRef>?>?) -> Int32
    private typealias SetFn = @convention(c) (Unmanaged<CFTypeRef>?, CFDictionary) -> Int32
    private typealias ReleaseFn = @convention(c) (Unmanaged<CFTypeRef>?) -> Void

    private let create: CreateFn?
    private let set: SetFn?
    private let release: ReleaseFn?
    private var handles: [String: Unmanaged<CFTypeRef>] = [:]

    public init() {
        let library = dlopen("/System/Library/Frameworks/IOKit.framework/IOKit", RTLD_LAZY)
        func symbol<T>(_ name: String, as type: T.Type) -> T? {
            library.flatMap { dlsym($0, name) }.map { unsafeBitCast($0, to: T.self) }
        }
        // Every symbol has to come from the IOKit handle: `dlsym(nil, …)` does not see this
        // family (measured: all three resolve through the handle and none through nil).
        create = symbol("IOPSCreatePowerSource", as: CreateFn.self)
        set = symbol("IOPSSetPowerSourceDetails", as: SetFn.self)
        release = symbol("IOPSReleasePowerSource", as: ReleaseFn.self)
    }

    /// Without a release symbol a withdrawn accessory would stay in the system battery menu
    /// for the rest of the session, so the resolution result is worth asserting in tests.
    var canRelease: Bool { release != nil }
    var liveSourceCount: Int { handles.count }

    deinit {
        for handle in handles.values { release?(handle) }
    }

    @discardableResult
    public func publish(identity: String, name: String, category: String, reading: BatteryReading) -> Bool {
        guard let create, let set else { return false }
        // A device on a cable reports charging without a level. Publishing that as 0 % would
        // put a permanently empty accessory (and its low-battery warning) in the system menu.
        guard let percent = reading.percent else { return false }
        var handle = handles[identity]
        if handle == nil {
            var created: Unmanaged<CFTypeRef>?
            guard create(&created) == 0, let created else { return false }
            handle = created
            handles[identity] = created
        }
        let details: [String: Any] = [
            "Name": name,
            "Type": "Accessory Source",
            "Accessory Category": category,
            "Accessory Identifier": identity,
            "Transport Type": "USB",
            "Current Capacity": percent,
            "Max Capacity": 100,
            "Power Source State": (reading.charging ?? false) ? "AC Power" : "Battery Power",
            "Is Charging": reading.charging ?? false,
            "Is Charged": (reading.full ?? false) && !(reading.charging ?? false),
            "Is Present": true,
            "Low Warn Level": 15,
        ]
        return set(handle, details as CFDictionary) == 0
    }

    public func withdraw(identity: String) {
        guard let handle = handles.removeValue(forKey: identity) else { return }
        release?(handle)
    }
}