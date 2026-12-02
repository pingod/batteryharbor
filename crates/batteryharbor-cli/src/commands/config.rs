//! `batteryharbor config`: read and write the persisted store.
//!
//! Linux has no `defaults` command. The engine's keys are the macOS ones (`ReportInterval`,
//! `MappedDevices`, …), stored as one JSON object at `$XDG_STATE_HOME/batteryharbor/state.json`.
//! Values are JSON, so `config set ReportInterval 1800` stores a number and
//! `config set MappedDevices '{"…":true}'` stores an object.

use batteryharbor_engine::{JsonPreferenceValues, PreferenceValues};
use serde_json::{Value, json};

use crate::error::{CliError, CliResult};
use crate::output::print_json;
use crate::state;

pub fn path(as_json: bool) -> CliResult {
    let path = state::state_path()?;
    if as_json {
        print_json(&json!({ "path": path.display().to_string() }))?;
    } else {
        println!("{}", path.display());
    }
    Ok(())
}

pub fn list(as_json: bool) -> CliResult {
    let (path, values) = load()?;
    let keys = [
        batteryharbor_engine::keys::INTERVAL,
        batteryharbor_engine::keys::AUTO_START,
        batteryharbor_engine::keys::MAPPED,
        batteryharbor_engine::keys::KNOWN,
        batteryharbor_engine::keys::SAMPLES,
        batteryharbor_engine::keys::HIDDEN,
        batteryharbor_engine::keys::DELETED,
        batteryharbor_engine::keys::DEVICE_NAMES,
    ];
    if as_json {
        let mut map = serde_json::Map::new();
        for key in keys {
            if let Some(value) = values.get(key) {
                map.insert(key.to_string(), value);
            }
        }
        print_json(&json!({ "path": path.display().to_string(), "values": map }))?;
    } else {
        println!("# {}", path.display());
        for key in keys {
            match values.get(key) {
                Some(value) => println!("{key} = {}", compact(&value)),
                None => println!("{key} = (unset)"),
            }
        }
    }
    Ok(())
}

pub fn get(key: &str, as_json: bool) -> CliResult {
    let (_, values) = load()?;
    let value = values.get(key).ok_or_else(|| {
        CliError::not_found(format!(
            "没有设置 {key}；用 `batteryharbor config list` 查看"
        ))
    })?;
    if as_json {
        print_json(&json!({ "key": key, "value": value }))?;
    } else {
        println!("{}", compact(&value));
    }
    Ok(())
}

pub fn set(key: &str, raw: &str) -> CliResult {
    let value: Value = serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()));
    let (path, values) = load()?;
    values.set(key, Some(value));
    println!("{key} 已写入 {}", path.display());
    Ok(())
}

pub fn unset(key: &str) -> CliResult {
    let (path, values) = load()?;
    values.set(key, None);
    println!("{key} 已从 {} 移除", path.display());
    Ok(())
}

fn load() -> CliResult<(std::path::PathBuf, JsonPreferenceValues)> {
    let path = state::state_path()?;
    let values = JsonPreferenceValues::load(&path)
        .map_err(|error| CliError::failure(format!("无法读取 {}：{error}", path.display())))?;
    Ok((path, values))
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "?".to_string())
}
