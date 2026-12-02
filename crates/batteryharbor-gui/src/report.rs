//! What the GUI shows, and the one background thread that gathers it.
//!
//! The window must never block on hardware: a receiver query budget is two seconds, BlueZ is
//! a D-Bus round trip, and a monitor can take a second to answer a DDC read. So the GUI owns
//! no transport at all. A sampler thread reads through `batteryharbor-status` — the same code
//! `batteryharbor dump` and `batteryharbord` use — and hands each pass over as one immutable
//! [`Snapshot`]. The GTK thread only renders that.
//!
//! One rule is copied from the CLI: nothing here writes the state file. The engine's store is
//! the live one (mapped devices and cached readings are what the window shows), but the only
//! writes are the user's own toggles, made through [`Store`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use batteryharbor_ble::{BluetoothRow, BluetoothScanState, cache};
use batteryharbor_display::DisplayRow;
use batteryharbor_engine::{
    InputAccess, JsonPreferenceValues, PreferenceValues, ReceiverPreferences, WirelessRow,
};
use batteryharbor_notify::reminder::{self, ENABLED_KEY, THRESHOLD_KEY};
use batteryharbor_status::xdg;

/// How often the sampler looks at everything. The engine inside it keeps its own, much
/// slower hardware schedule (`ReportInterval`), so this is only how fast a change is noticed.
pub const SAMPLE_SECONDS: f64 = 1.0;
/// BlueZ and DDC are far slower than a snapshot read; they keep a slower cadence.
const SLOW_EVERY: u64 = 15;

/// The user's settings, read from and written to the shared state file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub notifications: bool,
    pub threshold: u8,
}

/// One pass over every source. Cloned into the GTK thread; never mutated there.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub wireless: Vec<WirelessRow>,
    pub bluetooth: Vec<BluetoothRow>,
    pub bluetooth_state: Option<BluetoothScanState>,
    pub bluetooth_error: Option<String>,
    pub displays: Vec<DisplayRow>,
    pub access: Option<InputAccess>,
    pub settings: Option<Settings>,
}

/// The state file, shared by the sampler and the window's own writes.
pub struct Store {
    values: Arc<JsonPreferenceValues>,
}

impl Store {
    pub fn open() -> std::io::Result<Self> {
        Ok(Self {
            values: Arc::new(JsonPreferenceValues::load(xdg::state_path()?)?),
        })
    }

    pub fn values(&self) -> Arc<dyn PreferenceValues> {
        self.values.clone()
    }

    pub fn settings(&self) -> Settings {
        let values: &dyn PreferenceValues = self.values.as_ref();
        Settings {
            notifications: reminder::enabled(values.get(ENABLED_KEY).as_ref()),
            threshold: reminder::threshold(values.get(THRESHOLD_KEY).as_ref()),
        }
    }

    pub fn set_notifications(&self, enabled: bool) {
        self.values
            .set(ENABLED_KEY, Some(serde_json::Value::Bool(enabled)));
    }

    pub fn set_threshold(&self, threshold: u8) {
        self.values
            .set(THRESHOLD_KEY, Some(serde_json::Value::from(threshold)));
    }
}

/// The sampler: one thread, one engine, one snapshot at a time.
pub struct Sampler {
    latest: Arc<Mutex<Snapshot>>,
    stopping: Arc<AtomicBool>,
}

impl Sampler {
    /// Starts sampling. Readers poll [`Sampler::snapshot`] from the GTK thread; nothing here
    /// ever touches a widget, so the window and the tray stay consistent with one source.
    pub fn start(store: &Store) -> Self {
        let latest = Arc::new(Mutex::new(Snapshot::default()));
        let stopping = Arc::new(AtomicBool::new(false));
        let thread_latest = latest.clone();
        let thread_stopping = stopping.clone();
        let values = store.values();
        std::thread::spawn(move || {
            let engine = Arc::new(batteryharbor_status::engine_with(
                batteryharbor_status::live_receiver_source(),
                ReceiverPreferences::new(values.clone()),
            ));
            engine.start();
            let mut cache = cache::load(values.get(cache::KEY).as_ref());
            let mut ticks: u64 = 0;
            while !thread_stopping.load(Ordering::Relaxed) {
                ticks += 1;
                let now = now_seconds();
                let wireless = engine.snapshot();
                let access = engine.hid_access();
                let settings = settings_of(values.as_ref());

                let mut snapshot = Snapshot {
                    wireless,
                    access: Some(access),
                    settings: Some(settings),
                    ..Snapshot::default()
                };
                // The first pass and then every slow tick: BlueZ and DDC both cost real time.
                if ticks == 1 || ticks % SLOW_EVERY == 0 {
                    let report = batteryharbor_status::bluetooth(&cache, now);
                    cache = report.cache;
                    snapshot.bluetooth = report.rows;
                    snapshot.bluetooth_state = Some(report.state);
                    snapshot.bluetooth_error = report.error;
                    snapshot.displays =
                        batteryharbor_status::displays(&batteryharbor_status::discover());
                } else if let Ok(previous) = thread_latest.lock() {
                    // Reuse what the previous pass found; the window shows no flicker and the
                    // slow sources are not re-read.
                    snapshot.bluetooth = previous.bluetooth.clone();
                    snapshot.bluetooth_state = previous.bluetooth_state;
                    snapshot.bluetooth_error = previous.bluetooth_error.clone();
                    snapshot.displays = previous.displays.clone();
                }
                if let Ok(mut latest) = thread_latest.lock() {
                    *latest = snapshot;
                }
                sleep(SAMPLE_SECONDS, &thread_stopping);
            }
            engine.stop();
        });
        Self { latest, stopping }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.latest
            .lock()
            .map(|latest| latest.clone())
            .unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop();
    }
}

fn settings_of(values: &dyn PreferenceValues) -> Settings {
    Settings {
        notifications: reminder::enabled(values.get(ENABLED_KEY).as_ref()),
        threshold: reminder::threshold(values.get(THRESHOLD_KEY).as_ref()),
    }
}

/// A device the tray tooltip and the summary line count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    pub id: String,
    pub name: String,
    pub percent: u8,
    pub approximate: bool,
    pub charging: bool,
}

impl Snapshot {
    /// Every device with a reading, lowest first: what the tray shows and what a summary
    /// sentence is built from. Devices without a reading are excluded rather than guessed at.
    pub fn batteries(&self) -> Vec<Battery> {
        let mut found = Vec::new();
        for row in &self.wireless {
            let Some(sample) = &row.sample else { continue };
            let Some(percent) = sample.percent else {
                continue;
            };
            found.push(Battery {
                id: row.id.clone(),
                name: row.name.clone(),
                percent,
                approximate: sample.approximate,
                charging: sample.charging.unwrap_or(false),
            });
        }
        for row in &self.bluetooth {
            let Some(sample) = &row.sample else { continue };
            let Some(percent) = sample.percent else {
                continue;
            };
            found.push(Battery {
                id: row.id.clone(),
                name: row.name.clone(),
                percent,
                approximate: sample.approximate,
                charging: sample.charging.unwrap_or(false),
            });
        }
        found.sort_by(|a, b| a.percent.cmp(&b.percent).then_with(|| a.name.cmp(&b.name)));
        found
    }

    /// The lowest reading, which is what a tray icon and a tooltip should describe.
    pub fn lowest(&self) -> Option<Battery> {
        self.batteries().into_iter().next()
    }
}

fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn sleep(seconds: f64, stopping: &AtomicBool) {
    let slices = (seconds / 0.1).round().max(1.0) as u32;
    for _ in 0..slices {
        if stopping.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// The device the engine could not open, when the reason is permissions. The window shows
/// this instead of an empty list, because "no receiver" and "receiver I may not read" look
/// identical otherwise.
pub fn permission_denied(snapshot: &Snapshot) -> bool {
    snapshot.access == Some(InputAccess::Denied)
}
