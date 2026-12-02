//! The rules behind the low-battery notification.
//!
//! Kept pure: no configuration store, no notification backend, no clock. The engine feeds it
//! current readings and the notification layer only turns its decisions into desktop
//! notifications.

use std::collections::BTreeMap;

/// How far above the threshold a device must recover before it can be reminded again.
/// Without this dead band a reading that oscillates around 20 % would notify repeatedly.
pub const HYSTERESIS: u8 = 5;
/// While a device remains low and unplugged, allow one reminder per day. This is the
/// difference between a reminder and a nag.
pub const REPEAT_INTERVAL: f64 = 24.0 * 60.0 * 60.0;

/// One device as the reminder policy sees it. `is_available` is false when the row is
/// offline, stale or has no usable current reading; those rows must never trigger a
/// notification even if their cached percentage is low.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderDevice {
    pub id: String,
    pub name: String,
    pub percent: i32,
    pub approximate: bool,
    /// `None` means the protocol cannot report charge state; the caller still gets a factual
    /// low-battery notice, because otherwise most 2.4G devices would never be covered.
    pub charging: Option<bool>,
    pub full: Option<bool>,
    pub detail: Option<String>,
    pub is_available: bool,
}

impl ReminderDevice {
    pub fn new(id: impl Into<String>, name: impl Into<String>, percent: i32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            percent,
            approximate: false,
            charging: None,
            full: None,
            detail: None,
            is_available: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReminderRecord {
    pub last_notified_at: f64,
    pub last_notified_percent: i32,
}

/// Persisted per-device episode state. Keeping this in the core makes the one thing that can
/// go wrong across launches — forgetting that a device was already reminded — testable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReminderState {
    pub threshold: Option<u8>,
    pub records: BTreeMap<String, ReminderRecord>,
}

impl ReminderState {
    /// Drop records for devices the user deleted. Kept separate from evaluation because a
    /// temporarily offline device must keep its record and not be reminded again on wake.
    pub fn prune(&mut self, keeping: &[&str]) {
        self.records.retain(|id, _| keeping.contains(&id.as_str()));
    }
}

/// Returns the devices that should receive a notification at `now`, updating `state` in
/// place. A device is included when it is available, below `threshold`, not explicitly
/// charging/full, and has no record newer than `repeat_interval`.
pub fn evaluate(
    devices: &[ReminderDevice],
    threshold: u8,
    state: &mut ReminderState,
    now: f64,
    repeat_interval: f64,
) -> Vec<ReminderDevice> {
    let threshold = threshold.clamp(1, 100);

    // A threshold change starts a fresh policy episode. Otherwise raising 20 -> 30 would
    // silently suppress devices already reminded under the old threshold, and lowering
    // 30 -> 20 would keep records for devices that are no longer low.
    if state.threshold != Some(threshold) {
        state.records.clear();
        state.threshold = Some(threshold);
    }

    let mut due = Vec::new();
    for device in devices {
        if !device.is_available || !(0..=100).contains(&device.percent) {
            continue;
        }

        // Full or comfortably recovered: re-arm this device for its next low episode.
        if device.full == Some(true)
            || device.percent >= i32::from(threshold) + i32::from(HYSTERESIS)
        {
            state.records.remove(&device.id);
            continue;
        }

        // At or above the threshold but inside the hysteresis band: not low, but keep the
        // existing record so a 19 -> 20 -> 19 wobble does not notify twice.
        if device.percent >= i32::from(threshold) {
            continue;
        }

        // Explicitly charging devices should not be told to charge.
        if device.charging == Some(true) {
            continue;
        }

        if let Some(record) = state.records.get(&device.id) {
            if now - record.last_notified_at < repeat_interval {
                continue;
            }
        }

        state.records.insert(
            device.id.clone(),
            ReminderRecord {
                last_notified_at: now,
                last_notified_percent: device.percent,
            },
        );
        due.push(device.clone());
    }
    due
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_000_000.0;

    fn device(percent: i32) -> ReminderDevice {
        ReminderDevice::new("device-1", "MX Master 3S", percent)
    }

    fn evaluate_one(
        device: ReminderDevice,
        threshold: u8,
        state: &mut ReminderState,
        now: f64,
    ) -> Vec<ReminderDevice> {
        evaluate(&[device], threshold, state, now, REPEAT_INTERVAL)
    }

    #[test]
    fn below_threshold_notifies() {
        let mut state = ReminderState::default();
        let due = evaluate_one(device(19), 20, &mut state, NOW);
        assert_eq!(due.len(), 1);
        assert_eq!(state.records["device-1"].last_notified_percent, 19);
    }

    #[test]
    fn at_threshold_does_not_notify() {
        let mut state = ReminderState::default();
        let due = evaluate_one(device(20), 20, &mut state, NOW);
        assert!(due.is_empty());
        assert!(state.records.is_empty());
    }

    #[test]
    fn a_charging_device_is_skipped_even_when_low() {
        let mut state = ReminderState::default();
        let mut low = device(8);
        low.charging = Some(true);
        assert!(evaluate_one(low, 20, &mut state, NOW).is_empty());
        assert!(!state.records.contains_key("device-1"));
    }

    #[test]
    fn unknown_charge_state_still_notifies() {
        let mut state = ReminderState::default();
        let mut low = device(8);
        low.charging = None;
        assert_eq!(evaluate_one(low, 20, &mut state, NOW).len(), 1);
    }

    #[test]
    fn a_full_device_does_not_notify_and_clears_its_record() {
        let mut state = ReminderState {
            threshold: Some(20),
            records: BTreeMap::from([(
                "device-1".to_string(),
                ReminderRecord {
                    last_notified_at: NOW,
                    last_notified_percent: 15,
                },
            )]),
        };
        let mut full = device(3);
        full.full = Some(true);
        assert!(evaluate_one(full, 20, &mut state, NOW).is_empty());
        assert!(!state.records.contains_key("device-1"));
    }

    #[test]
    fn an_unavailable_device_is_ignored_even_with_a_low_cached_reading() {
        let mut state = ReminderState::default();
        let mut offline = device(5);
        offline.is_available = false;
        assert!(evaluate_one(offline, 20, &mut state, NOW).is_empty());
        assert!(state.records.is_empty());
    }

    #[test]
    fn the_same_device_does_not_repeat_within_a_day() {
        let mut state = ReminderState::default();
        evaluate_one(device(15), 20, &mut state, NOW);
        let due = evaluate_one(device(14), 20, &mut state, NOW + 23.0 * 3600.0);
        assert!(due.is_empty());
        assert_eq!(state.records["device-1"].last_notified_percent, 15);
    }

    #[test]
    fn the_same_device_repeats_after_the_repeat_interval() {
        let mut state = ReminderState::default();
        evaluate_one(device(15), 20, &mut state, NOW);
        let due = evaluate_one(device(14), 20, &mut state, NOW + 24.0 * 3600.0);
        assert_eq!(due.len(), 1);
        assert_eq!(state.records["device-1"].last_notified_percent, 14);
    }

    #[test]
    fn recovery_above_the_hysteresis_rearms_the_device() {
        let mut state = ReminderState {
            threshold: Some(20),
            records: BTreeMap::from([(
                "device-1".to_string(),
                ReminderRecord {
                    last_notified_at: NOW,
                    last_notified_percent: 15,
                },
            )]),
        };
        evaluate_one(device(25), 20, &mut state, NOW);
        assert!(!state.records.contains_key("device-1"));
        assert_eq!(
            evaluate_one(device(15), 20, &mut state, NOW + 60.0).len(),
            1
        );
    }

    #[test]
    fn inside_the_hysteresis_band_keeps_the_record() {
        let mut state = ReminderState {
            threshold: Some(20),
            records: BTreeMap::from([(
                "device-1".to_string(),
                ReminderRecord {
                    last_notified_at: NOW,
                    last_notified_percent: 15,
                },
            )]),
        };
        evaluate_one(device(22), 20, &mut state, NOW);
        assert!(state.records.contains_key("device-1"));
        assert!(evaluate_one(device(19), 20, &mut state, NOW + 60.0).is_empty());
    }

    #[test]
    fn a_threshold_change_starts_a_fresh_episode() {
        let mut state = ReminderState::default();
        evaluate_one(device(15), 20, &mut state, NOW);
        assert_eq!(
            evaluate_one(device(15), 25, &mut state, NOW + 60.0).len(),
            1
        );
    }

    #[test]
    fn multiple_devices_are_independent() {
        let mut state = ReminderState::default();
        let devices = [
            ReminderDevice::new("a", "A", 10),
            ReminderDevice::new("b", "B", 12),
            ReminderDevice::new("c", "C", 40),
        ];
        let due = evaluate(&devices, 20, &mut state, NOW, REPEAT_INTERVAL);
        let ids: Vec<&str> = due.iter().map(|device| device.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert!(state.records.contains_key("a"));
        assert!(state.records.contains_key("b"));
        assert!(!state.records.contains_key("c"));
    }

    #[test]
    fn prune_keeps_only_existing_devices() {
        let mut state = ReminderState {
            threshold: None,
            records: BTreeMap::from([
                (
                    "kept".to_string(),
                    ReminderRecord {
                        last_notified_at: NOW,
                        last_notified_percent: 15,
                    },
                ),
                (
                    "deleted".to_string(),
                    ReminderRecord {
                        last_notified_at: NOW,
                        last_notified_percent: 10,
                    },
                ),
            ]),
        };
        state.prune(&["kept"]);
        assert!(state.records.contains_key("kept"));
        assert!(!state.records.contains_key("deleted"));
    }

    #[test]
    fn out_of_range_percentages_are_ignored() {
        let mut state = ReminderState::default();
        let devices = [
            ReminderDevice::new("a", "A", -1),
            ReminderDevice::new("b", "B", 101),
        ];
        assert!(evaluate(&devices, 20, &mut state, NOW, REPEAT_INTERVAL).is_empty());
        assert!(state.records.is_empty());
    }

    #[test]
    fn the_decision_carries_presentation_data() {
        let mut state = ReminderState::default();
        let mut low = device(15);
        low.approximate = true;
        low.detail = Some("L 80% · R 75% · 盒 15%".to_string());
        let due = evaluate_one(low, 20, &mut state, NOW);
        assert!(due[0].approximate);
        assert_eq!(due[0].detail.as_deref(), Some("L 80% · R 75% · 盒 15%"));
        assert_eq!(due[0].percent, 15);
    }
}
