//! Compx (Pulsar / ATK / Corsair / Hitscan): a 16-byte frame with a 0x55 checksum.

use crate::reading::BatteryReading;

pub const REPORT_ID: u8 = 8;
/// Read-only link status.
pub const COMMAND_LINK: u8 = 3;
/// Read-only battery level.
pub const COMMAND_BATTERY: u8 = 4;

pub fn query(command: u8) -> Option<Vec<u8>> {
    if command != COMMAND_LINK && command != COMMAND_BATTERY {
        return None;
    }
    let mut packet = vec![0u8; 16];
    packet[0] = command;
    packet[15] = 0x55u8.wrapping_sub(8).wrapping_sub(command);
    Some(packet)
}

pub fn decode(report: Option<&[u8]>, report_id: u8, command: u8) -> Option<BatteryReading> {
    if report_id != REPORT_ID || (command != COMMAND_LINK && command != COMMAND_BATTERY) {
        return None;
    }
    let mut payload = report?;
    if payload.len() == 17 && payload[0] == REPORT_ID {
        payload = &payload[1..];
    }
    if payload.len() != 16
        || payload[0] != command
        || payload[1] != 0
        || payload[2] != 0
        || payload[3] != 0
        || payload[4] != if command == COMMAND_LINK { 1 } else { 2 }
    {
        return None;
    }
    let mut sum: u8 = 8;
    for value in payload {
        sum = sum.wrapping_add(*value);
    }
    if sum != 0x55 {
        return None;
    }
    if command == COMMAND_LINK {
        if payload[5] > 1 {
            return None;
        }
        return Some(BatteryReading {
            online: Some(payload[5] == 1),
            ..BatteryReading::default()
        });
    }
    if payload[6] > 1 {
        return None;
    }
    BatteryReading::from_level(payload[5], payload[6] == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds the on-the-wire reply: report ID, `[command, 0, 0, 0, kind, level, charging, 0...]`
    /// padded to 16 bytes, then the device's checksum byte.
    fn frame(command: u8, kind: u8, level: u8, charging: u8) -> Vec<u8> {
        let mut payload = vec![REPORT_ID, command, 0, 0, 0, kind, level, charging];
        payload.resize(16, 0);
        let mut sum: u8 = 0x55;
        for value in &payload {
            sum = sum.wrapping_sub(*value);
        }
        payload.push(sum);
        payload
    }

    #[test]
    fn the_documented_read_only_frame_has_its_checksum() {
        let packet = query(COMMAND_BATTERY).unwrap();
        assert_eq!(packet.len(), 16);
        assert_eq!(packet[0], 4);
        assert_eq!(packet[15], 0x49);
        assert_eq!(query(2), None, "write commands cannot be built");
    }

    #[test]
    fn a_live_status_reply_is_online_and_an_asleep_one_is_offline() {
        let live = frame(COMMAND_LINK, 1, 1, 0);
        assert_eq!(
            decode(Some(&live), REPORT_ID, COMMAND_LINK).unwrap().online,
            Some(true)
        );
        let asleep = frame(COMMAND_LINK, 1, 0, 0);
        assert_eq!(
            decode(Some(&asleep), REPORT_ID, COMMAND_LINK)
                .unwrap()
                .online,
            Some(false)
        );
        assert_eq!(
            decode(Some(&asleep), REPORT_ID, COMMAND_LINK)
                .unwrap()
                .percent,
            None,
            "link status carries no level"
        );
    }

    #[test]
    fn a_battery_reply_carries_level_and_charge() {
        let payload = frame(COMMAND_BATTERY, 2, 53, 1);
        let power = decode(Some(&payload), REPORT_ID, COMMAND_BATTERY).unwrap();
        assert_eq!(power.percent, Some(53));
        assert_eq!(power.charging, Some(true));
        assert_eq!(
            decode(Some(&payload[1..]), REPORT_ID, COMMAND_BATTERY)
                .unwrap()
                .percent,
            Some(53)
        );
        assert_eq!(
            decode(Some(&payload), REPORT_ID, COMMAND_LINK),
            None,
            "link reply is not power"
        );
    }

    #[test]
    fn corrupt_error_and_out_of_range_frames_are_rejected() {
        let mut payload = frame(COMMAND_BATTERY, 2, 53, 1);
        let last = payload.len() - 1;
        payload[last] ^= 1;
        assert_eq!(
            decode(Some(&payload), REPORT_ID, COMMAND_BATTERY),
            None,
            "checksum"
        );

        let mut error = frame(COMMAND_BATTERY, 2, 53, 1);
        error[2] = 1;
        assert_eq!(
            decode(Some(&error), REPORT_ID, COMMAND_BATTERY),
            None,
            "error status"
        );

        assert_eq!(
            decode(
                Some(&frame(COMMAND_BATTERY, 2, 101, 0)),
                REPORT_ID,
                COMMAND_BATTERY
            ),
            None,
            "level out of range"
        );
        assert_eq!(
            decode(
                Some(&frame(COMMAND_BATTERY, 2, 53, 2)),
                REPORT_ID,
                COMMAND_BATTERY
            ),
            None,
            "charge flag out of range"
        );
        assert_eq!(
            decode(Some(&payload[..16]), REPORT_ID, COMMAND_BATTERY),
            None,
            "truncated"
        );
    }
}
