//! Razer: a 90-byte XOR-checksummed frame; 0x80 reads the level, 0x84 the charge flag.

pub const COMMAND_LEVEL: u8 = 0x80;
pub const COMMAND_CHARGE: u8 = 0x84;

pub fn query(transaction: u8, command: u8) -> Option<Vec<u8>> {
    if command != COMMAND_LEVEL && command != COMMAND_CHARGE {
        return None;
    }
    let mut packet = vec![0u8; 90];
    packet[1] = transaction;
    packet[5] = 2;
    packet[6] = 7;
    packet[7] = command;
    for index in 2..88 {
        packet[88] ^= packet[index];
    }
    Some(packet)
}

/// The decoded value: a percentage for 0x80, the charge flag (0/1) for 0x84.
pub fn decode(report: Option<&[u8]>, transaction: u8, command: u8) -> Option<u8> {
    if command != COMMAND_LEVEL && command != COMMAND_CHARGE {
        return None;
    }
    let mut payload = report?;
    if payload.len() == 91 && payload[0] == 0 {
        payload = &payload[1..];
    }
    if payload.len() != 90
        || payload[0] != 2
        || payload[1] != transaction
        || payload[2] != 0
        || payload[3] != 0
        || payload[4] != 0
        || payload[5] != 2
        || payload[6] != 7
        || payload[7] != command
    {
        return None;
    }
    let mut checksum: u8 = 0;
    for value in &payload[2..88] {
        checksum ^= value;
    }
    if checksum != payload[88] {
        return None;
    }
    if command == COMMAND_CHARGE {
        return if payload[9] <= 1 {
            Some(payload[9])
        } else {
            None
        };
    }
    Some(((u16::from(payload[9]) * 100 + 127) / 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(transaction: u8, command: u8) -> Vec<u8> {
        let mut reply = query(transaction, command).unwrap();
        reply[0] = 2;
        reply
    }

    #[test]
    fn read_only_query_and_xor() {
        let packet = query(0x1f, COMMAND_LEVEL).unwrap();
        assert_eq!(packet.len(), 90);
        assert_eq!(packet[0], 0);
        assert_eq!(packet[1], 0x1f);
        assert_eq!(packet[5], 2);
        assert_eq!(packet[6], 7);
        assert_eq!(packet[7], 0x80);
        assert_eq!(packet[88], 0x85);
        assert_eq!(query(0x1f, 0x01), None, "configuration commands refused");
    }

    #[test]
    fn a_documented_raw_level_maps_to_percent() {
        let mut reply = reply(0x1f, COMMAND_LEVEL);
        reply[9] = 0xab;
        reply[88] ^= 0xab;
        assert_eq!(decode(Some(&reply), 0x1f, COMMAND_LEVEL), Some(67));
        assert_eq!(
            decode(Some(&reply), 0x9f, COMMAND_LEVEL),
            None,
            "unrelated transaction"
        );
        assert_eq!(
            decode(Some(&reply), 0x1f, COMMAND_CHARGE),
            None,
            "unrelated command"
        );
    }

    #[test]
    fn sleeping_status_checksum_and_length_are_rejected() {
        let mut reply = reply(0x1f, COMMAND_LEVEL);
        reply[0] = 4;
        assert_eq!(decode(Some(&reply), 0x1f, COMMAND_LEVEL), None, "sleeping");
        reply[0] = 2;
        reply[88] ^= 1;
        assert_eq!(decode(Some(&reply), 0x1f, COMMAND_LEVEL), None, "checksum");
        reply[88] ^= 1;
        assert_eq!(
            decode(Some(&reply[..89]), 0x1f, COMMAND_LEVEL),
            None,
            "truncated"
        );
    }

    #[test]
    fn a_valid_empty_battery_is_accepted() {
        let mut reply = reply(0x1f, COMMAND_LEVEL);
        reply[9] = 0;
        reply[88] = 0x85;
        assert_eq!(decode(Some(&reply), 0x1f, COMMAND_LEVEL), Some(0));
    }

    #[test]
    fn the_charge_command_returns_the_flag() {
        let mut charge = reply(0x9f, COMMAND_CHARGE);
        charge[9] = 1;
        charge[88] ^= 1;
        assert_eq!(decode(Some(&charge), 0x9f, COMMAND_CHARGE), Some(1));
        charge[9] = 2;
        charge[88] ^= 3;
        assert_eq!(
            decode(Some(&charge), 0x9f, COMMAND_CHARGE),
            None,
            "unknown charge state"
        );
    }

    #[test]
    fn a_missing_reply_is_not_a_reading() {
        assert_eq!(decode(None, 0x1f, COMMAND_LEVEL), None);
    }
}
