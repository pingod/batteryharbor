//! `batteryharbor ble`: Bluetooth peripherals through BlueZ.
//!
//! `scan` lists every device BlueZ knows, reads the GATT Battery Service for the ones that
//! are already connected, and falls back to BlueZ's own cache for the rest. It never forces
//! a connection: a sleeping keyboard refusing to answer is a normal state, and the row says
//! "no new reading" instead of calling the device broken.
//!
//! A plain scan is read-only, matching every other read command: diagnostics must not change
//! what the GUI will show. `--refresh` is the explicit request to remember the readings it
//! took, in the same `BluetoothBatteryCache` object the macOS app wrote.

use std::collections::BTreeSet;

use batteryharbor_ble::{
    BluetoothRow, BluetoothScanState, Snapshot, cache, idle_rows, rows, sample_connected, snapshot,
};
use batteryharbor_engine::{JsonPreferenceValues, PreferenceValues};
use serde_json::{Value, json};

use crate::error::{CliError, CliResult};
use crate::output::{VERSION, print_json};
use crate::state;

/// The macOS app's key for the same object; a state file moved between platforms still reads.
pub const CACHE_KEY: &str = cache::KEY;

pub fn scan(as_json: bool, refresh: bool) -> CliResult {
    let snapshot = snapshot().map_err(|error| {
        CliError::failure(format!(
            "无法连接 BlueZ：{error}；确认 bluetooth 服务已启动（systemctl status bluetooth）"
        ))
    })?;
    let path = state::state_path()?;
    let values = JsonPreferenceValues::load(&path).map_err(|error| {
        CliError::failure(format!(
            "无法读取状态文件 {}：{error}；修复或移走该文件后重试",
            path.display()
        ))
    })?;
    let mut cache = cache::load(values.get(CACHE_KEY).as_ref());

    let now = now_seconds();
    let sampled = if snapshot.scan_state == BluetoothScanState::Ready {
        sample_connected(&snapshot, &mut cache, now)
    } else {
        BTreeSet::new()
    };
    // The panel shows rows that have a reading or a live link; a diagnostic listing also
    // shows known devices with neither, so "paired but never read" is visible.
    let mut rows = rows(&cache, &snapshot.devices, &sampled, now);
    rows.extend(idle_rows(&snapshot.devices, &rows));
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    if refresh && !sampled.is_empty() {
        values.set(CACHE_KEY, Some(cache::store(&cache)));
    }

    if as_json {
        print_json(&scan_json(&snapshot, &rows, &sampled))?;
    } else {
        print_scan(&snapshot, &rows);
        if refresh && !sampled.is_empty() {
            println!("\n已缓存 {} 个读数到 {}。", sampled.len(), path.display());
        }
    }
    Ok(())
}

/// Every Bluetooth row, for `dump`. Read-only: the cache is loaded, never written.
pub(crate) fn all_rows() -> CliResult<Vec<BluetoothRow>> {
    let snapshot = snapshot().map_err(|error| {
        CliError::failure(format!(
            "无法连接 BlueZ：{error}；确认 bluetooth 服务已启动（systemctl status bluetooth）"
        ))
    })?;
    let path = state::state_path()?;
    let values = JsonPreferenceValues::load(&path).map_err(|error| {
        CliError::failure(format!("无法读取状态文件 {}：{error}", path.display()))
    })?;
    let mut cache = cache::load(values.get(CACHE_KEY).as_ref());
    let now = now_seconds();
    let sampled = if snapshot.scan_state == BluetoothScanState::Ready {
        sample_connected(&snapshot, &mut cache, now)
    } else {
        BTreeSet::new()
    };
    let mut listed = rows(&cache, &snapshot.devices, &sampled, now);
    let idle = idle_rows(&snapshot.devices, &listed);
    listed.extend(idle);
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(listed)
}

fn scan_json(snapshot: &Snapshot, rows: &[BluetoothRow], sampled: &BTreeSet<String>) -> Value {
    json!({
        "version": VERSION,
        "state": snapshot.scan_state.as_str(),
        "status": snapshot.status,
        "sampled": sampled.len(),
        "devices": rows.iter().map(row_json).collect::<Vec<_>>(),
    })
}

/// The shared row shape, so `ble scan` and `dump` agree field for field.
pub(crate) fn row_json(row: &BluetoothRow) -> Value {
    batteryharbor_status::json::bluetooth_row(row)
}

fn print_scan(snapshot: &Snapshot, rows: &[BluetoothRow]) {
    if let Some(explanation) = snapshot.scan_state.explanation() {
        println!("{explanation}");
    }
    if rows.is_empty() {
        if snapshot.scan_state == BluetoothScanState::Ready {
            println!("没有已知的蓝牙设备。先在系统设置里配对，设备出现后再次运行。");
        }
        return;
    }
    let name_width = rows
        .iter()
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    for row in rows {
        let percent = row
            .sample
            .as_ref()
            .and_then(|sample| sample.percent)
            .map_or("—".to_string(), |percent| format!("{percent}%"));
        let source = row.source.map_or("", source_label);
        println!(
            "{:<name_width$}  {:>4}  {:<10}  {}",
            row.name, percent, source, row.status
        );
    }
}

fn source_label(source: &'static str) -> &'static str {
    match source {
        "gatt" => "GATT",
        "battery1" => "BlueZ 缓存",
        "cache" => "上次读数",
        other => other,
    }
}

fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_key_is_the_one_the_macos_app_wrote() {
        assert_eq!(CACHE_KEY, "BluetoothBatteryCache");
    }

    #[test]
    fn every_source_has_a_label() {
        assert_eq!(source_label("gatt"), "GATT");
        assert_eq!(source_label("battery1"), "BlueZ 缓存");
        assert_eq!(source_label("cache"), "上次读数");
    }
}
