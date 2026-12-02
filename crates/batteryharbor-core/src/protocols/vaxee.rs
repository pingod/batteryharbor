//! VAXEE / ZYGEN, VID 0x3057, usage page 0xFF05, feature report 0x0E.
//!
//! The level is reported in 5 % steps; nothing about charge state is exposed.

use crate::reading::BatteryReading;

pub const REPORT_ID: u8 = 0xa5;
pub const STEP: u8 = 5;
pub const MAX_STEP: u8 = 20;

pub fn query() -> Vec<u8> {
    let mut packet = vec![0u8; 64];
    packet[0] = REPORT_ID;
    packet[1] = 0x0b;
    packet[2] = 0x01;
    packet[3] = 0x01;
    packet
}

pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
    let report = report?;
    if report.len() < 6 {
        return None;
    }
    let payload = if report[0] != REPORT_ID && report.len() > 1 {
        &report[1..]
    } else {
        report
    };
    if payload.len() < 6 || payload[0] != REPORT_ID {
        return None;
    }
    let step = payload[5];
    if step > MAX_STEP {
        return None;
    }
    Some(BatteryReading {
        percent: Some(step * STEP),
        approximate: true,
        percent_step: STEP,
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_only_request_header() {
        let query = query();
        assert_eq!(query.len(), 64);
        assert_eq!(&query[..4], &[0xa5, 0x0b, 0x01, 0x01]);
        assert!(query[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_step_decodes_to_five_percent_and_is_approximate() {
        let mut frame = [0u8; 64];
        frame[0] = 0xa5;
        frame[5] = 16;
        let decoded = decode(Some(&frame)).unwrap();
        assert_eq!(decoded.percent, Some(80));
        assert_eq!(decoded.percent_step, 5);
        assert!(decoded.approximate);
        assert_eq!(decoded.charging, None, "VAXEE does not report charge state");
    }

    #[test]
    fn the_top_step_is_one_hundred() {
        let mut frame = [0u8; 64];
        frame[0] = 0xa5;
        frame[5] = 20;
        assert_eq!(decode(Some(&frame)).unwrap().percent, Some(100));
    }

    #[test]
    fn steps_above_twenty_and_wrong_echoes_are_rejected() {
        let mut frame = [0u8; 64];
        frame[0] = 0xa5;
        frame[5] = 21;
        assert_eq!(decode(Some(&frame)), None, "step above 20");
        frame[5] = 16;
        frame[0] = 0xa4;
        assert_eq!(decode(Some(&frame)), None, "wrong echo");
        assert_eq!(decode(Some(&frame[..5])), None, "short reply");
        assert_eq!(decode(None), None);
    }

    #[test]
    fn a_prefixed_report_id_is_stripped_once() {
        let mut frame = [0u8; 65];
        frame[0] = 0x99;
        frame[1] = 0xa5;
        frame[6] = 16;
        assert_eq!(decode(Some(&frame)).unwrap().percent, Some(80));
    }
}
