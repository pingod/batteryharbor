//! `batteryharbor devices`, `read`, `watch` and `dump`: the live engine, one pass at a time.

use std::time::{Duration, Instant};

use batteryharbor_engine::{InputAccess, WirelessRow};
use serde_json::json;

use crate::error::{CliError, CliResult, ExitCode};
use crate::live;
use crate::output::{VERSION, os_description, print_json, print_rows, row_json, row_line};

/// Runs passes until rows are stable or `seconds` elapse. The loop lives in
/// `batteryharbor-status` so `dump` and the daemon's one-shot use the exact same rule.
pub use batteryharbor_status::run_passes;

pub fn devices(as_json: bool, seconds: f64) -> CliResult {
    let engine = live::engine()?;
    let rows = run_passes(&engine, seconds);
    if as_json {
        print_json(&json!({
            "version": VERSION,
            "access": access_str(engine.hid_access()),
            "devices": rows.iter().map(row_json).collect::<Vec<_>>(),
        }))?;
    } else {
        print_rows(&rows);
    }
    // The listing itself succeeded, but a receiver that could not be opened is still the
    // permission exit code: a script checking `devices` wants to know it read nothing.
    if rows.iter().any(permission_denied) {
        return Err(CliError::silent(ExitCode::Permission));
    }
    Ok(())
}

fn permission_denied(row: &WirelessRow) -> bool {
    row.status.contains("not-permitted") || row.status.contains("not-privileged")
}

/// One named receiver (and one slot), read once. Unlike `support preview` this is the normal
/// engine path, so the output is the same row the GUI would show.
pub fn read(vidpid: Option<&str>, slot: Option<usize>, as_json: bool, seconds: f64) -> CliResult {
    let engine = live::engine()?;
    let rows = run_passes(&engine, seconds);
    let selected: Vec<WirelessRow> = rows
        .into_iter()
        .filter(|row| {
            let model_ok =
                vidpid.is_none_or(|model| row.physical.starts_with(&format!("{model}:")));
            let slot_ok = slot.is_none_or(|slot| row.slot == slot);
            model_ok && slot_ok
        })
        .collect();

    if selected.is_empty() {
        let detail = match (vidpid, slot) {
            (Some(model), Some(slot)) => format!("{model} 槽位 {slot}"),
            (Some(model), None) => model.to_string(),
            _ => "任何接收器".to_string(),
        };
        return Err(CliError::not_found(format!(
            "没有找到 {detail}。运行 `batteryharbor devices` 查看当前设备。"
        )));
    }

    // A receiver that could not be opened is a permission problem, not a device without a
    // level. On Linux the engine reports a refused open as `interfaceUnavailable` with the
    // errno in the status; the errno is what says whether this is the udev rule or a busy
    // driver, so the exit code is derived from it rather than from the issue alone.
    if let Some(row) = selected.iter().find(|row| permission_denied(row)) {
        return Err(CliError::permission(format!(
            "{}：{}",
            row.name, row.status
        )));
    }

    if as_json {
        let payload = if selected.len() == 1 {
            json!({
                "version": VERSION,
                "access": access_str(engine.hid_access()),
                "device": row_json(&selected[0]),
            })
        } else {
            json!({
                "version": VERSION,
                "access": access_str(engine.hid_access()),
                "devices": selected.iter().map(row_json).collect::<Vec<_>>(),
            })
        };
        print_json(&payload)?;
    } else {
        for row in &selected {
            println!("{}  {}", row.name, row.id);
            println!("  {}", row.status);
            if let Some(percent) = row.sample.as_ref().and_then(|sample| sample.percent) {
                println!("  电量 {percent}%");
            }
        }
    }
    Ok(())
}

/// Prints a line whenever a row's reading or status changes, until interrupted.
pub fn watch(as_json: bool, seconds: Option<f64>) -> CliResult {
    let engine = live::engine()?;
    engine.poll_once();
    let mut previous = engine.snapshot();
    if as_json {
        print_json(&json!({
            "version": VERSION,
            "event": "snapshot",
            "devices": previous.iter().map(row_json).collect::<Vec<_>>(),
        }))?;
    } else {
        for row in &previous {
            println!("{}", row_line(row));
        }
    }

    let deadline = seconds.map(|value| Instant::now() + Duration::from_secs_f64(value));
    loop {
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
        engine.poll_once();
        let rows = engine.snapshot();
        let changed: Vec<&WirelessRow> = rows
            .iter()
            .filter(|row| {
                previous
                    .iter()
                    .find(|old| old.id == row.id)
                    .is_none_or(|old| old != *row)
            })
            .collect();
        if changed.is_empty() {
            continue;
        }
        if as_json {
            print_json(&json!({
                "event": "change",
                "devices": changed.iter().map(|row| row_json(row)).collect::<Vec<_>>(),
            }))?;
        } else {
            for row in changed {
                println!("{}", row_line(row));
            }
        }
        previous = rows;
    }
}

/// The macOS `--dump` shape: a snapshot of every subsystem after a fixed run. Each section is
/// best effort: BlueZ not running or an unreadable i2c bus is reported in that section's own
/// error field rather than failing the whole dump, because a support report is most useful
/// exactly when something is broken.
pub fn dump(seconds: f64) -> CliResult {
    let engine = live::engine()?;
    let rows = run_passes(&engine, seconds);
    let displays = crate::commands::display::rows();
    let (bluetooth, bluetooth_error) = match crate::commands::ble::all_rows() {
        Ok(rows) => (rows, None),
        Err(error) => (Vec::new(), Some(error.message)),
    };
    print_json(&json!({
        "version": VERSION,
        "os": os_description(),
        "hidAccess": access_str(engine.hid_access()),
        "wireless": rows.iter().map(row_json).collect::<Vec<_>>(),
        "displays": displays.iter().map(crate::commands::display::row_json).collect::<Vec<_>>(),
        "bluetooth": bluetooth.iter().map(crate::commands::ble::row_json).collect::<Vec<_>>(),
        "bluetoothError": bluetooth_error,
    }))
}

fn access_str(access: InputAccess) -> &'static str {
    match access {
        InputAccess::Granted => "granted",
        InputAccess::Denied => "denied",
        InputAccess::NotDetermined => "unknown",
    }
}
