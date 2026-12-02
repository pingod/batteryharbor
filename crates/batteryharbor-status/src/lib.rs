//! One report over every battery source.
//!
//! The CLI's `dump` and the daemon both need "what does this machine know right now, from
//! every subsystem, and what failed". Building that twice would let the two disagree, so it
//! is assembled once here: the 2.4 GHz engine, BlueZ, and the DDC/CI monitors, each with its
//! own error field rather than a single all-or-nothing failure.
//!
//! Nothing in this crate writes. The daemon is the one that persists reminders, and it does
//! so through its own store.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use batteryharbor_ble::{
    BluetoothRow, BluetoothScanState, Snapshot as BluetoothSnapshot, cache, idle_rows, rows,
    sample_connected, snapshot as bluetooth_snapshot,
};
use batteryharbor_core::reminder::ReminderDevice;
use batteryharbor_display::{DisplayRow, SysfsRoot, read_displays, scan};
use batteryharbor_engine::{
    BatteryEngine, JsonPreferenceValues, NoopSink, PreferenceValues, ReceiverClock,
    ReceiverEndpoint, ReceiverPreferences, ReceiverSource, WirelessRow,
};
use batteryharbor_hid::SysfsRoot as HidSysfsRoot;
use batteryharbor_hid::sysfs::{HidDevice, enumerate};
use serde_json::Value;

pub mod json;
pub mod xdg;

fn endpoints_from(devices: Vec<HidDevice>) -> Vec<ReceiverEndpoint> {
    devices
        .into_iter()
        .filter(|device| device.info.is_usb())
        .map(|device| {
            let generation = u64::from(device.generation);
            ReceiverEndpoint::new(device.info.clone(), move || Box::new(device.open()))
                .with_generation(Some(generation))
        })
        .collect()
}

/// The 2.4 GHz source over a fixed interface list: what a one-shot command wants, so every
/// pass in that run observes the same machine.
pub fn receiver_source(devices: Vec<HidDevice>) -> ReceiverSource {
    let access = access_state(&devices);
    let endpoints = endpoints_from(devices);
    ReceiverSource::new(move || endpoints.clone(), move || access)
}

/// The source a long-running process wants: sysfs is enumerated on every pass, so a receiver
/// plugged in after start is picked up without a restart.
pub fn live_receiver_source() -> ReceiverSource {
    ReceiverSource::new(
        || endpoints_from(enumerate(&HidSysfsRoot::system())),
        || access_state(&enumerate(&HidSysfsRoot::system())),
    )
}

/// Whether this user can open the USB interfaces, decided by actually opening them.
pub fn access_state(devices: &[HidDevice]) -> batteryharbor_engine::InputAccess {
    let mut denied = false;
    for device in devices.iter().filter(|device| device.info.is_usb()) {
        match check_open(device) {
            Ok(()) => {}
            Err(code) if code == Some(libc::EACCES) || code == Some(libc::EPERM) => denied = true,
            Err(_) => return batteryharbor_engine::InputAccess::NotDetermined,
        }
    }
    if denied {
        batteryharbor_engine::InputAccess::Denied
    } else {
        batteryharbor_engine::InputAccess::Granted
    }
}

fn check_open(device: &HidDevice) -> Result<(), Option<i32>> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(device.node.as_path())
        .map(drop)
        .map_err(|error| error.raw_os_error())
}

/// An engine that publishes nowhere: Linux has no power-source list to write.
pub fn engine(values: Arc<dyn PreferenceValues>) -> BatteryEngine {
    engine_with(
        receiver_source(enumerate(&HidSysfsRoot::system())),
        ReceiverPreferences::new(values),
    )
}

/// The same engine, but over [`live_receiver_source`]: for the daemon, which must notice a
/// receiver that appears or disappears while it runs.
pub fn live_engine(values: Arc<dyn PreferenceValues>) -> BatteryEngine {
    engine_with(live_receiver_source(), ReceiverPreferences::new(values))
}

pub fn engine_with(source: ReceiverSource, preferences: ReceiverPreferences) -> BatteryEngine {
    BatteryEngine::new(
        source,
        preferences,
        Arc::new(NoopSink),
        ReceiverClock::system(),
        false,
    )
}

/// A one-shot engine that reads the user's store without writing it. Diagnostic commands and
/// the daemon's `--once` mode use this: observing the machine must not change it.
pub fn read_only_engine() -> std::io::Result<BatteryEngine> {
    let preferences = read_only_preferences(&xdg::state_path()?)?;
    Ok(engine_with(
        receiver_source(enumerate(&HidSysfsRoot::system())),
        preferences,
    ))
}

/// Runs passes until rows carry a reading or `seconds` elapse. The first pass enumerates and
/// starts the queries; a receiver usually answers within a second, but a sleeping peripheral
/// takes the full budget and still honestly reports "no reading".
pub fn run_passes(engine: &Arc<BatteryEngine>, seconds: f64) -> Vec<WirelessRow> {
    let deadline = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
    let mut rows = {
        engine.poll_once();
        engine.snapshot()
    };
    while Instant::now() < deadline {
        if rows.iter().any(|row| row.sample.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
        engine.poll_once();
        let next = engine.snapshot();
        if next == rows && !rows.is_empty() {
            break;
        }
        rows = next;
    }
    rows
}

/// The state file, for a caller that only reads it.
pub fn read_only_preferences(path: &std::path::Path) -> std::io::Result<ReceiverPreferences> {
    let values = JsonPreferenceValues::load(path)?;
    Ok(ReceiverPreferences::new(Arc::new(ReadOnly(values))))
}

struct ReadOnly(JsonPreferenceValues);

impl PreferenceValues for ReadOnly {
    fn get(&self, key: &str) -> Option<Value> {
        PreferenceValues::get(&self.0, key)
    }

    fn set(&self, _: &str, _: Option<Value>) {}
}

/// The BlueZ half of a report.
pub struct BluetoothReport {
    pub state: BluetoothScanState,
    pub status: String,
    pub rows: Vec<BluetoothRow>,
    /// `Some` when BlueZ could not be reached at all.
    pub error: Option<String>,
    /// The cache after this pass's samples were merged in. The caller decides whether to
    /// persist it; a diagnostic read must not, and the daemon should.
    pub cache: cache::Cache,
    /// Devices that answered on this connection.
    pub sampled: BTreeSet<String>,
}

/// Reads BlueZ and the GATT battery service. The cache is used for rows but never written;
/// the updated cache comes back in the report for the caller to store.
pub fn bluetooth(cached: &cache::Cache, now: f64) -> BluetoothReport {
    let snapshot = match bluetooth_snapshot() {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return BluetoothReport {
                state: BluetoothScanState::Unsupported,
                status: "无法连接 BlueZ".to_string(),
                rows: Vec::new(),
                error: Some(error.to_string()),
                cache: cached.clone(),
                sampled: BTreeSet::new(),
            };
        }
    };
    report_from_snapshot(&snapshot, cached, now)
}

fn report_from_snapshot(
    snapshot: &BluetoothSnapshot,
    cached: &cache::Cache,
    now: f64,
) -> BluetoothReport {
    let mut cache = cached.clone();
    let sampled = if snapshot.scan_state == BluetoothScanState::Ready {
        sample_connected(snapshot, &mut cache, now)
    } else {
        BTreeSet::new()
    };
    let mut listed = rows(&cache, &snapshot.devices, &sampled, now);
    let idle = idle_rows(&snapshot.devices, &listed);
    listed.extend(idle);
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    BluetoothReport {
        state: snapshot.scan_state,
        status: snapshot.status.clone(),
        rows: listed,
        error: None,
        cache,
        sampled,
    }
}

/// Discovery, plus the `ddcutil` fallback when the kernel exposed no route. The fallback is
/// used only to *find* a bus; every reading still goes through our own i2c code.
pub fn discover() -> batteryharbor_display::Scan {
    let mut scan = display_scan();
    if scan.missing_route {
        batteryharbor_display::detect_with_ddcutil(&mut scan);
    }
    scan
}

/// Reads every connected external monitor. Discovery is the kernel's `ddc` links; when one is
/// missing the caller may fill it with `ddcutil` before asking for rows.
pub fn displays(scan: &batteryharbor_display::Scan) -> Vec<DisplayRow> {
    read_displays(&scan.displays)
}

/// Discovery alone, for a caller that wants to run the `ddcutil` fallback itself.
pub fn display_scan() -> batteryharbor_display::Scan {
    scan(&SysfsRoot::system())
}

/// The reminder view of the wireless rows. Only a current reading counts: a cached value
/// from before an unplug must never notify, and a receiver without a peripheral is not a
/// device with an empty battery.
pub fn reminder_devices(
    wireless: &[WirelessRow],
    bluetooth: &[BluetoothRow],
) -> Vec<ReminderDevice> {
    let mut devices = Vec::new();
    for row in wireless {
        let Some(sample) = &row.sample else {
            continue;
        };
        let available = row.connected
            && row.reading_availability
                == batteryharbor_core::wireless::WirelessReadingAvailability::Current;
        let Some(percent) = sample.percent else {
            continue;
        };
        let mut device = ReminderDevice::new(row.id.clone(), row.name.clone(), i32::from(percent));
        device.approximate = sample.approximate;
        device.charging = sample.charging;
        device.full = sample.full;
        device.is_available = available;
        devices.push(device);
    }
    for row in bluetooth {
        let Some(sample) = &row.sample else {
            continue;
        };
        let Some(percent) = sample.percent else {
            continue;
        };
        let mut device = ReminderDevice::new(row.id.clone(), row.name.clone(), i32::from(percent));
        device.approximate = sample.approximate;
        device.charging = sample.charging;
        device.full = sample.full;
        // A Bluetooth level is worth reminding about only while the link is up: a sleeping
        // keyboard's last-known 8 % is history, not a battery about to die.
        device.is_available = row.connected && sample.updated > 0.0;
        devices.push(device);
    }
    devices
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryharbor_core::wireless::{DeviceSample, WirelessReadingAvailability};
    use batteryharbor_engine::WirelessRow;

    fn row(percent: u8, availability: WirelessReadingAvailability, connected: bool) -> WirelessRow {
        WirelessRow {
            id: "batteryharbor.3554:fa09:1-2:0".into(),
            physical: "3554:fa09:1-2".into(),
            slot: 0,
            name: "F75".into(),
            category: "Keyboard".into(),
            status: String::new(),
            sample: Some(DeviceSample {
                percent: Some(percent),
                charging: Some(false),
                full: Some(false),
                approximate: false,
                percent_step: 1,
                updated: 1000.0,
            }),
            connected,
            peripheral_link: batteryharbor_core::wireless::WirelessPeripheralLink::Online,
            reading_availability: availability,
            read_issue: None,
            mapped: false,
            published: false,
            selectable: true,
            fresh: availability == WirelessReadingAvailability::Current,
            sampled_since: None,
        }
    }

    #[test]
    fn only_a_current_reading_becomes_a_reminder_candidate() {
        let devices = reminder_devices(
            &[
                row(15, WirelessReadingAvailability::Current, true),
                row(10, WirelessReadingAvailability::Cached, true),
            ],
            &[],
        );
        assert_eq!(devices.len(), 2);
        assert!(devices[0].is_available);
        assert!(!devices[1].is_available);
    }

    #[test]
    fn a_disconnected_receiver_is_not_a_candidate() {
        let devices =
            reminder_devices(&[row(15, WirelessReadingAvailability::Current, false)], &[]);
        assert!(!devices[0].is_available);
    }
}
