//! The row model: cached readings plus live link state become one row.
//!
//! Ported from the macOS `BluetoothBattery.row(identity:entry:linked:sampled:now:)`. Kept
//! pure so the status rules are testable without a radio: "connected but no fresh reading"
//! and "disconnected, showing last level" are different states, and a sleeping keyboard must
//! not look like a broken one.

use std::collections::BTreeMap;

use batteryharbor_core::wireless::DeviceSample;

use crate::Battery;

/// Why the scanner is or is not usable. Linux has no Bluetooth permission prompt, so the
/// macOS `.notDetermined`/`.denied`/`.restricted` states collapse into "no adapter".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BluetoothScanState {
    /// The adapter is powered and BlueZ is answering.
    #[default]
    Ready,
    /// BlueZ is running but the adapter is switched off.
    PoweredOff,
    /// No adapter, or BlueZ is not running.
    Unsupported,
}

impl BluetoothScanState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::PoweredOff => "poweredOff",
            Self::Unsupported => "unsupported",
        }
    }

    /// A sentence the UI can show as-is; `None` when there is nothing to explain.
    pub fn explanation(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::PoweredOff => Some("蓝牙已关闭"),
            Self::Unsupported => Some("未找到蓝牙适配器（BlueZ 未运行或本机无蓝牙）"),
        }
    }
}

/// A cached reading, keyed by the persisted identity.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedEntry {
    pub name: Option<String>,
    pub category: Option<String>,
    pub percent: Option<u8>,
    pub charging: Option<bool>,
    pub full: Option<bool>,
    pub updated: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BluetoothRow {
    pub id: String,
    pub name: String,
    pub category: String,
    pub sample: Option<DeviceSample>,
    pub connected: bool,
    pub fresh: bool,
    pub status: String,
    pub source: Option<&'static str>,
    pub single_battery: bool,
    pub is_bluetooth: bool,
}

/// How long a reading is trusted while the link stays up. Matches the macOS constant.
pub const STALE_AFTER: f64 = 1800.0;

/// One cached entry plus the live link state becomes one row. `sampled` is true only when the
/// current connection produced a reading; a cached value from a previous session is shown
/// but not called fresh.
pub fn row_from(
    identity: &str,
    entry: Option<&CachedEntry>,
    battery: Option<&Battery>,
    sampled: bool,
    now: f64,
) -> Option<BluetoothRow> {
    let linked = battery.is_some_and(|battery| battery.connected);
    let name = entry
        .and_then(|entry| entry.name.clone())
        .or_else(|| battery.and_then(|battery| battery.name.clone()))
        .unwrap_or_else(|| "蓝牙设备".to_string());
    let category = entry
        .and_then(|entry| entry.category.clone())
        .unwrap_or_else(|| "Accessory".to_string());
    let percent = entry
        .and_then(|entry| entry.percent)
        .filter(|percent| *percent <= 100);
    let updated = entry
        .map(|entry| entry.updated)
        .filter(|stamp| *stamp > 0.0);
    let cached_sample = match (percent, updated) {
        (Some(percent), Some(updated)) => {
            let reading = batteryharbor_core::reading::BatteryReading::new(Some(percent));
            let mut sample = DeviceSample::new(&reading, updated);
            sample.charging = entry.and_then(|entry| entry.charging);
            sample.full = entry.and_then(|entry| entry.full);
            Some(sample)
        }
        _ => None,
    };
    // BlueZ keeps its own cache (`Battery1.Percentage`). It has no timestamp, so it is shown
    // with `updated = 0` — a level, never a claim that it was just read. It only fills in when
    // this app has no reading of its own; our own reading is always the better evidence.
    let bluez_sample = battery
        .and_then(|battery| battery.percentage)
        .filter(|percent| *percent <= 100)
        .map(|percent| {
            let reading = batteryharbor_core::reading::BatteryReading::new(Some(percent));
            DeviceSample::new(&reading, 0.0)
        });
    let from_bluez = cached_sample.is_none() && bluez_sample.is_some();
    let sample = cached_sample.or(bluez_sample);
    if !linked && sample.is_none() {
        return None;
    }
    let fresh = linked
        && sampled
        && updated.is_some_and(|updated| {
            let age = now - updated;
            (0.0..=STALE_AFTER).contains(&age)
        });
    let status = if !linked {
        "蓝牙未连接 · 上次电量".to_string()
    } else if fresh {
        "已连接 · 蓝牙电量".to_string()
    } else if from_bluez {
        "已连接 · BlueZ 缓存电量".to_string()
    } else {
        "已连接 · 暂无新读数".to_string()
    };
    // Where the level came from: a reading taken on this connection, BlueZ's cache, or the
    // one this app persisted earlier.
    let source = if fresh {
        battery
            .and_then(|battery| battery.source)
            .or(Some(crate::Source::Gatt))
            .map(|source| source.as_str())
    } else if from_bluez {
        battery
            .and_then(|battery| battery.source)
            .map(|source| source.as_str())
    } else if sample.is_some() {
        Some(crate::Source::Cache.as_str())
    } else {
        None
    };
    Some(BluetoothRow {
        id: identity.to_string(),
        name,
        category,
        sample,
        connected: linked,
        fresh,
        status,
        source,
        single_battery: true,
        is_bluetooth: true,
    })
}

/// Devices BlueZ knows that produced no row at all: not connected and never read. The panel
/// leaves these out on purpose, but a diagnostic listing must show them — "BlueZ has this
/// device and it has never reported a level" is exactly what someone debugging pairing needs
/// to see, and hiding it looks like the device does not exist.
pub fn idle_rows(devices: &[Battery], listed: &[BluetoothRow]) -> Vec<BluetoothRow> {
    let mut rows: Vec<BluetoothRow> = devices
        .iter()
        .filter(|battery| !listed.iter().any(|row| row.id == battery.id()))
        .map(|battery| BluetoothRow {
            id: battery.id(),
            name: battery
                .name
                .clone()
                .unwrap_or_else(|| battery.address.clone()),
            category: crate::cache::category_from_icon(battery.icon.as_deref()).to_string(),
            sample: None,
            connected: battery.connected,
            fresh: false,
            status: "未连接 · 尚无读数".to_string(),
            source: None,
            single_battery: true,
            is_bluetooth: true,
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

/// Every row for the scan: the union of cached identities and live links. A live link with
/// no cache entry has no reading yet and still appears, so the user sees the device wake up.
pub fn rows(
    cache: &BTreeMap<String, CachedEntry>,
    devices: &[Battery],
    sampled: &std::collections::BTreeSet<String>,
    now: f64,
) -> Vec<BluetoothRow> {
    let linked: BTreeMap<String, &Battery> = devices
        .iter()
        .map(|battery| (battery.id(), battery))
        .collect();
    let mut identities: std::collections::BTreeSet<&String> = cache.keys().collect();
    identities.extend(linked.keys());
    let mut rows: Vec<BluetoothRow> = identities
        .into_iter()
        .filter_map(|identity| {
            row_from(
                identity,
                cache.get(identity),
                linked.get(identity).copied(),
                sampled.contains(identity),
                now,
            )
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;

    fn entry(percent: u8, updated: f64) -> CachedEntry {
        CachedEntry {
            name: Some("Keychron K3".into()),
            category: Some("Keyboard".into()),
            percent: Some(percent),
            charging: Some(false),
            full: Some(false),
            updated,
        }
    }

    fn battery(connected: bool) -> Battery {
        Battery {
            path: "/org/bluez/hci0/dev_AA".into(),
            address: "AA:BB:CC:DD:EE:FF".into(),
            name: Some("Keychron K3".into()),
            icon: Some("input-keyboard".into()),
            connected,
            percentage: None,
            source: Some(Source::Gatt),
            manufacturer_data: BTreeMap::new(),
        }
    }

    #[test]
    fn a_connected_sampled_device_is_fresh() {
        let row = row_from(
            "bt:AA",
            Some(&entry(80, 1000.0)),
            Some(&battery(true)),
            true,
            1100.0,
        )
        .unwrap();
        assert!(row.connected);
        assert!(row.fresh);
        assert_eq!(row.sample.as_ref().unwrap().percent, Some(80));
        assert_eq!(row.status, "已连接 · 蓝牙电量");
        assert_eq!(row.source, Some("gatt"));
    }

    #[test]
    fn a_connected_device_without_a_new_reading_is_not_fresh_but_keeps_its_level() {
        let row = row_from(
            "bt:AA",
            Some(&entry(80, 1000.0)),
            Some(&battery(true)),
            false,
            1100.0,
        )
        .unwrap();
        assert!(row.connected);
        assert!(!row.fresh);
        assert_eq!(row.sample.as_ref().unwrap().percent, Some(80));
        assert_eq!(row.status, "已连接 · 暂无新读数");
        // The level on screen came from the persisted cache, not from this connection.
        assert_eq!(row.source, Some("cache"));
    }

    #[test]
    fn a_bluez_cached_level_fills_in_when_this_app_has_none() {
        let mut bluez = battery(true);
        bluez.percentage = Some(64);
        bluez.source = Some(Source::Battery1);
        let row = row_from("bt:AA", None, Some(&bluez), false, 2000.0).unwrap();
        assert_eq!(row.sample.as_ref().unwrap().percent, Some(64));
        assert!(!row.fresh);
        assert_eq!(row.status, "已连接 · BlueZ 缓存电量");
        assert_eq!(row.source, Some("battery1"));
    }

    #[test]
    fn our_own_reading_wins_over_bluez_cache() {
        let mut bluez = battery(true);
        bluez.percentage = Some(10);
        bluez.source = Some(Source::Battery1);
        let row = row_from(
            "bt:AA",
            Some(&entry(80, 1000.0)),
            Some(&bluez),
            true,
            1100.0,
        )
        .unwrap();
        assert_eq!(row.sample.as_ref().unwrap().percent, Some(80));
        assert_eq!(row.status, "已连接 · 蓝牙电量");
    }

    #[test]
    fn a_disconnected_device_shows_its_last_level() {
        let row = row_from(
            "bt:AA",
            Some(&entry(60, 1000.0)),
            Some(&battery(false)),
            false,
            2000.0,
        )
        .unwrap();
        assert!(!row.connected);
        assert!(!row.fresh);
        assert_eq!(row.status, "蓝牙未连接 · 上次电量");
        assert_eq!(row.sample.as_ref().unwrap().percent, Some(60));
    }

    #[test]
    fn a_disconnected_device_with_no_cache_is_not_a_row() {
        assert_eq!(
            row_from("bt:AA", None, Some(&battery(false)), false, 2000.0),
            None
        );
    }

    #[test]
    fn a_live_link_with_no_reading_still_appears() {
        let row = row_from("bt:AA", None, Some(&battery(true)), false, 2000.0).unwrap();
        assert!(row.connected);
        assert!(!row.fresh);
        assert_eq!(row.sample, None);
        assert_eq!(row.name, "Keychron K3");
    }

    #[test]
    fn a_reading_older_than_the_limit_is_not_fresh() {
        let row = row_from(
            "bt:AA",
            Some(&entry(50, 1000.0)),
            Some(&battery(true)),
            true,
            1000.0 + STALE_AFTER + 1.0,
        )
        .unwrap();
        assert!(!row.fresh);
    }

    #[test]
    fn out_of_range_percentages_are_not_shown_as_samples() {
        let mut bad = entry(120, 1000.0);
        bad.percent = Some(120);
        let row = row_from("bt:AA", Some(&bad), Some(&battery(true)), true, 1000.0).unwrap();
        assert_eq!(row.sample, None);
    }

    #[test]
    fn rows_are_sorted_by_name_and_include_links_without_cache() {
        let cache = BTreeMap::from([("bt:AA:BB:CC:DD:EE:FF".to_string(), entry(70, 1000.0))]);
        let devices = vec![
            battery(true),
            Battery {
                path: "/org/bluez/hci0/dev_BB".into(),
                address: "BB:CC:DD:EE:FF:00".into(),
                name: Some("A Mouse".into()),
                icon: None,
                connected: true,
                percentage: None,
                source: None,
                manufacturer_data: BTreeMap::new(),
            },
        ];
        let rows = rows(&cache, &devices, &Default::default(), 1000.0);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "A Mouse");
        assert_eq!(rows[1].name, "Keychron K3");
    }

    #[test]
    fn idle_devices_are_listed_separately_and_never_duplicated() {
        let cache = BTreeMap::from([("bt:AA:BB:CC:DD:EE:FF".to_string(), entry(70, 1000.0))]);
        let devices = vec![
            battery(false),
            Battery {
                path: "/org/bluez/hci0/dev_BB".into(),
                address: "BB:CC:DD:EE:FF:00".into(),
                name: Some("A Mouse".into()),
                icon: Some("input-mouse".into()),
                connected: false,
                percentage: None,
                source: None,
                manufacturer_data: BTreeMap::new(),
            },
        ];
        let listed = rows(&cache, &devices, &Default::default(), 2000.0);
        assert_eq!(listed.len(), 1);
        let idle = idle_rows(&devices, &listed);
        assert_eq!(idle.len(), 1);
        assert_eq!(idle[0].name, "A Mouse");
        assert_eq!(idle[0].category, "Mouse");
        assert_eq!(idle[0].status, "未连接 · 尚无读数");
        assert_eq!(idle[0].sample, None);
    }

    #[test]
    fn scan_state_explanations_cover_every_state() {
        assert_eq!(BluetoothScanState::Ready.explanation(), None);
        assert_eq!(
            BluetoothScanState::PoweredOff.explanation(),
            Some("蓝牙已关闭")
        );
        assert!(BluetoothScanState::Unsupported.explanation().is_some());
    }
}
