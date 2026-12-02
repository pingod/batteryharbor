//! Glorious: a 64-byte Feature getter answered with 0xa1 (awake).

use crate::reading::BatteryReading;

pub fn query() -> Vec<u8> {
    let mut packet = vec![0u8; 64];
    packet[2] = 2;
    packet[3] = 2;
    packet[5] = 0x83;
    packet
}

pub fn decode(report: Option<&[u8]>) -> Option<BatteryReading> {
    let mut payload = report?;
    if payload.len() == 65 && payload[0] == 0 {
        payload = &payload[1..];
    }
    // 0xa2 is waking; 0xa4 asleep. Neither is a current battery sample.
    if payload.len() != 64
        || payload[0] != 0xa1
        || payload[1] != 0
        || payload[2] != 2
        || payload[3] != 2
        || payload[4] != 0
        || payload[5] != 0x83
        || payload[7] > 100
    {
        return None;
    }
    Some(BatteryReading {
        percent: Some(payload[7]),
        charging: Some(payload[6] != 0),
        full: Some(payload[7] == 100 && payload[6] == 0),
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_is_the_wireless_battery_getter() {
        let query = query();
        assert_eq!(query.len(), 64);
        assert_eq!(&query[2..6], &[2, 2, 0, 0x83]);
    }

    #[test]
    fn an_awake_reply_decodes() {
        let mut reply = query();
        reply[0] = 0xa1;
        reply[7] = 77;
        assert_eq!(decode(Some(&reply)).unwrap().percent, Some(77));
    }

    #[test]
    fn waking_and_sleeping_replies_are_refused() {
        let mut reply = query();
        reply[0] = 0xa2;
        assert_eq!(decode(Some(&reply)), None, "waking");
        reply[0] = 0xa4;
        assert_eq!(decode(Some(&reply)), None, "sleeping");
    }

    #[test]
    fn invalid_percent_and_wired_targets_are_refused() {
        let mut reply = query();
        reply[0] = 0xa1;
        reply[7] = 101;
        assert_eq!(decode(Some(&reply)), None, "invalid percentage");
        reply[7] = 77;
        reply[2] = 0;
        assert_eq!(decode(Some(&reply)), None, "wired target");
        reply[2] = 2;
        assert_eq!(decode(Some(&reply[..8])), None, "truncated");
    }

    #[test]
    fn a_missing_reply_is_not_a_reading() {
        assert_eq!(decode(None), None);
    }
}
