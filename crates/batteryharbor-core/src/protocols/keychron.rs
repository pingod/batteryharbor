//! Keychron: the Ultra-Link 8K receiver (0xd028) and the QMK raw-HID 2.4G Link keyboard.

use crate::reading::BatteryReading;

/// Ultra-Link 8K: a 63-byte request answered in report 0xb4.
pub mod ultra_link {
    use super::BatteryReading;

    pub const REPORT_ID: u8 = 0xb4;

    pub fn query() -> Vec<u8> {
        let mut packet = vec![0u8; 63];
        packet[0] = 6;
        packet
    }

    pub fn decode(report: Option<&[u8]>, report_id: u8) -> Option<BatteryReading> {
        if report_id != REPORT_ID {
            return None;
        }
        let mut payload = report?;
        if payload.len() == 64 && payload[0] == report_id {
            payload = &payload[1..];
        }
        if payload.len() != 63 || payload[0] != 6 || payload[19] & 0x7f > 100 {
            return None;
        }
        let percent = payload[19] & 0x7f;
        Some(BatteryReading {
            percent: Some(percent),
            charging: Some(payload[19] & 0x80 != 0),
            full: Some(percent == 100 && payload[19] & 0x80 == 0),
            ..BatteryReading::default()
        })
    }
}

/// The 2.4G Link keyboard speaks QMK raw HID with the Launcher frame.
pub mod link {
    use super::BatteryReading;

    pub fn query() -> Vec<u8> {
        let mut packet = vec![0u8; 32];
        packet[0] = 0xa7;
        packet[1] = 0x31;
        packet
    }

    pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
        let mut payload = report?;
        if payload.len() >= 2 && payload[0] == 0xa7 && payload[1] == 0xa7 {
            payload = &payload[1..];
        }
        if payload.len() < 4 || payload[0] != 0xa7 {
            return None;
        }
        // 0x30 is the keyboard's own push, 0x31 the answer to our request.
        if (payload[1] != 0x30 && payload[1] != 0x31) || !(1..=100).contains(&payload[2]) {
            return None;
        }
        Some(BatteryReading {
            percent: Some(payload[2]),
            charging: Some(payload[3] == 1),
            full: Some(payload[2] == 100 && payload[3] != 1),
            ..BatteryReading::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ultra_link_query_excludes_the_report_id() {
        let query = ultra_link::query();
        assert_eq!(query.len(), 63);
        assert_eq!(query[0], 6);
    }

    #[test]
    fn ultra_link_reads_the_charge_bit_and_level() {
        let mut frame = [0u8; 64];
        frame[0] = 0xb4;
        frame[1] = 6;
        frame[20] = 0x80 | 83;
        let decoded = ultra_link::decode(Some(&frame), 0xb4).unwrap();
        assert_eq!(decoded.percent, Some(83));
        assert_eq!(decoded.charging, Some(true));
        assert_eq!(
            ultra_link::decode(Some(&frame[1..]), 0xb4).unwrap().percent,
            Some(83)
        );
    }

    #[test]
    fn ultra_link_rejects_bad_frames() {
        let mut frame = [0u8; 64];
        frame[0] = 0xb4;
        frame[1] = 6;
        frame[20] = 0;
        assert_eq!(
            ultra_link::decode(Some(&frame), 0xb4).unwrap().percent,
            Some(0)
        );
        frame[20] = 0xff;
        assert_eq!(
            ultra_link::decode(Some(&frame), 0xb4),
            None,
            "invalid level"
        );
        frame[20] = 83;
        frame[1] = 3;
        assert_eq!(
            ultra_link::decode(Some(&frame), 0xb4),
            None,
            "receiver info"
        );
        frame[1] = 6;
        assert_eq!(
            ultra_link::decode(Some(&frame[..21]), 0xb4),
            None,
            "short report"
        );
        assert_eq!(ultra_link::decode(Some(&frame), 0xb3), None, "wrong report");
    }

    #[test]
    fn link_query_is_the_getter_frame() {
        let query = link::query();
        assert_eq!(query.len(), 32);
        assert_eq!(&query[..2], &[0xa7, 0x31]);
    }

    #[test]
    fn link_reads_answers_and_pushes() {
        let mut frame = [0u8; 32];
        frame[0] = 0xa7;
        frame[1] = 0x31;
        frame[2] = 71;
        assert_eq!(link::decode(Some(&frame)).unwrap().percent, Some(71));
        frame[1] = 0x30;
        assert_eq!(
            link::decode(Some(&frame)).unwrap().percent,
            Some(71),
            "pushed frame"
        );
        frame[2] = 0;
        assert_eq!(link::decode(Some(&frame)), None, "zero level");
    }

    #[test]
    fn link_accepts_the_numbered_transport() {
        let mut frame = [0u8; 32];
        frame[0] = 0xa7;
        frame[1] = 0x31;
        frame[2] = 60;
        let mut numbered = vec![0xa7];
        numbered.extend_from_slice(&frame);
        assert_eq!(link::decode(Some(&numbered)).unwrap().percent, Some(60));
    }
}
