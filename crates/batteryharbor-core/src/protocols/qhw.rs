//! QHW: the MCHOSE K87 V3 2.4G frame, an 8-byte XOR-checksummed request answered in 0x4d.

use crate::reading::BatteryReading;

pub const REPORT_ID: u8 = 0x4d;

pub fn query(sequence: u8) -> Vec<u8> {
    let mut packet: [u8; 8] = [1, 3, 0, 4, 9, 0, sequence, 0];
    for index in 1..7 {
        packet[7] ^= packet[index];
    }
    packet.to_vec()
}

pub fn decode(report: Option<&[u8]>, report_id: u8, sequence: u8) -> Option<BatteryReading> {
    if report_id != REPORT_ID {
        return None;
    }
    let mut payload = report?;
    if payload.first() == Some(&report_id) {
        payload = &payload[1..];
    }
    if payload.len() < 10
        || payload[0] != 1
        || payload[1] != 3
        || payload[2] != 2
        || payload[3] != 4
        || payload[4] != 9
        || payload[5] != 0
        || payload[6] != sequence
    {
        return None;
    }
    let mut checksum: u8 = 0;
    for value in &payload[1..9] {
        checksum ^= value;
    }
    if checksum != payload[9] || payload[7] > 2 || payload[8] > 100 {
        return None;
    }
    Some(BatteryReading {
        percent: Some(payload[8]),
        charging: Some(payload[7] == 1),
        full: Some(payload[7] == 2),
        ..BatteryReading::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(sequence: u8, level: u8, state: u8) -> Vec<u8> {
        let mut response: [u8; 11] = [0x4d, 1, 3, 2, 4, 9, 0, sequence, state, level, 0];
        for index in 2..10 {
            response[10] ^= response[index];
        }
        response.to_vec()
    }

    #[test]
    fn request_framing_and_checksum() {
        let query = query(201);
        assert_eq!(query.len(), 8);
        assert_eq!(query[7], 199);
    }

    #[test]
    fn a_valid_battery_reply_decodes() {
        let report = reply(201, 92, 0);
        let decoded = decode(Some(&report), 0x4d, 201).unwrap();
        assert_eq!(decoded.percent, Some(92));
        assert_eq!(decoded.charging, Some(false));
        assert_eq!(decode(Some(&report), 0x4d, 200), None, "stale sequence");
    }

    #[test]
    fn corrupt_and_short_reports_are_rejected() {
        let mut report = reply(201, 92, 0);
        let last = report.len() - 1;
        report[last] ^= 1;
        assert_eq!(decode(Some(&report), 0x4d, 201), None, "bad checksum");
        assert_eq!(decode(Some(&report[..4]), 0x4d, 201), None, "short report");
        assert_eq!(decode(Some(&report), 0x4e, 201), None, "wrong report ID");
    }

    #[test]
    fn an_impossible_level_is_rejected() {
        assert_eq!(decode(Some(&reply(201, 101, 0)), 0x4d, 201), None);
    }
}
