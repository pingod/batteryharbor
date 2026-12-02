//! MCHOSE: an inverted 0xff feature getter answered with an inverted status body.

use crate::reading::BatteryReading;

pub const REPORT_ID_SHORT: u8 = 0x11;
pub const REPORT_ID_LONG: u8 = 0x12;

pub fn query(payload_length: usize) -> Option<Vec<u8>> {
    if payload_length != 20 && payload_length != 64 {
        return None;
    }
    let mut packet = vec![0xffu8; payload_length];
    packet[0] = 0xf9;
    Some(packet)
}

pub fn decode(report: Option<&[u8]>, report_id: u8) -> Option<BatteryReading> {
    if report_id != REPORT_ID_SHORT && report_id != REPORT_ID_LONG {
        return None;
    }
    let expected = if report_id == REPORT_ID_SHORT { 20 } else { 64 };
    let mut payload = report?;
    if payload.len() == expected + 1 && payload[0] == report_id {
        payload = &payload[1..];
    }
    if payload.len() != expected {
        return None;
    }
    let decoded: Vec<u8> = payload.iter().map(|byte| byte ^ 0xff).collect();
    let vendor = u16::from(decoded[1]) | (u16::from(decoded[2]) << 8);
    if decoded[0] != 6
        || (vendor != 0x5253 && vendor != 0x3837)
        || decoded[9] & 8 == 0
        || decoded[11] > 1
    {
        return None;
    }
    BatteryReading::from_level(decoded[10], decoded[11] == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a report body from the un-inverted bytes, then invert it the way the device does.
    fn reply(report_id: u8, body: &[u8]) -> Vec<u8> {
        let expected = if report_id == REPORT_ID_SHORT { 20 } else { 64 };
        let mut frame = vec![0xffu8; expected + 1];
        frame[0] = report_id;
        for (index, byte) in body.iter().enumerate() {
            frame[index + 1] = byte ^ 0xff;
        }
        frame
    }

    fn status(level: u8, charging: u8) -> Vec<u8> {
        let mut body = vec![6, 0x53, 0x52, 0x31, 0, 2, 5, 7, 0, 9, level, charging];
        body[9] |= 8;
        body
    }

    #[test]
    fn the_getter_inverts_command_and_padding() {
        let packet = query(20).unwrap();
        assert_eq!(packet.len(), 20);
        assert_eq!(packet[0], 0xf9);
        assert_eq!(packet[19], 0xff);
        assert_eq!(query(63), None);
    }

    #[test]
    fn a_published_status_body_decodes_its_battery_offset() {
        let frame = reply(REPORT_ID_SHORT, &status(100, 0));
        assert_eq!(
            decode(Some(&frame), REPORT_ID_SHORT).unwrap().percent,
            Some(100)
        );
    }

    #[test]
    fn the_charging_flag_is_inverted_exactly_once() {
        let frame = reply(REPORT_ID_SHORT, &status(80, 1));
        assert_eq!(
            decode(Some(&frame), REPORT_ID_SHORT).unwrap().charging,
            Some(true)
        );
    }

    #[test]
    fn offline_data_wrong_vendors_and_unknown_commands_are_rejected() {
        let mut body = status(80, 0);
        body[9] = 0;
        assert_eq!(
            decode(Some(&reply(REPORT_ID_SHORT, &body)), REPORT_ID_SHORT),
            None,
            "offline"
        );

        let mut body = status(80, 0);
        body[1] = 0;
        body[2] = 0;
        assert_eq!(
            decode(Some(&reply(REPORT_ID_SHORT, &body)), REPORT_ID_SHORT),
            None,
            "vendor"
        );

        let mut body = status(80, 0);
        body[0] = 7;
        assert_eq!(
            decode(Some(&reply(REPORT_ID_SHORT, &body)), REPORT_ID_SHORT),
            None,
            "command"
        );
        assert_eq!(decode(None, REPORT_ID_SHORT), None);
    }
}
