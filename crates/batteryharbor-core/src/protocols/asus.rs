//! ASUS ROG: the mouse/keyboard battery layouts and the OMNI pair list.

use crate::reading::BatteryReading;

pub fn query(keyboard: bool) -> Vec<u8> {
    let mut packet = vec![0u8; 63];
    packet[0] = 0x12;
    packet[1] = if keyboard { 1 } else { 7 };
    packet
}

pub fn decode(report: Option<&[u8]>, report_id: u8, keyboard: bool) -> Option<BatteryReading> {
    if report_id != if keyboard { 2 } else { 3 } {
        return None;
    }
    let mut payload = report?;
    if payload.len() == 64 && payload[0] == report_id {
        payload = &payload[1..];
    }
    let expected_mode = if keyboard { 1 } else { 7 };
    if payload.len() != 63
        || payload[0] != 0x12
        || payload[1] != expected_mode
        || payload[2] != 0
        || payload[3] != 0
    {
        return None;
    }
    let level = payload[if keyboard { 5 } else { 4 }];
    let charge = payload[if keyboard { 8 } else { 9 }];
    // Zero on standby is not an empty battery.
    if charge > 1 || (level == 0 && charge == 0) {
        return None;
    }
    BatteryReading::from_level(level, charge == 1)
}

pub fn pair_query() -> Vec<u8> {
    let mut packet = vec![0u8; 63];
    packet[0] = 0xa0;
    packet
}

pub const PAIRED_MODELS: [(u16, &str); 23] = [
    (0x1a83, "ROG Azoth"),
    (0x1a85, "ROG Azoth"),
    (0x1aae, "ROG Strix Scope II 96 Wireless"),
    (0x1aaf, "ROG Strix Scope II 96 Wireless"),
    (0x1ab0, "ROG Strix Scope II 96 Wireless"),
    (0x1b3f, "ROG Azoth Extreme"),
    (0x1b40, "ROG Azoth Extreme"),
    (0x1b42, "ROG Azoth Extreme"),
    (0x1c10, "ROG Azoth 96 HE / Lite"),
    (0x1c11, "ROG Azoth 96 HE / Lite"),
    (0x1c12, "ROG Azoth 96 HE / Lite"),
    (0x1c24, "ROG Azoth X"),
    (0x1c25, "ROG Azoth X"),
    (0x1c26, "ROG Azoth X"),
    (0x1c2f, "ROG Falcata"),
    (0x1c30, "ROG Falcata"),
    (0x1c31, "ROG Falcata"),
    (0x1ce8, "ROG Strix Morph 96 Wireless"),
    (0x1ce9, "ROG Strix Morph 96 Wireless"),
    (0x1cea, "ROG Strix Morph 96 Wireless"),
    (0x1cef, "ROG Azoth Extreme Special Edition"),
    (0x1cf0, "ROG Azoth Extreme Special Edition"),
    (0x1cf1, "ROG Azoth Extreme Special Edition"),
];

/// Returns the paired keyboard, or `None` when absent or ambiguous.
pub fn paired_keyboard(report: Option<&[u8]>, report_id: u8) -> Option<(String, u16)> {
    if report_id != 1 {
        return None;
    }
    let mut payload = report?;
    if payload.len() == 64 && payload[0] == 1 {
        payload = &payload[1..];
    }
    if payload.len() != 63
        || payload[0] != 0xa0
        || payload[1] != 0
        || payload[2] != 0
        || payload[3] != 0
    {
        return None;
    }
    let mut found: Option<(String, u16)> = None;
    let mut index = 4;
    while index + 3 < payload.len() {
        let pid = u16::from(payload[index]) | (u16::from(payload[index + 1]) << 8);
        if pid == 0 {
            break;
        }
        if let Some(name) = paired_model(pid) {
            if found.is_some() {
                // Ambiguous routing must never merge two keyboards.
                return None;
            }
            found = Some((name.to_string(), pid));
        }
        index += 4;
    }
    found
}

fn paired_model(pid: u16) -> Option<&'static str> {
    PAIRED_MODELS
        .iter()
        .find(|(id, _)| *id == pid)
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_read_only_command() {
        let query = query(false);
        assert_eq!(query.len(), 63);
        assert_eq!(&query[..2], &[0x12, 7]);
    }

    #[test]
    fn a_published_mouse_capture_decodes() {
        let mut frame = [0u8; 64];
        frame[0] = 3;
        frame[1] = 0x12;
        frame[2] = 7;
        frame[5] = 53;
        frame[6] = 2;
        assert_eq!(decode(Some(&frame), 3, false).unwrap().percent, Some(53));
    }

    #[test]
    fn standby_zero_and_mixed_layouts_are_rejected() {
        let mut frame = [0u8; 64];
        frame[0] = 3;
        frame[1] = 0x12;
        frame[2] = 7;
        assert_eq!(decode(Some(&frame), 3, false), None, "standby zero");
        frame[5] = 53;
        frame[2] = 1;
        assert_eq!(decode(Some(&frame), 3, false), None, "layout mixed");
    }

    #[test]
    fn the_omni_keyboard_layout_uses_bytes_six_and_nine() {
        let mut frame = [0u8; 64];
        frame[0] = 2;
        frame[1] = 0x12;
        frame[2] = 1;
        frame[6] = 82;
        frame[9] = 1;
        let decoded = decode(Some(&frame), 2, true).unwrap();
        assert_eq!(decoded.percent, Some(82));
        assert_eq!(decoded.charging, Some(true));
        frame[6] = 255;
        assert_eq!(decode(Some(&frame), 2, true), None, "invalid level");
    }

    #[test]
    fn the_pair_list_names_a_known_keyboard() {
        let mut pair = [0u8; 64];
        pair[0] = 1;
        pair[1] = 0xa0;
        pair[5] = 0xea;
        pair[6] = 0x1c;
        let found = paired_keyboard(Some(&pair), 1).unwrap();
        assert_eq!(found.0, "ROG Strix Morph 96 Wireless");
        pair[5] = 0x10;
        pair[6] = 0x1c;
        assert_eq!(
            paired_keyboard(Some(&pair), 1).unwrap().0,
            "ROG Azoth 96 HE / Lite"
        );
    }

    #[test]
    fn an_ambiguous_or_unknown_pair_list_is_not_guessed() {
        let mut pair = [0u8; 64];
        pair[0] = 1;
        pair[1] = 0xa0;
        pair[5] = 0xea;
        pair[6] = 0x1c;
        pair[9] = 0x24;
        pair[10] = 0x1c;
        assert_eq!(paired_keyboard(Some(&pair), 1), None, "ambiguous");
        pair[9] = 0;
        pair[10] = 0;
        pair[5] = 0xff;
        pair[6] = 0xff;
        assert_eq!(paired_keyboard(Some(&pair), 1), None, "unknown");
        assert_eq!(paired_keyboard(None, 1), None);
    }
}
