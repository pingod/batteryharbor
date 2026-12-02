//! AULA keyboards: the F75 (19-byte vendor frame) and the SC580 (33-byte MS.ini getter).

use crate::reading::BatteryReading;

/// F75: a 19-byte read-only request, answered in report 0x13 with a checksum at byte 18.
pub mod f75 {
    use super::BatteryReading;

    pub const REPORT_ID: u8 = 0x13;

    pub fn query() -> Vec<u8> {
        let mut packet = vec![0u8; 19];
        packet[0] = 0x4a;
        packet[18] = 0x5d;
        packet
    }

    pub fn decode(report: Option<&[u8]>, report_id: u8) -> Option<BatteryReading> {
        if report_id != REPORT_ID {
            return None;
        }
        let payload = strip_report_id(report?, report_id)?;
        if payload.len() != 19 {
            return None;
        }
        if payload[0] & 0x7f != 0x4a || payload[1] != 1 || payload[2] != 0 || payload[3] != 2 {
            return None;
        }
        let mut sum = u32::from(report_id);
        for value in &payload[..18] {
            sum += u32::from(*value);
        }
        if sum as u8 != payload[18] {
            return None;
        }
        // Cable mode pins the reported level at 100; expose the state without a level.
        if payload[5] == 0x10 {
            return Some(BatteryReading {
                percent: None,
                charging: Some(true),
                ..BatteryReading::default()
            });
        }
        if payload[5] != 1 || !(1..=100).contains(&payload[4]) {
            return None;
        }
        Some(BatteryReading::new(Some(payload[4])))
    }

    fn strip_report_id(report: &[u8], report_id: u8) -> Option<&[u8]> {
        if report.len() == 20 && report[0] == report_id {
            Some(&report[1..])
        } else {
            Some(report)
        }
    }
}

/// SC580: the official MS.ini `Identify=M137` getter, echoed with the request sequence.
pub mod sc580 {
    use super::BatteryReading;

    pub fn query(sequence: u8) -> Vec<u8> {
        let mut packet = vec![0u8; 33];
        packet[0] = 0x0f;
        packet[1] = 1;
        packet[2] = 0x30;
        packet[4] = sequence;
        packet[5] = 1;
        packet
    }

    pub fn decode(report: Option<&[u8]>, sequence: u8) -> Option<BatteryReading> {
        let payload = report?;
        if payload.len() != 33 {
            return None;
        }
        if payload[0] != 0x0f
            || payload[1] != 1
            || payload[2] != 0x30
            || payload[3] != 0
            || payload[4] != sequence
        {
            return None;
        }
        // Official MS.ini Identify=M137. The getter returns 26 bytes at offset 7.
        if &payload[7..11] != b"M137" || payload[18] > 100 || payload[19] > 1 {
            return None;
        }
        Some(BatteryReading {
            percent: Some(payload[18]),
            charging: Some(payload[19] == 1),
            full: Some(payload[18] == 100 && payload[19] == 0),
            ..BatteryReading::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f75_query_is_the_documented_read_only_request() {
        let query = f75::query();
        assert_eq!(query.len(), 19);
        assert_eq!(query[0], 0x4a);
        assert_eq!(query[18], 0x5d);
    }

    #[test]
    fn f75_decodes_the_captured_reply() {
        // Captured F75 reply from the sanshoku spec: 97 percent on battery.
        let reply: [u8; 20] = [
            0x13, 0x4a, 1, 0, 2, 0x61, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xc2,
        ];
        assert_eq!(f75::decode(Some(&reply), 0x13).unwrap().percent, Some(97));
        // The payload without the report ID decodes the same.
        assert_eq!(
            f75::decode(Some(&reply[1..]), 0x13).unwrap().percent,
            Some(97)
        );

        let mut echoed = reply;
        echoed[1] = 0xca;
        echoed[19] = 0x42;
        assert!(f75::decode(Some(&echoed), 0x13).is_some(), "high-bit echo");
    }

    #[test]
    fn f75_cable_placeholder_is_a_state_not_a_percentage() {
        let reply: [u8; 20] = [
            0x13, 0x4a, 1, 0, 2, 100, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xd4,
        ];
        let cable = f75::decode(Some(&reply), 0x13).unwrap();
        assert_eq!(cable.percent, None);
        assert_eq!(cable.charging, Some(true));
    }

    #[test]
    fn f75_rejects_corruption_truncation_and_unknown_states() {
        let mut reply: [u8; 20] = [
            0x13, 0x4a, 1, 0, 2, 0x61, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xc2,
        ];
        reply[19] = reply[19].wrapping_add(1);
        assert_eq!(f75::decode(Some(&reply), 0x13), None, "corrupt checksum");
        assert_eq!(f75::decode(Some(&reply[..6]), 0x13), None, "short report");
        assert_eq!(f75::decode(Some(&reply), 0x10), None, "wrong report ID");

        let mut zero = reply;
        zero[5] = 0;
        zero[6] = 1;
        zero[19] = 0x61;
        assert_eq!(f75::decode(Some(&zero), 0x13), None, "unavailable zero");

        let mut unknown = reply;
        unknown[5] = 97;
        unknown[6] = 2;
        unknown[19] = 0xc3;
        assert_eq!(
            f75::decode(Some(&unknown), 0x13),
            None,
            "unknown power state"
        );
    }

    #[test]
    fn sc580_query_is_the_official_getter() {
        let query = sc580::query(42);
        assert_eq!(query.len(), 33);
        assert_eq!(&query[..7], &[0x0f, 1, 0x30, 0, 42, 1, 0]);
    }

    #[test]
    fn sc580_decodes_percentage_and_charging() {
        let mut reply = sc580::query(42);
        reply[7..11].copy_from_slice(b"M137");
        reply[18] = 83;
        assert_eq!(sc580::decode(Some(&reply), 42).unwrap().percent, Some(83));
        reply[19] = 1;
        assert_eq!(
            sc580::decode(Some(&reply), 42).unwrap().charging,
            Some(true)
        );
        assert_eq!(sc580::decode(Some(&reply), 41), None, "stale sequence");
    }

    #[test]
    fn sc580_rejects_bad_responses() {
        let mut reply = sc580::query(42);
        reply[7..11].copy_from_slice(b"M137");
        reply[18] = 83;
        reply[3] = 1;
        assert_eq!(sc580::decode(Some(&reply), 42), None, "busy");
        reply[3] = 0;
        reply[7] = b'X';
        assert_eq!(sc580::decode(Some(&reply), 42), None, "wrong model");
        reply[7] = b'M';
        reply[18] = 255;
        assert_eq!(sc580::decode(Some(&reply), 42), None, "invalid level");
        reply[18] = 83;
        reply[19] = 2;
        assert_eq!(
            sc580::decode(Some(&reply), 42),
            None,
            "unknown charge state"
        );
        assert_eq!(sc580::decode(Some(&reply[..20]), 42), None, "short report");
    }
}
