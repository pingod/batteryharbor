//! Endgame Gear (XM2w / OP1W), VID 0x3367, usage page 0xFF01, 64-byte feature report 0xA1.
//!
//! Byte 1 is a status code (0x01 valid, 0x03 busy, 0x07 unsupported, 0x08 asleep); the level
//! is at 16 and a millivolt value at 17/18. The first read only wakes the receiver, so callers
//! retry.

use crate::reading::BatteryReading;

pub const REPORT_ID: u8 = 0xb4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Valid = 0x01,
    Busy = 0x03,
    Unsupported = 0x07,
    Asleep = 0x08,
}

pub fn query() -> Vec<u8> {
    let mut packet = vec![0u8; 64];
    packet[0] = REPORT_ID;
    packet
}

fn payload(report: Option<&[u8]>, minimum: usize) -> Option<&[u8]> {
    let report = report?;
    if report.len() < minimum {
        return None;
    }
    let payload = if report[0] != REPORT_ID && report.len() > 1 {
        &report[1..]
    } else {
        report
    };
    if payload.len() < minimum || payload[0] != REPORT_ID {
        return None;
    }
    Some(payload)
}

pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
    let payload = payload(report, 18)?;
    if payload[1] != Status::Valid as u8 || payload[16] > 100 {
        return None;
    }
    // The status byte says valid, not whether the mouse is plugged in, so charge state
    // stays unknown rather than being guessed as "not charging".
    Some(BatteryReading::new(Some(payload[16])))
}

/// 2.5–5.0 V only; the receiver reports garbage outside that band.
pub fn voltage(report: Option<&[u8]>) -> Option<u16> {
    let payload = payload(report, 19)?;
    if payload[1] != Status::Valid as u8 {
        return None;
    }
    let millivolts = u16::from(payload[17]) | (u16::from(payload[18]) << 8);
    (2500..=5000).contains(&millivolts).then_some(millivolts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wake_up_command_is_the_report_id_alone() {
        let query = query();
        assert_eq!(query.len(), 64);
        assert_eq!(query[0], 0xb4);
        assert!(query[1..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_valid_status_reports_the_level_at_byte_16() {
        let mut frame = [0u8; 64];
        frame[0] = 0xb4;
        frame[1] = 0x01;
        frame[16] = 87;
        assert_eq!(decode(Some(&frame)).unwrap().percent, Some(87));
        // A feature read that prefixes another report-ID byte is stripped once.
        let mut prefixed = [0u8; 65];
        prefixed[0] = 0x99;
        prefixed[1] = 0xb4;
        prefixed[2] = 0x01;
        prefixed[17] = 87;
        assert_eq!(decode(Some(&prefixed)).unwrap().percent, Some(87));
    }

    #[test]
    fn the_millivolt_value_is_little_endian_at_17_and_18() {
        let mut frame = [0u8; 64];
        frame[0] = 0xb4;
        frame[1] = 0x01;
        frame[16] = 87;
        frame[17] = 0x10;
        frame[18] = 0x0e;
        assert_eq!(voltage(Some(&frame)), Some(3600));
        frame[18] = 0x20; // 0x2010 = 8208 mV, outside the receiver's band.
        assert_eq!(voltage(Some(&frame)), None);
        frame[18] = 0x0e;
        frame[1] = 0x08;
        assert_eq!(voltage(Some(&frame)), None, "asleep has no voltage");
    }

    #[test]
    fn asleep_busy_and_unsupported_statuses_are_not_readings() {
        let mut frame = [0u8; 64];
        frame[0] = 0xb4;
        frame[1] = 0x01;
        frame[16] = 87;
        for status in [Status::Asleep, Status::Busy, Status::Unsupported] {
            frame[1] = status as u8;
            assert_eq!(decode(Some(&frame)), None, "status {status:?}");
        }
    }

    #[test]
    fn impossible_levels_short_replies_and_wrong_echoes_are_rejected() {
        let mut frame = [0u8; 64];
        frame[0] = 0xb4;
        frame[1] = 0x01;
        frame[16] = 101;
        assert_eq!(decode(Some(&frame)), None, "level above 100");
        frame[16] = 87;
        assert_eq!(decode(Some(&frame[..10])), None, "short reply");
        frame[0] = 0xb3;
        assert_eq!(decode(Some(&frame)), None, "wrong echo");
        assert_eq!(decode(None), None);
    }
}
