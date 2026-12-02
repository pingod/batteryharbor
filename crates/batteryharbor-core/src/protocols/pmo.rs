//! PMO80 2.4G: the PMO HUB protocol, a 32-byte report wrapping every exchange.

use crate::reading::BatteryReading;

/// 0x10 starts the session, 0x30 asks for the 24-byte battery record, 0x11 stops it.
pub const START: u8 = 0x10;
pub const BATTERY: u8 = 0x30;
pub const STOP: u8 = 0x11;

pub fn query(command: u8) -> Vec<u8> {
    let mut packet = vec![0u8; 32];
    packet[0] = 0xaa;
    packet[1] = command;
    packet[4] = 24;
    packet
}

pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
    let mut payload = report?;
    if payload.first() == Some(&0x3f) {
        payload = &payload[1..];
    }
    if payload.len() < 10
        || payload[0] != 0xaa
        || payload[1] != BATTERY
        || payload[4] != 24
        || payload[7] != 0x55
        || payload[8] > 100
        || payload[9] > 1
    {
        return None;
    }
    Some(BatteryReading {
        percent: Some(payload[8]),
        charging: Some(payload[9] == 1),
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(level: u8, charging: u8) -> Vec<u8> {
        let mut reply = vec![0xaa, 0x30, 0, 0, 24, 0, 0, 0x55, level, charging];
        reply.resize(32, 0);
        reply
    }

    #[test]
    fn session_frames() {
        let start = query(START);
        assert_eq!(
            (start.len(), start[0], start[1], start[4]),
            (32, 0xaa, 0x10, 24)
        );
        let battery = query(BATTERY);
        assert_eq!(
            (battery.len(), battery[0], battery[1], battery[4]),
            (32, 0xaa, 0x30, 24)
        );
    }

    #[test]
    fn a_valid_battery_reply_decodes() {
        let decoded = decode(Some(&reply(90, 0))).unwrap();
        assert_eq!(decoded.percent, Some(90));
        assert_eq!(decoded.charging, Some(false));
    }

    #[test]
    fn a_report_id_prefix_is_accepted() {
        let mut numbered = vec![0x3f];
        numbered.extend_from_slice(&reply(90, 0));
        assert_eq!(decode(Some(&numbered)).unwrap().percent, Some(90));
    }

    #[test]
    fn bad_levels_statuses_and_lengths_are_rejected() {
        assert_eq!(decode(Some(&reply(101, 0))), None, "invalid level");
        assert_eq!(decode(Some(&reply(90, 2))), None, "invalid charge state");
        let mut failed = reply(90, 0);
        failed[7] = 0x0f;
        assert_eq!(decode(Some(&failed)), None, "failure status");
        assert_eq!(decode(Some(&reply(90, 0)[..8])), None, "short report");
        let mut wrong = reply(90, 0);
        wrong[1] = 0x31;
        assert_eq!(decode(Some(&wrong)), None, "wrong command");
    }
}
