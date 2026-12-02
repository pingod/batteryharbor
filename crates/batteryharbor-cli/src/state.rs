//! XDG locations for the preference store and the config file.
//!
//! `$XDG_STATE_HOME/batteryharbor/state.json` holds everything the engine persists (the
//! macOS app's `ReportInterval`, `MappedDevices`, `CachedReadings`, …). `$XDG_CONFIG_HOME`
//! would be the right home for user-edited settings; until there are any, the config command
//! reads and writes the same JSON store so there is one file to back up.

use std::path::PathBuf;

use crate::error::{CliError, CliResult};

pub fn state_path() -> CliResult<PathBuf> {
    let base = match std::env::var_os("XDG_STATE_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => home()?.join(".local/state"),
    };
    Ok(base.join("batteryharbor/state.json"))
}

fn home() -> CliResult<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| CliError::failure("HOME 未设置，无法定位状态文件；请设置 XDG_STATE_HOME"))
}
