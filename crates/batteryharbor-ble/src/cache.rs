//! The persisted `BluetoothBatteryCache` object.
//!
//! The macOS app kept `[identity: [field: Any]]` in `UserDefaults` under
//! `BluetoothBatteryCache`; this is the same shape in JSON, so an existing state file keeps
//! working and a hand-written one is readable. The cache exists because a peripheral that is
//! asleep cannot be asked: its last known level is the only honest answer, as long as the row
//! says it is the last known level.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::gatt::GattReading;
use crate::state::CachedEntry;

/// The state-file key, unchanged from the macOS app so a moved file still reads.
pub const KEY: &str = "BluetoothBatteryCache";

/// Every cached reading, keyed by the persisted identity (`bt:AA:BB:…`).
pub type Cache = BTreeMap<String, CachedEntry>;

/// Reads the cache object. A missing key, a non-object, or a malformed entry is skipped
/// rather than guessed at: a wrong cached percentage is worse than no row.
pub fn load(value: Option<&Value>) -> Cache {
    let Some(Value::Object(entries)) = value else {
        return Cache::new();
    };
    let mut cache = Cache::new();
    for (identity, value) in entries {
        let Value::Object(fields) = value else {
            continue;
        };
        let percent = fields
            .get("percent")
            .and_then(Value::as_u64)
            .filter(|percent| *percent <= 100)
            .map(|percent| percent as u8);
        let updated = fields
            .get("updated")
            .and_then(Value::as_f64)
            .filter(|stamp| stamp.is_finite() && *stamp > 0.0);
        let entry = CachedEntry {
            name: text(fields, "name"),
            category: text(fields, "category"),
            percent,
            charging: fields.get("charging").and_then(Value::as_bool),
            full: fields.get("full").and_then(Value::as_bool),
            updated: updated.unwrap_or(0.0),
        };
        if entry.name.is_none() && entry.percent.is_none() && entry.updated == 0.0 {
            continue;
        }
        cache.insert(identity.clone(), entry);
    }
    cache
}

/// The JSON value the state file stores. Only the fields the row model reads are written, so
/// the file stays small and a reader cannot depend on more than it gets.
pub fn store(cache: &Cache) -> Value {
    let mut entries = Map::new();
    for (identity, entry) in cache {
        let mut fields = Map::new();
        if let Some(name) = &entry.name {
            fields.insert("name".into(), Value::from(name.clone()));
        }
        if let Some(category) = &entry.category {
            fields.insert("category".into(), Value::from(category.clone()));
        }
        if let Some(percent) = entry.percent {
            fields.insert("percent".into(), Value::from(percent));
        }
        if let Some(charging) = entry.charging {
            fields.insert("charging".into(), Value::from(charging));
        }
        if let Some(full) = entry.full {
            fields.insert("full".into(), Value::from(full));
        }
        if entry.updated > 0.0 {
            fields.insert("updated".into(), Value::from(entry.updated));
        }
        entries.insert(identity.clone(), Value::Object(fields));
    }
    Value::Object(entries)
}

/// Records a fresh GATT reading, following the macOS rules: the first name seen sticks (a
/// model name from 0x2A24 must not replace the user-recognisable alias), and `full` is
/// derived rather than trusted.
pub fn record(
    cache: &mut Cache,
    identity: &str,
    name: Option<&str>,
    category: &str,
    reading: &GattReading,
    now: f64,
) {
    let entry = cache
        .entry(identity.to_string())
        .or_insert_with(|| CachedEntry {
            name: None,
            category: None,
            percent: None,
            charging: None,
            full: None,
            updated: 0.0,
        });
    if entry.name.is_none() {
        entry.name = name.map(str::to_string);
    }
    entry.category = Some(category.to_string());
    entry.percent = Some(reading.percent);
    entry.charging = Some(
        reading
            .time_status
            .as_ref()
            .is_some_and(|status| status.charging),
    );
    entry.full = Some(reading.percent == 100);
    entry.updated = now;
}

/// The BlueZ `Icon` hint as one of the category names the row model and the macOS UI share.
/// BlueZ documents a handful of freedesktop names; anything else is an accessory.
pub fn category_from_icon(icon: Option<&str>) -> &'static str {
    match icon.unwrap_or("") {
        "input-keyboard" => "Keyboard",
        "input-mouse" => "Mouse",
        "input-gaming" => "Gamepad",
        "input-tablet" => "Trackpad",
        "audio-headset" | "audio-headphones" => "Headset",
        "audio-card" => "Speaker",
        "phone" => "Phone",
        "computer" => "System",
        _ => "Accessory",
    }
}

fn text(fields: &Map<String, Value>, key: &str) -> Option<String> {
    fields
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reading(percent: u8) -> GattReading {
        GattReading {
            percent,
            time_status: None,
            model: None,
        }
    }

    #[test]
    fn a_stored_cache_round_trips() {
        let mut cache = Cache::new();
        record(
            &mut cache,
            "bt:AA",
            Some("Keyboard"),
            "Keyboard",
            &reading(72),
            1000.0,
        );
        let value = store(&cache);
        assert_eq!(load(Some(&value)), cache);
    }

    #[test]
    fn an_impossible_cached_percentage_is_dropped() {
        let value = json!({ "bt:AA": { "percent": 150, "updated": 1000.0 } });
        let cache = load(Some(&value));
        assert_eq!(cache["bt:AA"].percent, None);
    }

    #[test]
    fn malformed_entries_are_skipped_not_guessed() {
        let value = json!({
            "bt:AA": "nonsense",
            "bt:BB": { "percent": "80" },
            "bt:CC": {},
        });
        assert!(load(Some(&value)).is_empty());
    }

    #[test]
    fn recording_keeps_the_first_name_and_derives_full() {
        let mut cache = Cache::new();
        record(
            &mut cache,
            "bt:AA",
            Some("Keychron K3"),
            "Keyboard",
            &reading(99),
            1000.0,
        );
        record(
            &mut cache,
            "bt:AA",
            Some("Model Name"),
            "Keyboard",
            &reading(100),
            2000.0,
        );
        let entry = &cache["bt:AA"];
        assert_eq!(entry.name.as_deref(), Some("Keychron K3"));
        assert_eq!(entry.percent, Some(100));
        assert_eq!(entry.full, Some(true));
        assert_eq!(entry.updated, 2000.0);
    }

    #[test]
    fn icons_map_to_the_shared_category_names() {
        assert_eq!(category_from_icon(Some("input-keyboard")), "Keyboard");
        assert_eq!(category_from_icon(Some("audio-headset")), "Headset");
        assert_eq!(category_from_icon(Some("unknown-thing")), "Accessory");
        assert_eq!(category_from_icon(None), "Accessory");
    }
}
