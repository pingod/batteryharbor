//! Logitech HID++ 2.0: the envelope, the error frame, and the battery features.

use crate::reading::BatteryReading;

/// HID++ 2.0 reports a failed request with this pseudo feature index instead of staying silent.
pub const ERROR_FEATURE: u8 = 0x8f;

/// Sub-ID echoed in both the request and the error frame.
pub fn sub_id(function: u8) -> u8 {
    (function << 4) | 0x0d
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub slot: usize,
    pub feature: usize,
    pub function: usize,
    pub payload: Vec<u8>,
}

pub fn envelope(report: Option<&[u8]>, report_id: u8) -> Option<Envelope> {
    if report_id != 0x10 && report_id != 0x11 {
        return None;
    }
    let mut payload = report?;
    if payload.first() == Some(&report_id) {
        payload = &payload[1..];
    }
    let minimum = if report_id == 0x10 { 6 } else { 19 };
    if payload.len() < minimum {
        return None;
    }
    Some(Envelope {
        slot: usize::from(payload[0]),
        feature: usize::from(payload[1]),
        function: usize::from(payload[2]),
        payload: payload[3..].to_vec(),
    })
}

/// True when `report` is the error answer to the request identified by `slot` + `sub_id`.
/// Matching the sub-ID keeps a stale error for a different request from cancelling a good one.
pub fn is_error(report: &[u8], slot: u8, sub_id: u8) -> bool {
    for id in [0x10u8, 0x11u8] {
        let Some(envelope) = envelope(Some(report), id) else {
            continue;
        };
        if envelope.slot != usize::from(slot) || envelope.feature != usize::from(ERROR_FEATURE) {
            continue;
        }
        let Some(code) = envelope.payload.first() else {
            continue;
        };
        return *code == sub_id;
    }
    false
}

/// Device type from feature 0x0005. Unknown types become "Accessory" rather than being
/// dropped: a reading that decoded correctly is still worth showing.
pub fn category_for_type(kind: u8) -> &'static str {
    match kind {
        0 | 2 => "Keyboard", // keyboard, numpad
        3 | 5 => "Mouse",    // mouse, trackball
        4 => "Trackpad",
        9 => "Receiver",
        _ => "Accessory", // remote, touchscreen, presenter, future types
    }
}

/// Battery level status flags shared by 0x1000 and 0x1004.
/// 0 discharging, 1 charging, 2 charging (nearly full), 3 full, 4 charging (slow),
/// 5..7 error states that carry no usable level.
pub fn is_charging(status: u8) -> bool {
    matches!(status, 1 | 2 | 4)
}

pub fn is_full(status: u8) -> bool {
    status == 3
}

pub fn is_error_status(status: u8) -> bool {
    status >= 5
}

pub fn decode_battery(payload: Option<&[u8]>, feature: u16) -> Option<BatteryReading> {
    let payload = payload?;
    if payload.len() < 3 || (feature != 0x1004 && feature != 0x1000) {
        return None;
    }
    let status = payload[2];
    if payload[0] > 100 || is_error_status(status) {
        return None;
    }
    if feature == 0x1004 && payload[0] == 0 && payload[1] != 0 {
        return None;
    }
    // 0x1000 uses zero for an unavailable level: never publish a fictitious empty battery.
    if feature == 0x1000 && payload[0] == 0 {
        return None;
    }
    Some(BatteryReading {
        percent: Some(payload[0]),
        charging: Some(is_charging(status)),
        full: Some(is_full(status)),
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_battery_feature_decodes_level_and_state() {
        let reading = decode_battery(Some(&[94, 8, 0]), 0x1004).unwrap();
        assert_eq!(reading.percent, Some(94));
        assert_eq!(
            decode_battery(Some(&[94, 8, 1]), 0x1004).unwrap().charging,
            Some(true)
        );
        assert_eq!(decode_battery(Some(&[255, 8, 0]), 0x1004), None);
        assert_eq!(
            decode_battery(Some(&[40, 8, 4]), 0x1004).unwrap().charging,
            Some(true)
        );
    }

    #[test]
    fn zero_means_unavailable_not_empty() {
        assert_eq!(
            decode_battery(Some(&[0, 8, 0]), 0x1000),
            None,
            "legacy unknown"
        );
        assert_eq!(
            decode_battery(Some(&[0, 8, 0]), 0x1004),
            None,
            "discrete-only zero"
        );
    }

    #[test]
    fn an_error_frame_is_never_battery_data() {
        assert_eq!(decode_battery(Some(&[0x00, 0x0d, 0x08]), 0x1004), None);
    }

    #[test]
    fn charging_status_coverage() {
        assert_eq!(
            decode_battery(Some(&[50, 8, 1]), 0x1004).unwrap().charging,
            Some(true)
        );
        assert_eq!(
            decode_battery(Some(&[50, 8, 2]), 0x1004).unwrap().charging,
            Some(true)
        );
        assert_eq!(
            decode_battery(Some(&[100, 8, 3]), 0x1004).unwrap().full,
            Some(true)
        );
        assert_eq!(
            decode_battery(Some(&[50, 8, 4]), 0x1004).unwrap().charging,
            Some(true)
        );
        assert_eq!(
            decode_battery(Some(&[50, 8, 0]), 0x1004).unwrap().charging,
            Some(false)
        );
        assert_eq!(
            decode_battery(Some(&[50, 8, 6]), 0x1004),
            None,
            "temperature fault"
        );
        assert_eq!(
            decode_battery(Some(&[50, 8, 7]), 0x1004),
            None,
            "charge fault"
        );
    }

    #[test]
    fn a_captured_g304_reply_on_the_legacy_feature_decodes() {
        let decoded = decode_battery(Some(&[0x5a, 0x32, 0x00]), 0x1000).unwrap();
        assert_eq!(decoded.percent, Some(90));
        assert_eq!(decoded.charging, Some(false));
        assert_eq!(decoded.full, Some(false));
    }

    #[test]
    fn native_framing() {
        let frame: [u8; 20] = [
            0x11, 1, 6, 0x1d, 94, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let parsed = envelope(Some(&frame), 0x11).unwrap();
        assert_eq!(parsed.slot, 1);
        assert_eq!(parsed.feature, 6);
        assert_eq!(parsed.function, 0x1d);
        assert_eq!(envelope(Some(&frame[..4]), 0x11), None, "incomplete HID++");
    }

    #[test]
    fn an_empty_slot_error_frame_is_recognised() {
        let error = [0x10, 0x01, 0x8f, 0x00, 0x0d, 0x08, 0x00];
        assert!(is_error(&error, 1, sub_id(0)));
        assert!(!is_error(&error, 2, sub_id(0)), "another slot's error");
        assert!(!is_error(&error, 1, sub_id(1)), "another request's error");

        let answer = [0x10, 0x01, 0x00, 0x0d, 0x01, 0x00, 0x00];
        assert!(!is_error(&answer, 1, sub_id(0)), "a normal answer");
        assert!(!is_error(&[0x10, 0x01], 1, sub_id(0)), "a short frame");
    }

    #[test]
    fn device_type_categories() {
        assert_eq!(category_for_type(0), "Keyboard");
        assert_eq!(category_for_type(2), "Keyboard");
        assert_eq!(category_for_type(3), "Mouse");
        assert_eq!(category_for_type(4), "Trackpad");
        assert_eq!(category_for_type(5), "Mouse");
        assert_eq!(category_for_type(1), "Accessory");
        assert_eq!(category_for_type(0xff), "Accessory");
    }
}
