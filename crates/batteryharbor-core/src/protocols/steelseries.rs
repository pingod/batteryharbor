//! SteelSeries (Aerox / Prime, rivalcfg spec 003).

use crate::reading::BatteryReading;

/// 0x92 is the older Aerox/Prime query, 0xD2 the modern one; both answer the same way.
pub const COMMANDS: [u8; 2] = [0x92, 0xd2];

pub fn query() -> Vec<u8> {
    query_with(COMMANDS[1])
}

pub fn query_with(command: u8) -> Vec<u8> {
    let mut packet = vec![0u8; 64];
    packet[0] = command;
    packet
}

pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
    let mut payload = report?;
    if payload.len() == 65 && payload[0] == 0 {
        payload = &payload[1..];
    }
    if payload.len() < 2 || payload.len() > 64 || !COMMANDS.contains(&payload[0]) {
        return None;
    }
    decode_value(payload[1])
}

/// rivalcfg's arithmetic over `(v & 0x7f)`: the level is reported in steps of five, so a
/// panel goes 95 % and then 100 % with nothing in between — that is the device's own
/// resolution, not a dropped reading. Zero decodes to −5 and is how an empty reply
/// announces itself, so it is rejected rather than shown as an empty battery.
pub fn decode_value(value: u8) -> Option<BatteryReading> {
    let level = value & 0x7f;
    if !(1..=21).contains(&level) {
        return None;
    }
    let percent = (level - 1) * 5;
    Some(BatteryReading {
        percent: Some(percent),
        charging: Some(value & 0x80 != 0),
        full: Some(percent == 100 && value & 0x80 == 0),
        approximate: true,
        percent_step: 5,
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(command: u8, value: u8) -> Vec<u8> {
        let mut frame = vec![0u8; 64];
        frame[0] = command;
        frame[1] = value;
        frame
    }

    #[test]
    fn the_receiver_query_uses_d2_rather_than_the_wired_92() {
        let query = query();
        assert_eq!(query.len(), 64);
        assert_eq!(query[0], 0xd2);
    }

    #[test]
    fn the_documented_step_value_decodes_to_five_percent_steps() {
        let decoded = decode(Some(&frame(0xd2, 4))).unwrap();
        assert_eq!(decoded.percent, Some(15));
        assert_eq!(decoded.percent_step, 5);
        assert!(decoded.approximate);
    }

    #[test]
    fn the_charge_bit_and_the_top_step() {
        let decoded = decode(Some(&frame(0xd2, 0x80 | 21))).unwrap();
        assert_eq!(decoded.percent, Some(100));
        assert_eq!(decoded.charging, Some(true));
    }

    #[test]
    fn zero_and_out_of_scale_values_are_refused() {
        assert_eq!(decode(Some(&frame(0xd2, 0))), None, "asleep zero");
        assert_eq!(
            decode(Some(&frame(0xd2, 22))),
            None,
            "undocumented direct scale"
        );
        assert_eq!(
            decode(Some(&frame(0xd2, 1))).unwrap().percent,
            Some(0),
            "first step"
        );
    }

    #[test]
    fn the_older_command_family_shares_the_decoder() {
        assert_eq!(decode(Some(&frame(0x92, 4))).unwrap().percent, Some(15));
        assert_eq!(
            decode(Some(&frame(0x92, 0x80 | 21))).unwrap().charging,
            Some(true)
        );
        assert_eq!(decode(Some(&frame(0x91, 4))), None, "unknown command");
    }

    #[test]
    fn a_missing_reply_is_not_a_reading() {
        assert_eq!(decode(None), None);
    }
}
