//! JSON and table rendering shared by the subcommands.

use batteryharbor_engine::WirelessRow;
use serde_json::Value;

use crate::error::{CliError, CliResult};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn print_json(value: &Value) -> CliResult {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| CliError::failure(format!("无法序列化 JSON：{error}")))?;
    println!("{text}");
    Ok(())
}

/// One row in the same shape every command uses, so a script reads `devices`, `watch` and
/// `dump` with one parser. Defined in `batteryharbor-status` so the daemon and the GUI write
/// exactly the same fields.
pub fn row_json(row: &WirelessRow) -> Value {
    batteryharbor_status::json::wireless_row(row)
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
