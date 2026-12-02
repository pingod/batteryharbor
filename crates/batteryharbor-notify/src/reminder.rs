//! Persisted reminder state and the notification text.
//!
//! The policy itself lives in `batteryharbor-core::reminder` and is shared with the GUI. This
//! module is only the JSON shape it is stored in and the wording of the notice, kept together
//! so the daemon, the CLI test command and the GUI cannot drift apart.

use batteryharbor_core::reminder::{ReminderDevice, ReminderRecord, ReminderState};
use serde_json::{Map, Value, json};

use crate::Notification;

/// The macOS keys: the persisted episode state, the threshold, and the user's intent.
pub const STATE_KEY: &str = "ChargeReminderState";
pub const THRESHOLD_KEY: &str = "ChargeReminderThreshold";
pub const ENABLED_KEY: &str = "SystemNotificationsEnabled";
pub const DEFAULT_THRESHOLD: u8 = 20;

/// Whether low-battery notifications are wanted. Intent only: a desktop with no notification
/// daemon still has this on, and the daemon reports the delivery failure separately.
pub fn enabled(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(enabled)) => *enabled,
        Some(Value::Number(number)) => number.as_i64().is_some_and(|value| value != 0),
        _ => false,
    }
}

/// The stored threshold, clamped to a percentage. A zero or missing value is the default.
pub fn threshold(value: Option<&Value>) -> u8 {
    value
        .and_then(Value::as_u64)
        .filter(|value| (1..=100).contains(value))
        .map_or(DEFAULT_THRESHOLD, |value| value as u8)
}

/// Reads the stored state. A malformed object is an empty state rather than an error: losing
/// the "already reminded" records is harmless, refusing to start is not.
pub fn load_state(value: Option<&Value>) -> ReminderState {
    let Some(Value::Object(map)) = value else {
        return ReminderState::default();
    };
    let threshold = map
        .get("threshold")
        .and_then(Value::as_u64)
        .filter(|value| (1..=100).contains(value))
        .map(|value| value as u8);
    let mut records = std::collections::BTreeMap::new();
    if let Some(Value::Object(saved)) = map.get("records") {
        for (id, record) in saved {
            let Value::Object(fields) = record else {
                continue;
            };
            let Some(at) = fields.get("lastNotifiedAt").and_then(Value::as_f64) else {
                continue;
            };
            let Some(percent) = fields.get("lastNotifiedPercent").and_then(Value::as_i64) else {
                continue;
            };
            records.insert(
                id.clone(),
                ReminderRecord {
                    last_notified_at: at,
                    last_notified_percent: percent as i32,
                },
            );
        }
    }
    ReminderState { threshold, records }
}

/// The JSON value stored under [`STATE_KEY`]. Field names match the Swift `Codable` shape.
pub fn store_state(state: &ReminderState) -> Value {
    let records: Map<String, Value> = state
        .records
        .iter()
        .map(|(id, record)| {
            (
                id.clone(),
                json!({
                    "lastNotifiedAt": record.last_notified_at,
                    "lastNotifiedPercent": record.last_notified_percent,
                }),
            )
        })
        .collect();
    let mut map = Map::new();
    if let Some(threshold) = state.threshold {
        map.insert("threshold".into(), Value::from(threshold));
    }
    map.insert("records".into(), Value::Object(records));
    Value::Object(map)
}

/// The one notification a low device gets. The body states the fact (the level and the
/// threshold) and never an instruction, and an approximate reading is marked as such.
pub fn notification_for(device: &ReminderDevice, threshold: u8) -> Notification {
    let mut body = format!(
        "电量 {}{}%，低于 {}% 提醒阈值",
        if device.approximate { "≈" } else { "" },
        device.percent,
        threshold
    );
    if let Some(detail) = device.detail.as_deref().filter(|detail| !detail.is_empty()) {
        body.push_str(" · ");
        body.push_str(detail);
    }
    Notification::new(format!("{} 电量偏低", device.name), body)
        .with_urgency(crate::Urgency::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryharbor_core::reminder::ReminderRecord;

    #[test]
    fn a_stored_state_round_trips() {
        let state = ReminderState {
            threshold: Some(25),
            records: std::collections::BTreeMap::from([(
                "batteryharbor.3554:fa09:1-2.1:0".to_string(),
                ReminderRecord {
                    last_notified_at: 1_700_000_000.0,
                    last_notified_percent: 12,
                },
            )]),
        };
        let value = store_state(&state);
        assert_eq!(load_state(Some(&value)), state);
    }

    #[test]
    fn a_malformed_state_is_empty_rather_than_an_error() {
        assert_eq!(load_state(Some(&json!("nope"))), ReminderState::default());
        assert_eq!(
            load_state(Some(&json!({ "threshold": 500, "records": [] }))),
            ReminderState::default()
        );
    }

    #[test]
    fn the_body_marks_an_approximate_reading() {
        let mut device = ReminderDevice::new("id", "MX Master", 15);
        device.approximate = true;
        let notification = notification_for(&device, 20);
        assert_eq!(notification.summary, "MX Master 电量偏低");
        assert_eq!(notification.body, "电量 ≈15%，低于 20% 提醒阈值");
    }

    #[test]
    fn the_detail_is_appended_when_present() {
        let mut device = ReminderDevice::new("id", "AirPods", 10);
        device.detail = Some("L 80% · R 75% · 盒 10%".to_string());
        let notification = notification_for(&device, 20);
        assert!(notification.body.ends_with("· L 80% · R 75% · 盒 10%"));
    }
}
