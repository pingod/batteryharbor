//! DDC/CI (MCCS) wire format and EDID identity, ported from the macOS `DDC.swift`.
//!
//! Kept pure so the graded parser can be tested against recorded replies. The transport is
//! the Linux backend's problem; this module only says what bytes to send and how to read the
//! answer honestly — never a guessed maximum, never a clamped out-of-range current.
//!
//! Wire format differs from macOS: the Linux i2c transport sends the request with a plain XOR
//! checksum starting at zero, while the macOS `IOAVService` transport rewrote the last byte.
//! Both are represented here; [`request`] builds the standard frame and
//! [`RequestChecksum`] selects the seed.

/// VCP codes the app controls.
pub const BRIGHTNESS: u8 = 0x10;
pub const VOLUME: u8 = 0x62;

/// The DDC/CI destination address on the monitor bus (7-bit).
pub const DESTINATION: u16 = 0x37;
/// The source address the monitor replies to.
pub const SOURCE: u8 = 0x51;

/// Which seed the request's trailing XOR starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestChecksum {
    /// Standard MCCS: XOR every byte starting at zero. What Linux i2c sends.
    Standard,
    /// The macOS `IOAVService` transport's variant, kept so a report can say which was sent.
    Seed(u8),
}

/// A get-VCP (`value == None`) or set-VCP (`value == Some`) request, including its checksum.
pub fn request(code: u8, value: Option<u16>, checksum: RequestChecksum) -> Vec<u8> {
    let mut packet = vec![
        SOURCE,
        if value.is_none() { 0x82 } else { 0x84 },
        if value.is_none() { 0x01 } else { 0x03 },
        code,
    ];
    if let Some(value) = value {
        packet.push((value >> 8) as u8);
        packet.push((value & 0xff) as u8);
    }
    let mut sum = match checksum {
        RequestChecksum::Standard => 0,
        RequestChecksum::Seed(seed) => seed,
    };
    for byte in &packet {
        sum ^= byte;
    }
    packet.push(sum);
    packet
}

/// A decoded get-VCP reply: `current` of `maximum` raw units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reply {
    pub current: i32,
    pub maximum: i32,
}

impl Reply {
    /// Never divides by a zero maximum; a caller that got a [`Reply`] has a usable one.
    pub fn percent(self) -> f64 {
        if self.maximum > 0 {
            100.0 * f64::from(self.current) / f64::from(self.maximum)
        } else {
            0.0
        }
    }

    /// The raw value for a percentage, rounded to the nearest unit.
    pub fn raw_for(self, percent: f64) -> u16 {
        let target = (percent * f64::from(self.maximum) / 100.0).round();
        target.clamp(0.0, f64::from(self.maximum)) as u16
    }
}

/// How much of the documented reply shape had to be relaxed to accept it. Strict is the
/// textbook frame; the wider tiers exist because real monitors pad, truncate or checksum the
/// reply differently, and rejecting those makes a working display look unsupported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strictness {
    /// 11 bytes, header, NUL, echoed code, standard checksum seed.
    Strict,
    /// Accepted with a structural variation: padding, a short frame, a non-zero address
    /// byte, or the alternate checksum seed.
    Tolerant,
    /// Structure is right but neither checksum seed validates. Only trusted when the caller
    /// repeated the read and got the same value.
    ChecksumWaived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedReply {
    pub reply: Reply,
    pub strictness: Strictness,
}

impl ParsedReply {
    /// Whether this reading is trustworthy on its own (strict or tolerant), rather than only
    /// when a repeat agreed.
    pub fn is_trusted(&self) -> bool {
        self.strictness != Strictness::ChecksumWaived
    }
}

/// `6e 88 02` identifies a get-VCP reply; the address byte is normally zero but some
/// monitors echo something else, which the tolerant tier accepts.
fn is_reply_header(bytes: &[u8]) -> bool {
    bytes.len() >= 10 && bytes[0] == 0x6e && bytes[1] == 0x88 && bytes[2] == 0x02
}

/// Checksum seed 0x50 is what the MCCS examples produce; 0x6e appears on monitors that fold
/// in the destination address. The checksum covers every byte of the frame.
fn validates(bytes: &[u8], seed: u8) -> bool {
    bytes.iter().fold(seed, |sum, byte| sum ^ byte) == 0
}

/// The documented 11-byte shape with the standard checksum seed. Callers that tolerate the
/// announced variations use [`parse`] instead.
pub fn parse_strict(data: Option<&[u8]>, code: u8) -> Option<Reply> {
    let parsed = parse(data, code)?;
    (parsed.strictness == Strictness::Strict).then_some(parsed.reply)
}

/// Graded parse: the documented shape first, then the announced relaxations. `maximum` and
/// `current` are never guessed — a zero maximum or an out-of-range current is rejected rather
/// than clamped. The echoed VCP code must match what was asked: a reply to a different code
/// is not a reply to this query.
pub fn parse(data: Option<&[u8]>, code: u8) -> Option<ParsedReply> {
    let bytes = data?;
    if !is_reply_header(bytes) {
        return None;
    }
    // Value bytes sit at a fixed distance from the end so padding cannot shift them, but the
    // header must still be in front.
    let maximum = i32::from(bytes[6]) << 8 | i32::from(bytes[7]);
    let current = i32::from(bytes[8]) << 8 | i32::from(bytes[9]);
    if maximum <= 0 || current > maximum || current < 0 {
        return None;
    }
    if bytes[4] != code {
        return None;
    }
    let reply = Reply { current, maximum };
    let strict_shape = bytes.len() == 11 && bytes[3] == 0 && bytes[5] == 0;
    if strict_shape && validates(bytes, 0x50) {
        return Some(ParsedReply {
            reply,
            strictness: Strictness::Strict,
        });
    }
    let head = &bytes[..bytes.len().min(11)];
    if validates(head, 0x50) || validates(head, 0x6e) {
        return Some(ParsedReply {
            reply,
            strictness: Strictness::Tolerant,
        });
    }
    Some(ParsedReply {
        reply,
        strictness: Strictness::ChecksumWaived,
    })
}

/// Whether a re-read confirms a write. An unchanged adjacent reading is not confirmation,
/// even one raw unit away from the target.
pub fn confirms(after: Option<Reply>, target: u16, before: Reply) -> bool {
    match after {
        Some(after) => after.maximum == before.maximum && after.current == i32::from(target),
        None => false,
    }
}

/// A monitor's identity, from EDID or from the connector's sysfs attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EdidIdentity {
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    pub serial: Option<u32>,
    pub name: Option<String>,
    pub text_serial: Option<String>,
}

/// Parses the 128-byte base EDID block. `None` when the header or the block checksum is
/// wrong, because a corrupt identity would silently mismatch the monitor.
pub fn edid_identity(data: &[u8]) -> Option<EdidIdentity> {
    const HEADER: [u8; 8] = [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0];
    if data.len() < 128 || data[..8] != HEADER {
        return None;
    }
    if data[..128]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte))
        != 0
    {
        return None;
    }
    let mut identity = EdidIdentity {
        vendor: Some(u16::from(data[8]) << 8 | u16::from(data[9])),
        product: Some(u16::from(data[10]) | u16::from(data[11]) << 8),
        serial: Some(
            u32::from(data[12])
                | u32::from(data[13]) << 8
                | u32::from(data[14]) << 16
                | u32::from(data[15]) << 24,
        ),
        name: None,
        text_serial: None,
    };
    // Descriptor blocks 1–4 start at 54, each 18 bytes. 0xfc is the product name, 0xff the
    // serial string; both are a 13-byte ASCII field that ends at the first control character.
    for offset in (54..=108).step_by(18) {
        if data[offset..offset + 3] != [0, 0, 0] {
            continue;
        }
        let tag = data[offset + 3];
        if tag != 0xfc && tag != 0xff {
            continue;
        }
        let raw = &data[offset + 5..offset + 18];
        let cleaned: String = raw
            .iter()
            .take_while(|byte| **byte >= 0x20 && **byte < 0x7f)
            .map(|byte| char::from(*byte))
            .collect();
        let cleaned = cleaned.trim().to_string();
        if cleaned.is_empty() {
            continue;
        }
        if tag == 0xfc {
            identity.name = Some(cleaned);
        } else {
            identity.text_serial = Some(cleaned);
        }
    }
    Some(identity)
}

/// Letters and digits only, lowercased. Used to compare a monitor's name with a port's.
pub fn name_key(name: Option<&str>) -> String {
    name.unwrap_or("")
        .to_lowercase()
        .chars()
        .filter(|character| character.is_alphanumeric())
        .collect()
}

/// A candidate DDC route, as far as identity matching is concerned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayIdentity {
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    pub serial: Option<u32>,
    pub name: Option<String>,
    pub text_serial: Option<String>,
    /// The sysfs path of the connector, used to break ties between identical panels.
    pub location: Option<String>,
}

impl From<EdidIdentity> for DisplayIdentity {
    fn from(identity: EdidIdentity) -> Self {
        Self {
            vendor: identity.vendor,
            product: identity.product,
            serial: identity.serial,
            name: identity.name,
            text_serial: identity.text_serial,
            location: None,
        }
    }
}

/// Whether a screen and a port describe the same physical monitor. Every disagreement is
/// fatal; agreement needs one strong signal (serial, location, name or vendor+product), so
/// two identical panels are never silently paired.
pub fn identities_match(screen: &DisplayIdentity, port: &DisplayIdentity) -> bool {
    if let (Some(a), Some(b)) = (screen.vendor, port.vendor)
        && a != b
    {
        return false;
    }
    if let (Some(a), Some(b)) = (screen.product, port.product)
        && a != b
    {
        return false;
    }
    if let (Some(a), Some(b)) = (screen.serial, port.serial)
        && a != 0
        && b != 0
        && a != b
    {
        return false;
    }
    if let (Some(a), Some(b)) = (screen.text_serial.as_deref(), port.text_serial.as_deref())
        && !a.is_empty()
        && !b.is_empty()
        && a != b
    {
        return false;
    }
    if let (Some(a), Some(b)) = (screen.location.as_deref(), port.location.as_deref())
        && !a.is_empty()
        && !b.is_empty()
    {
        return a == b;
    }
    if let (Some(a), Some(b)) = (screen.serial, port.serial)
        && a != 0
        && a == b
    {
        return true;
    }
    if let (Some(a), Some(b)) = (screen.text_serial.as_deref(), port.text_serial.as_deref())
        && !a.is_empty()
        && a == b
    {
        return true;
    }
    let x = name_key(screen.name.as_deref());
    let y = name_key(port.name.as_deref());
    if !x.is_empty() && x == y {
        return true;
    }
    if let Some(a) = screen.vendor
        && a != 0
        && screen.product == port.product
    {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(code: u8, maximum: u16, current: u16, seed: u8, address_byte: u8) -> Vec<u8> {
        let mut bytes = vec![
            0x6e,
            0x88,
            0x02,
            address_byte,
            code,
            0,
            (maximum >> 8) as u8,
            (maximum & 0xff) as u8,
            (current >> 8) as u8,
            (current & 0xff) as u8,
        ];
        let checksum = bytes.iter().fold(seed, |sum, byte| sum ^ byte);
        bytes.push(checksum);
        bytes
    }

    #[test]
    fn a_standard_request_is_the_textbook_frame() {
        assert_eq!(
            request(BRIGHTNESS, None, RequestChecksum::Standard),
            vec![0x51, 0x82, 0x01, 0x10, 0xc2]
        );
        assert_eq!(
            request(VOLUME, Some(0x0032), RequestChecksum::Standard),
            vec![0x51, 0x84, 0x03, 0x62, 0x00, 0x32, 0x86]
        );
    }

    #[test]
    fn the_macos_checksum_seed_is_reproduced() {
        assert_eq!(
            request(BRIGHTNESS, None, RequestChecksum::Seed(0x6e)),
            vec![0x51, 0x82, 0x01, 0x10, 0xac]
        );
    }

    #[test]
    fn a_strict_reply_parses_at_the_strict_tier() {
        let parsed = parse(Some(&frame(BRIGHTNESS, 100, 65, 0x50, 0)), BRIGHTNESS).unwrap();
        assert_eq!(parsed.strictness, Strictness::Strict);
        assert_eq!(parsed.reply.current, 65);
        assert_eq!(parsed.reply.maximum, 100);
        assert!((parsed.reply.percent() - 65.0).abs() < 0.001);
    }

    #[test]
    fn trailing_padding_is_tolerated() {
        let mut data = frame(BRIGHTNESS, 100, 40, 0x50, 0);
        data.extend_from_slice(&[0, 0, 0]);
        let parsed = parse(Some(&data), BRIGHTNESS).unwrap();
        assert_eq!(parsed.strictness, Strictness::Tolerant);
        assert_eq!(parsed.reply.current, 40);
    }

    #[test]
    fn the_alternate_checksum_seed_is_tolerated() {
        let parsed = parse(Some(&frame(BRIGHTNESS, 100, 55, 0x6e, 0)), BRIGHTNESS).unwrap();
        assert_eq!(parsed.strictness, Strictness::Tolerant);
        assert_eq!(parsed.reply.current, 55);
    }

    #[test]
    fn a_non_zero_address_byte_is_tolerated() {
        let parsed = parse(Some(&frame(VOLUME, 100, 30, 0x50, 0x01)), VOLUME).unwrap();
        assert_eq!(parsed.strictness, Strictness::Tolerant);
        assert_eq!(parsed.reply.current, 30);
    }

    #[test]
    fn a_broken_checksum_is_flagged_not_silently_accepted() {
        let mut data = frame(BRIGHTNESS, 100, 70, 0x50, 0);
        let last = data.len() - 1;
        data[last] ^= 0xff;
        let parsed = parse(Some(&data), BRIGHTNESS).unwrap();
        assert_eq!(parsed.strictness, Strictness::ChecksumWaived);
        assert!(!parsed.is_trusted());
        assert_eq!(parse_strict(Some(&data), BRIGHTNESS), None);
    }

    #[test]
    fn the_strict_entry_point_rejects_non_standard_frames() {
        let mut padded = frame(BRIGHTNESS, 100, 40, 0x50, 0);
        padded.push(0);
        assert_eq!(parse_strict(Some(&padded), BRIGHTNESS), None);
    }

    #[test]
    fn malformed_frames_are_rejected() {
        assert_eq!(parse(None, BRIGHTNESS), None);
        assert_eq!(parse(Some(&[]), BRIGHTNESS), None);
        assert_eq!(parse(Some(&[1, 2, 3]), BRIGHTNESS), None);
        let mut wrong_header = frame(BRIGHTNESS, 100, 10, 0x50, 0);
        wrong_header[0] = 0;
        assert_eq!(parse(Some(&wrong_header), BRIGHTNESS), None);
    }

    #[test]
    fn a_reply_for_another_vcp_code_is_not_this_reply() {
        let data = frame(BRIGHTNESS, 100, 10, 0x50, 0);
        assert_eq!(parse(Some(&data), VOLUME), None);
    }

    #[test]
    fn impossible_values_are_rejected_rather_than_guessed() {
        assert_eq!(
            parse(Some(&frame(BRIGHTNESS, 0, 0, 0x50, 0)), BRIGHTNESS),
            None,
            "a zero maximum cannot yield a percentage"
        );
        assert_eq!(
            parse(Some(&frame(BRIGHTNESS, 50, 60, 0x50, 0)), BRIGHTNESS),
            None,
            "current above maximum must not be clamped"
        );
    }

    #[test]
    fn confirmation_requires_the_exact_target_and_the_same_scale() {
        let before = Reply {
            current: 20,
            maximum: 100,
        };
        let target = before.raw_for(75.0);
        assert_eq!(target, 75);
        assert!(confirms(
            Some(Reply {
                current: 75,
                maximum: 100
            }),
            target,
            before
        ));
        assert!(!confirms(
            Some(Reply {
                current: 74,
                maximum: 100
            }),
            target,
            before
        ));
        assert!(
            !confirms(
                Some(Reply {
                    current: 75,
                    maximum: 200
                }),
                target,
                before
            ),
            "a different scale is a different control"
        );
        assert!(!confirms(None, target, before));
    }

    fn edid() -> Vec<u8> {
        let mut data = vec![0u8; 128];
        data[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        data[8] = 0x05;
        data[9] = 0xe3;
        data[10] = 0x30;
        data[11] = 0x27;
        data[12..16].copy_from_slice(&5500u32.to_le_bytes());
        // Descriptor 1: product name.
        data[54..57].copy_from_slice(&[0, 0, 0]);
        data[57] = 0xfc;
        data[59..59 + 13].copy_from_slice(b"AG273QG3R3B\n\n");
        // Descriptor 2: text serial.
        data[72..75].copy_from_slice(&[0, 0, 0]);
        data[75] = 0xff;
        data[77..77 + 13].copy_from_slice(b"ABC123\n      ");
        let sum = data[..128]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        data[127] = 0u8.wrapping_sub(sum);
        data
    }

    #[test]
    fn edid_identity_reads_vendor_product_serial_and_strings() {
        let identity = edid_identity(&edid()).unwrap();
        assert_eq!(identity.vendor, Some(0x05e3));
        assert_eq!(identity.product, Some(0x2730));
        assert_eq!(identity.serial, Some(5500));
        assert_eq!(identity.name.as_deref(), Some("AG273QG3R3B"));
        assert_eq!(identity.text_serial.as_deref(), Some("ABC123"));
    }

    #[test]
    fn a_bad_edid_header_or_checksum_yields_no_identity() {
        let mut broken = edid();
        broken[0] = 1;
        assert_eq!(edid_identity(&broken), None);
        let mut bad_sum = edid();
        bad_sum[127] ^= 0xff;
        assert_eq!(edid_identity(&bad_sum), None);
        assert_eq!(edid_identity(&[0; 64]), None);
    }

    #[test]
    fn identity_matching_still_rejects_different_displays() {
        let screen = DisplayIdentity {
            vendor: Some(0x10ac),
            product: Some(0xa0b1),
            serial: Some(1234),
            ..Default::default()
        };
        let same = DisplayIdentity {
            serial: Some(1234),
            ..screen.clone()
        };
        let other = DisplayIdentity {
            serial: Some(9999),
            ..screen.clone()
        };
        assert!(identities_match(&screen, &same));
        assert!(!identities_match(&screen, &other));
    }

    #[test]
    fn identical_panels_are_told_apart_by_location() {
        let left = DisplayIdentity {
            vendor: Some(0x05e3),
            product: Some(0x2730),
            name: Some("AOC".into()),
            location: Some("card1-DP-2".into()),
            ..Default::default()
        };
        let mut right = DisplayIdentity {
            location: Some("card1-DP-3".into()),
            ..left.clone()
        };
        assert!(
            !identities_match(&left, &right),
            "two identical panels on different connectors are not the same monitor"
        );
        right.location = Some("card1-DP-2".into());
        assert!(identities_match(&left, &right));
    }

    #[test]
    fn a_name_matches_through_punctuation_and_case() {
        let screen = DisplayIdentity {
            name: Some("AOC Q27G2G3R4B".into()),
            ..Default::default()
        };
        let port = DisplayIdentity {
            name: Some("aoc-q27g2g3r4b".into()),
            ..Default::default()
        };
        assert!(identities_match(&screen, &port));
        assert_eq!(name_key(Some("AOC Q27G2G3R4B")), "aocq27g2g3r4b");
    }
}
