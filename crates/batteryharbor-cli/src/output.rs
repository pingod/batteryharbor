//! JSON and table rendering shared by the subcommands.

use batteryharbor_core::reading::ChargeState;
use batteryharbor_engine::WirelessRow;
use serde_json::{Map, Value};

use crate::error::{CliError, CliResult};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn print_json(value: &Value) -> CliResult {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| CliError::failure(format!("无法序列化 JSON：{error}")))?;
    println!("{text}");
    Ok(())
}

/// One row in the same shape every command uses, so a script reads `devices`, `watch` and
/// `dump` with one parser.
pub fn row_json(row: &WirelessRow) -> Value {
    let mut map = Map::new();
    map.insert("name".into(), row.name.clone().into());
    map.insert("identity".into(), row.id.clone().into());
    map.insert("physical".into(), row.physical.clone().into());
    map.insert("slot".into(), row.slot.into());
    map.insert("category".into(), row.category.clone().into());
    map.insert("status".into(), row.status.clone().into());
    map.insert("connected".into(), row.connected.into());
    map.insert("fresh".into(), row.fresh.into());
    map.insert("mapped".into(), row.mapped.into());
    map.insert("published".into(), row.published.into());
    map.insert("selectable".into(), row.selectable.into());
    map.insert("peripheralLink".into(), row.peripheral_link.as_str().into());
    map.insert(
        "availability".into(),
        row.reading_availability.as_str().into(),
    );
    if let Some(issue) = row.read_issue {
        map.insert("issue".into(), issue.as_str().into());
    }
    if let Some(since) = row.sampled_since {
        map.insert("sampledSince".into(), since.into());
    }
    if let Some(sample) = &row.sample {
        map.insert(
            "percent".into(),
            sample.percent.map_or(Value::Null, Value::from),
        );
        if let Some(charging) = sample.charging {
            map.insert("charging".into(), charging.into());
        }
        if let Some(full) = sample.full {
            map.insert("full".into(), full.into());
        }
        map.insert(
            "charge".into(),
            ChargeState::new(sample.charging, sample.full)
                .label()
                .map_or(Value::Null, Value::from),
        );
        map.insert("approximate".into(), sample.approximate.into());
        map.insert("updated".into(), sample.updated.into());
    }
    Value::Object(map)
}

pub fn percent_label(row: &WirelessRow) -> String {
    match row.sample.as_ref().and_then(|sample| sample.percent) {
        Some(percent) => format!("{percent}%"),
        None => "—".to_string(),
    }
}

/// One line for `watch`, where rows change constantly and alignment is not worth the churn.
pub fn row_line(row: &WirelessRow) -> String {
    format!("{}  {}  {}", row.name, percent_label(row), row.status)
}

/// The aligned table `devices` prints.
pub fn print_rows(rows: &[WirelessRow]) {
    if rows.is_empty() {
        println!("没有发现接收器设备。运行 `batteryharbor doctor` 检查 hidraw 与 udev 权限。");
        return;
    }
    let identity_width = rows.iter().map(|row| row.id.len()).max().unwrap_or(0);
    let name_width = rows
        .iter()
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    for row in rows {
        println!(
            "{:<identity_width$}  {:<name_width$}  {:>4}  {}",
            row.id,
            row.name,
            percent_label(row),
            row.status,
        );
    }
}

/// `CachyOS Linux 7.3.6-3-cachyos`, from the two files that actually say so.
pub fn os_description() -> String {
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    let pretty = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let value = line.strip_prefix("PRETTY_NAME=")?;
                Some(value.trim().trim_matches('"').to_string())
            })
        });
    match (pretty, kernel.is_empty()) {
        (Some(pretty), false) => format!("{pretty} {kernel}"),
        (Some(pretty), true) => pretty,
        (None, false) => format!("Linux {kernel}"),
        (None, true) => "Linux".to_string(),
    }
}
