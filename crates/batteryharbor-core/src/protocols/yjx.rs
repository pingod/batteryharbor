//! YJX / XUNSHE receivers: a 63-byte frame with an exact descriptor signature.

use crate::reading::BatteryReading;

/// The two transport signatures the receiver must declare. A shared USB identifier alone is
/// not enough: the vendor collection has to match byte for byte.
pub const INPUT_SIGNATURE: [u8; 9] = [0x06, 0xab, 0xff, 0x09, 0x00, 0xa1, 0x01, 0x85, 0xab];
pub const OUTPUT_SIGNATURE: [u8; 9] = [0x06, 0x01, 0xff, 0x09, 0x10, 0xa1, 0x01, 0x85, 0xf0];

pub fn descriptor_matches(descriptor: &[u8]) -> bool {
    contains(descriptor, &INPUT_SIGNATURE) && contains(descriptor, &OUTPUT_SIGNATURE)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

pub fn online_query() -> Vec<u8> {
    let mut packet = vec![0u8; 63];
    packet[0] = 0xed;
    packet[1] = 1;
    packet
}

pub fn battery_query() -> Vec<u8> {
    let mut packet = vec![0u8; 63];
    packet[..7].copy_from_slice(&[0x30, 0xa5, 0x0b, 0x2e, 1, 1, 1]);
    packet
}

pub fn decode(report: Option<&[u8]>, report_id: u8) -> Option<BatteryReading> {
    if report_id != 0xab && report_id != 0xf0 {
        return None;
    }
    let mut payload = report?;
    if payload.first() == Some(&report_id) {
        payload = &payload[1..];
    }
    if payload.len() < 9 || payload[0] != 0x30 || payload[7] > 100 || payload[8] > 1 {
        return None;
    }
    Some(BatteryReading {
        percent: Some(payload[7]),
        charging: Some(payload[8] == 1),
        full: Some(payload[7] == 100 && payload[8] == 0),
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_report_framing() {
        let frame = [0xab, 0x30, 0, 0, 0, 0, 0, 0, 46, 0];
        let decoded = decode(Some(&frame), 0xab).unwrap();
        assert_eq!(decoded.percent, Some(46));
        assert_eq!(decoded.charging, Some(false));
    }

    #[test]
    fn webhid_payload_without_report_id_charges() {
        let frame = [0xab, 0x30, 0, 0, 0, 0, 0, 0, 46, 1];
        assert_eq!(
            decode(Some(&frame[1..]), 0xf0).unwrap().charging,
            Some(true)
        );
    }

    #[test]
    fn out_of_range_and_unknown_flags_are_rejected() {
        let mut frame = [0xab, 0x30, 0, 0, 0, 0, 0, 0, 101, 0];
        assert_eq!(decode(Some(&frame), 0xab), None);
        frame[8] = 0;
        assert_eq!(decode(Some(&frame), 0xab).unwrap().percent, Some(0));
        frame[9] = 255;
        assert_eq!(decode(Some(&frame), 0xab), None);
        frame[9] = 0;
        assert_eq!(decode(Some(&frame[..8]), 0xab), None);
        assert_eq!(
            decode(Some(&frame), 5),
            None,
            "input reports are not battery"
        );
    }

    #[test]
    fn online_status_is_not_a_reading() {
        let frame = [0xab, 0xed, 0, 0, 0, 0, 0, 0, 46, 0];
        assert_eq!(decode(Some(&frame), 0xab), None);
    }

    #[test]
    fn other_firmware_framing_is_not_assumed_compatible() {
        let other = [0xaa, 0x30, 0xa5, 0x0b, 0x0a, 1, 1, 1, 46, 0];
        assert_eq!(decode(Some(&other), 0xab), None);
    }

    #[test]
    fn the_confirmed_descriptor_matches_and_an_empty_one_does_not() {
        let descriptor = [
            0x06, 0xab, 0xff, 0x09, 0x00, 0xa1, 0x01, 0x85, 0xab, 0x75, 0x08, 0x95, 0x10, 0x81,
            0x02, 0x06, 0x01, 0xff, 0x09, 0x10, 0xa1, 0x01, 0x85, 0xf0, 0x75, 0x08, 0x95, 0x3f,
            0x91, 0x02, 0xc0, 0xc0,
        ];
        assert!(descriptor_matches(&descriptor));
        assert!(!descriptor_matches(&[]));
    }

    #[test]
    fn battery_query_is_the_documented_read_only_command() {
        let query = battery_query();
        assert_eq!(query.len(), 63);
        assert_eq!(&query[..9], &[0x30, 0xa5, 0x0b, 0x2e, 1, 1, 1, 0, 0]);
        assert!(query[9..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn online_query_is_the_documented_read_only_request() {
        let query = online_query();
        assert_eq!(query.len(), 63);
        assert_eq!(&query[..3], &[0xed, 1, 0]);
        assert_eq!(query[62], 0);
    }
}
