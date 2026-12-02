//! The engine's transport and storage seams.
//!
//! The engine owns channels on its own thread. Discovery, channel creation, the clock, the
//! preference store and the (Linux: absent) system power list are all injected, so the replay
//! tests exercise the real scheduler without a hidraw node and the CLI can supply the live
//! sysfs source.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use batteryharbor_core::channel::ReceiverChannel;
use batteryharbor_core::identity::IDENTITY_PREFIX;
use batteryharbor_core::policy;
use batteryharbor_core::reading::BatteryReading;
use batteryharbor_core::receiver_table::HIDDeviceInfo;
use serde_json::{Map, Value};

/// One enumerated HID interface plus the factory that opens it.
///
/// `generation` is the transient interface identity (the sysfs instance suffix on Linux, the
/// IORegistry entry ID on macOS). It is never persisted: a new generation at the same USB
/// address means the old session ended.
#[derive(Clone)]
pub struct ReceiverEndpoint {
    pub info: HIDDeviceInfo,
    pub generation: Option<u64>,
    make_channel: Arc<dyn Fn() -> Box<dyn ReceiverChannel + Send> + Send + Sync>,
}

impl ReceiverEndpoint {
    pub fn new(
        info: HIDDeviceInfo,
        make_channel: impl Fn() -> Box<dyn ReceiverChannel + Send> + Send + Sync + 'static,
    ) -> Self {
        Self {
            info,
            generation: None,
            make_channel: Arc::new(make_channel),
        }
    }

    pub fn with_generation(mut self, generation: Option<u64>) -> Self {
        self.generation = generation;
        self
    }

    /// A fresh channel for this interface. The engine calls this once per attempt; listener
    /// protocols keep the returned channel open across passes.
    pub fn make_channel(&self) -> Box<dyn ReceiverChannel + Send> {
        (self.make_channel)()
    }
}

impl std::fmt::Debug for ReceiverEndpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReceiverEndpoint")
            .field("info", &self.info)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// Linux has no Input Monitoring permission prompt. The enum still exists because the replay
/// tests pin the denied path and because a future sandboxed build may need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputAccess {
    #[default]
    Granted,
    Denied,
    NotDetermined,
}

/// Where interfaces and the access state come from.
#[derive(Clone)]
pub struct ReceiverSource {
    enumerate: Arc<dyn Fn() -> Vec<ReceiverEndpoint> + Send + Sync>,
    input_access: Arc<dyn Fn() -> InputAccess + Send + Sync>,
}

impl ReceiverSource {
    pub fn new(
        enumerate: impl Fn() -> Vec<ReceiverEndpoint> + Send + Sync + 'static,
        input_access: impl Fn() -> InputAccess + Send + Sync + 'static,
    ) -> Self {
        Self {
            enumerate: Arc::new(enumerate),
            input_access: Arc::new(input_access),
        }
    }

    /// No interfaces and no permission gate; what the CLI uses for a one-shot probe.
    pub fn empty() -> Self {
        Self::new(Vec::<ReceiverEndpoint>::new, || InputAccess::Granted)
    }

    pub fn enumerate(&self) -> Vec<ReceiverEndpoint> {
        (self.enumerate)()
    }

    pub fn input_access(&self) -> InputAccess {
        (self.input_access)()
    }
}

/// Wall-clock seconds (for timestamps) and a monotonic clock that keeps advancing across
/// system sleep (for scheduling). On Linux the latter is `CLOCK_BOOTTIME`.
#[derive(Clone)]
pub struct ReceiverClock {
    date: Arc<dyn Fn() -> f64 + Send + Sync>,
    uptime: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl ReceiverClock {
    pub fn new(
        date: impl Fn() -> f64 + Send + Sync + 'static,
        uptime: impl Fn() -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            date: Arc::new(date),
            uptime: Arc::new(uptime),
        }
    }

    pub fn system() -> Self {
        Self::new(system_date, boot_uptime)
    }

    /// Seconds since the Unix epoch.
    pub fn date(&self) -> f64 {
        (self.date)()
    }

    /// Seconds on the sleep-inclusive monotonic clock.
    pub fn uptime(&self) -> f64 {
        (self.uptime)()
    }

    pub(crate) fn uptime_handle(&self) -> Arc<dyn Fn() -> f64 + Send + Sync> {
        Arc::clone(&self.uptime)
    }
}

fn system_date() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs_f64())
        .unwrap_or(0.0)
}

fn boot_uptime() -> f64 {
    let mut time: libc::timespec = unsafe { std::mem::zeroed() };
    // CLOCK_BOOTTIME includes time spent suspended, which is what a query budget wants.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } != 0
        && unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } != 0
    {
        return 0.0;
    }
    time.tv_sec as f64 + time.tv_nsec as f64 * 1e-9
}

/// The system battery list. Linux has no equivalent of the macOS power-source SPI, so the
/// live app supplies a sink that records what it would publish (or [`NoopSink`]).
pub trait ReceiverPowerSourceSink: Send + Sync {
    /// Returns whether the reading was accepted for publication.
    fn publish(&self, identity: &str, name: &str, category: &str, reading: &BatteryReading)
    -> bool;
    fn withdraw(&self, identity: &str);
}

/// Declines every publication, which is what a headless one-shot read wants.
pub struct NoopSink;

impl ReceiverPowerSourceSink for NoopSink {
    fn publish(&self, _: &str, _: &str, _: &str, _: &BatteryReading) -> bool {
        false
    }

    fn withdraw(&self, _: &str) {}
}

/// The preference keys the macOS build already persisted. Keeping them means an existing
/// state file (or a hand-written one) reads the same way.
pub mod keys {
    pub const INTERVAL: &str = "ReportInterval";
    pub const AUTO_START: &str = "AutoStartEnabled";
    pub const MAPPED: &str = "MappedDevices";
    pub const KNOWN: &str = "KnownDevices";
    pub const SAMPLES: &str = "CachedReadings";
    pub const HIDDEN: &str = "HiddenDeviceIDs";
    pub const DELETED: &str = "DeletedDevices";
    pub const DEVICE_NAMES: &str = "DeviceDisplayNames";
}

/// A small key/value store. Values are JSON so the engine's persisted shapes survive a
/// rewrite, and so tests can seed the exact dictionaries the macOS app used.
pub trait PreferenceValues: Send + Sync {
    fn get(&self, key: &str) -> Option<Value>;
    fn set(&self, key: &str, value: Option<Value>);
}

/// An in-memory store: replay tests get isolated preferences, never the user's state file.
#[derive(Default)]
pub struct MemoryPreferenceValues {
    values: Mutex<Map<String, Value>>,
}

impl MemoryPreferenceValues {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, key: &str, value: Value) {
        lock(&self.values).insert(key.to_string(), value);
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        lock(&self.values).get(key).cloned()
    }
}

impl PreferenceValues for MemoryPreferenceValues {
    fn get(&self, key: &str) -> Option<Value> {
        MemoryPreferenceValues::get(self, key)
    }

    fn set(&self, key: &str, value: Option<Value>) {
        let mut values = lock(&self.values);
        match value {
            Some(value) => {
                values.insert(key.to_string(), value);
            }
            None => {
                values.remove(key);
            }
        }
    }
}

/// A JSON object on disk, written atomically (temp file + rename) so a crash never leaves a
/// truncated state file.
pub struct JsonPreferenceValues {
    path: PathBuf,
    values: Mutex<Map<String, Value>>,
}

impl JsonPreferenceValues {
    /// A missing file is an empty store; a malformed one is an error the caller can report
    /// instead of silently discarding the user's mappings.
    pub fn load(path: impl Into<PathBuf>) -> std::io::Result<Self> {
        let path = path.into();
        let values = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(map)) => map,
                Ok(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "state file is not a JSON object",
                    ));
                }
                Err(error) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("state file is not valid JSON: {error}"),
                    ));
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            values: Mutex::new(values),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn flush(&self, values: &Map<String, Value>) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&Value::Object(values.clone()))
            .map_err(std::io::Error::other)?;
        let temporary = self.path.with_extension("json.tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, &self.path)
    }
}

impl PreferenceValues for JsonPreferenceValues {
    fn get(&self, key: &str) -> Option<Value> {
        lock(&self.values).get(key).cloned()
    }

    fn set(&self, key: &str, value: Option<Value>) {
        let mut values = lock(&self.values);
        match value {
            Some(value) => {
                values.insert(key.to_string(), value);
            }
            None => {
                values.remove(key);
            }
        }
        if let Err(error) = self.flush(&values) {
            eprintln!(
                "batteryharbor: cannot write {}: {error}",
                self.path.display()
            );
        }
    }
}

/// Shared settings and persisted snapshots. The replay uses the same rules with an isolated
/// store, not the user's live defaults.
#[derive(Clone)]
pub struct ReceiverPreferences {
    values: Arc<dyn PreferenceValues>,
}

impl ReceiverPreferences {
    pub fn new(values: Arc<dyn PreferenceValues>) -> Self {
        Self { values }
    }

    pub fn interval(&self) -> f64 {
        policy::interval(
            self.values
                .get(keys::INTERVAL)
                .and_then(|value| value.as_f64()),
        )
    }

    pub fn deleted_devices(&self) -> std::collections::BTreeMap<String, bool> {
        let mut deleted = std::collections::BTreeMap::new();
        let Some(Value::Object(map)) = self.values.get(keys::DELETED) else {
            return deleted;
        };
        for (identity, value) in map {
            let online = value
                .as_bool()
                .or_else(|| value.as_i64().map(|number| number != 0));
            if let Some(online) = online {
                deleted.insert(identity, online);
            }
        }
        deleted
    }

    pub fn set_deleted_devices(&self, deleted: std::collections::BTreeMap<String, bool>) {
        let map: Map<String, Value> = deleted
            .into_iter()
            .map(|(identity, online)| (identity, Value::Bool(online)))
            .collect();
        self.values.set(keys::DELETED, Some(Value::Object(map)));
    }

    /// The macOS build once stored a bare hidden list. A hidden identity is an "offline"
    /// deletion, so it stays hidden until the device really connects again.
    pub fn migrate_hidden_devices_if_needed(&self) {
        let Some(Value::Array(legacy)) = self.values.get(keys::HIDDEN) else {
            return;
        };
        if legacy.is_empty() {
            return;
        }
        let mut deleted = self.deleted_devices();
        for identity in legacy {
            let Some(identity) = identity.as_str() else {
                continue;
            };
            deleted.entry(identity.to_string()).or_insert(false);
        }
        self.set_deleted_devices(deleted);
        self.values.set(keys::HIDDEN, None);
    }

    pub fn move_deletion(&self, from: &str, to: &str) {
        let mut deleted = self.deleted_devices();
        let Some(was_online) = deleted.remove(from) else {
            return;
        };
        deleted.insert(to.to_string(), was_online);
        self.set_deleted_devices(deleted);
    }

    pub fn device_names(&self) -> std::collections::BTreeMap<String, String> {
        let mut names = std::collections::BTreeMap::new();
        let Some(Value::Object(map)) = self.values.get(keys::DEVICE_NAMES) else {
            return names;
        };
        for (identity, value) in map {
            if let Some(name) = value.as_str() {
                names.insert(identity, name.to_string());
            }
        }
        names
    }

    pub fn set_device_names(&self, names: std::collections::BTreeMap<String, String>) {
        let map: Map<String, Value> = names
            .into_iter()
            .map(|(identity, name)| (identity, Value::String(name)))
            .collect();
        self.values
            .set(keys::DEVICE_NAMES, Some(Value::Object(map)));
    }

    pub fn mapped(&self, identity: &str) -> bool {
        let Some(Value::Object(map)) = self.values.get(keys::MAPPED) else {
            return false;
        };
        map.get(identity)
            .and_then(|value| {
                value
                    .as_bool()
                    .or_else(|| value.as_i64().map(|number| number != 0))
            })
            .unwrap_or(false)
    }

    pub fn set_mapped(&self, identity: &str, enabled: bool) {
        let mut map = match self.values.get(keys::MAPPED) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        map.insert(identity.to_string(), Value::Bool(enabled));
        self.values.set(keys::MAPPED, Some(Value::Object(map)));
    }

    /// The raw persisted value, for the engine's own snapshot shapes.
    pub fn raw(&self, key: &str) -> Option<Value> {
        self.values.get(key)
    }

    pub fn set_raw(&self, key: &str, value: Option<Value>) {
        self.values.set(key, value);
    }

    /// The identity prefix every stored key uses.
    pub const IDENTITY_PREFIX: &'static str = IDENTITY_PREFIX;
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
