//! North Edge / Nordic reference receivers (VID 0x1915), usage page 0xFFA0.
//!
//! A 32-byte feature report; request 0x15 reads the level at byte 9. Nothing about charge
//! state is exposed.

use crate::reading::BatteryReading;

pub const REPORT_ID: u8 = 0x15;

pub fn query() -> Vec<u8> {
    let mut packet = vec![0u8; 32];
    packet[0] = REPORT_ID;
    packet[3] = 0x01;
    packet
}

pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
    let report = report?;
    if report.len() < 10 {
        return None;
    }
    let payload = if report[0] != REPORT_ID && report.len() > 1 {
        &report[1..]
    } else {
        report
    };
    if payload.len() < 10 || payload[0] != REPORT_ID || payload[9] > 100 {
        return None;
    }
    Some(BatteryReading::new(Some(payload[9])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_request_is_a_32_byte_report() {
        let query = query();
        assert_eq!(query.len(), 32);
        assert_eq!(&query[..4], &[0x15, 0, 0, 1]);
        assert!(query[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_level_is_at_byte_nine() {
        let mut frame = [0u8; 32];
        frame[0] = 0x15;
        frame[9] = 64;
        let decoded = decode(Some(&frame)).unwrap();
        assert_eq!(decoded.percent, Some(64));
        assert_eq!(decoded.charging, None, "no charge state is reported");
    }

    #[test]
    fn levels_above_hundred_wrong_echoes_and_short_replies_are_rejected() {
        let mut frame = [0u8; 32];
        frame[0] = 0x15;
        frame[9] = 101;
        assert_eq!(decode(Some(&frame)), None, "level above 100");
        frame[9] = 64;
        frame[0] = 0x14;
        assert_eq!(decode(Some(&frame)), None, "wrong echo");
        assert_eq!(decode(Some(&frame[..8])), None, "short reply");
        assert_eq!(decode(None), None);
    }

    #[test]
    fn a_prefixed_report_id_is_stripped_once() {
        let mut frame = [0u8; 33];
        frame[0] = 0x99;
        frame[1] = 0x15;
        frame[10] = 64;
        assert_eq!(decode(Some(&frame)).unwrap().percent, Some(64));
    }
}
