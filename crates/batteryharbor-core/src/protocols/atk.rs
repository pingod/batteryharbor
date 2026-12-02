//! ATK keyboards (V75X) and the VGN S99 dongle that speaks the same frame.

use crate::reading::BatteryReading;

pub const REPORT_ID: u8 = 4;

/// ATK V75X speaks this over a 31-byte report; the VGN S99 dongle (same 320f:5088 ID,
/// same 0xFF1C/0x92 vendor collection) uses the identical frame in a 63-byte report.
pub fn query(sequence: u16) -> Vec<u8> {
    query_with_length(sequence, 31)
}

pub fn query_with_length(sequence: u16, length: usize) -> Vec<u8> {
    let mut packet = vec![0u8; length];
    packet[0] = (sequence & 0xff) as u8;
    packet[1] = (sequence >> 8) as u8;
    packet[2] = 0x1a;
    packet
}

pub fn decode(report: Option<&[u8]>, report_id: u8, sequence: u16) -> Option<BatteryReading> {
    decode_with_length(report, report_id, sequence, 31)
}

pub fn decode_with_length(
    report: Option<&[u8]>,
    report_id: u8,
    sequence: u16,
    length: usize,
) -> Option<BatteryReading> {
    if report_id != REPORT_ID {
        return None;
    }
    let mut payload = report?;
    if payload.len() == length + 1 && payload[0] == report_id {
        payload = &payload[1..];
    }
    if payload.len() != length
        || payload[0] != (sequence & 0xff) as u8
        || payload[1] != (sequence >> 8) as u8
        || payload[2] != 0x1a
        || payload[3] != 0
        || payload[4] != 0
        || payload[5] != 0
        || payload[6] != 0
        || payload[8] > 2
    {
        return None;
    }
    BatteryReading::from_level(payload[7], payload[8] == 1 || payload[8] == 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_getter_request_is_little_endian() {
        let query = query(0x7b01);
        assert_eq!(query.len(), 31);
        assert_eq!(&query[..3], &[1, 0x7b, 0x1a]);
    }

    #[test]
    fn a_published_charging_capture_decodes() {
        let mut frame = [0u8; 32];
        frame[0] = 4;
        frame[1] = 1;
        frame[2] = 0x7b;
        frame[3] = 0x1a;
        frame[8] = 60;
        frame[9] = 1;
        let decoded = decode(Some(&frame), 4, 0x7b01).unwrap();
        assert_eq!(decoded.percent, Some(60));
        assert_eq!(decoded.charging, Some(true));
        assert_eq!(decode(Some(&frame), 4, 0x7b02), None, "stale request id");
    }

    #[test]
    fn nonzero_offsets_and_impossible_levels_are_rejected() {
        let mut frame = [0u8; 32];
        frame[0] = 4;
        frame[1] = 1;
        frame[2] = 0x7b;
        frame[3] = 0x1a;
        frame[8] = 60;
        frame[4] = 1;
        assert_eq!(decode(Some(&frame), 4, 0x7b01), None, "nonzero offset");
        frame[4] = 0;
        frame[8] = 101;
        assert_eq!(decode(Some(&frame), 4, 0x7b01), None, "impossible battery");
        frame[8] = 60;
        frame[9] = 3;
        assert_eq!(decode(Some(&frame), 4, 0x7b01), None, "unknown power state");
    }

    #[test]
    fn the_vgn_dongle_uses_the_same_frame_in_a_63_byte_report() {
        let query31 = query(0x0102);
        let query63 = query_with_length(0x0102, 63);
        assert_eq!((query31.len(), query63.len()), (31, 63));
        assert_eq!(&query63[..3], &[0x02, 0x01, 0x1a]);

        let mut frame = [0u8; 64];
        frame[0] = 4;
        frame[1] = 0x02;
        frame[2] = 0x01;
        frame[3] = 0x1a;
        frame[8] = 0x64;
        let decoded = decode_with_length(Some(&frame), 4, 0x0102, 63).unwrap();
        assert_eq!(decoded.percent, Some(100));
        assert_eq!(decoded.charging, Some(false));

        frame[9] = 1;
        assert_eq!(
            decode_with_length(Some(&frame), 4, 0x0102, 63)
                .unwrap()
                .charging,
            Some(true)
        );
        frame[9] = 3;
        assert_eq!(decode_with_length(Some(&frame), 4, 0x0102, 63), None);
        assert_eq!(
            decode_with_length(Some(&frame), 4, 0x0103, 63),
            None,
            "stale sequence"
        );
    }

    #[test]
    fn a_missing_reply_is_not_a_reading() {
        assert_eq!(decode(None, 4, 1), None);
    }
}
