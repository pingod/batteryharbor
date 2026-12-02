//! The JSON shape of one row, shared by `dump`, `display`, `ble` and the daemon.
//!
//! A script that reads `batteryharbor dump` should not have to know which command produced a
//! row, so the field names are defined once, here, and every writer uses them.

use batteryharbor_ble::BluetoothRow;
use batteryharbor_core::ddc::Reply;
use batteryharbor_core::reading::ChargeState;
use batteryharbor_display::DisplayRow;
use batteryharbor_engine::WirelessRow;
use serde_json::{Map, Value, json};

/// One 2.4 GHz row: identity, status, and the sample when there is one.
pub fn wireless_row(row: &WirelessRow) -> Value {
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

/// One Bluetooth row. `updated` is omitted when zero: BlueZ's own cache has no timestamp and
/// inventing one would claim a freshness that does not exist.
pub fn bluetooth_row(row: &BluetoothRow) -> Value {
    let mut map = Map::new();
    map.insert("id".into(), row.id.clone().into());
    map.insert("name".into(), row.name.clone().into());
    map.insert("category".into(), row.category.clone().into());
    map.insert("connected".into(), row.connected.into());
    map.insert("fresh".into(), row.fresh.into());
    map.insert("status".into(), row.status.clone().into());
    map.insert("source".into(), row.source.map_or(Value::Null, Value::from));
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
        if sample.updated > 0.0 {
            map.insert("updated".into(), sample.updated.into());
        }
    }
    Value::Object(map)
}

/// One display row, with the two controls and the reason each is missing when it is.
pub fn display_row(row: &DisplayRow) -> Value {
    let mut map = Map::new();
    map.insert("id".into(), row.id.clone().into());
    map.insert("name".into(), row.name.clone().into());
    map.insert("connector".into(), row.connector.clone().into());
    map.insert(
        "bus".into(),
        row.bus.clone().map_or(Value::Null, Value::from),
    );
    map.insert("connected".into(), row.connected.into());
    map.insert(
        "brightness".into(),
        row.brightness.map_or(Value::Null, reply),
    );
    map.insert("volume".into(), row.volume.map_or(Value::Null, reply));
    if let Some(error) = &row.brightness_error {
        map.insert("brightnessError".into(), error.clone().into());
    }
    if let Some(error) = &row.volume_error {
        map.insert("volumeError".into(), error.clone().into());
    }
    if let Some(error) = &row.access_error {
        map.insert("accessError".into(), error.clone().into());
    }
    map.insert("status".into(), row.status.clone().into());
    Value::Object(map)
}

/// A DDC reply as percent plus the raw units, so a script can act on either.
pub fn reply(reply: Reply) -> Value {
    json!({
        "percent": (reply.percent() * 10.0).round() / 10.0,
        "current": reply.current,
        "maximum": reply.maximum,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_reports_percent_and_raw_units() {
        let value = reply(Reply {
            current: 50,
            maximum: 100,
        });
        assert_eq!(value["percent"], 50.0);
        assert_eq!(value["current"], 50);
        assert_eq!(value["maximum"], 100);
    }
}
