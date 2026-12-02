//! Minimal HID report-descriptor item parser.
//!
//! Only what the device table and the standard-HID fallback need: the first top-level
//! collection's usage, whether any vendor page is declared, and the summed bit size of a
//! report. Semantics are ported from the Swift `HIDReportMatcher` / `ReceiverTable` /
//! `SupportReportShape` so a record that matched on macOS matches here.

/// Long item marker. macOS rejects it in the shape matcher, so this does too.
const LONG_ITEM: u8 = 0xfe;

/// True when the descriptor declares at least one vendor usage page (0xFF00–0xFFFF).
pub fn has_vendor_collection(descriptor: &[u8]) -> bool {
    let mut index = 0;
    while index + 2 < descriptor.len() {
        // Usage Page (Global item, tag 0): 0x06 lo hi
        if descriptor[index] == 0x06 && descriptor[index + 2] == 0xff {
            return true;
        }
        index += 1;
    }
    false
}

/// The first top-level collection's (usage page, usage), which is what macOS exposes as the
/// device's primary usage. Linux's sysfs does not report it, so callers parse it here.
pub fn primary_usage(descriptor: &[u8]) -> Option<(u16, u16)> {
    let mut index = 0;
    let mut usage_page: u16 = 0;
    let mut first_usage: Option<u16> = None;
    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == LONG_ITEM {
            if descriptor.len() - index < 2 {
                return None;
            }
            let length = descriptor[index] as usize;
            index += 2 + length;
            if index > descriptor.len() {
                return None;
            }
            continue;
        }
        let size_code = (prefix & 0x03) as usize;
        let length = if size_code == 3 { 4 } else { size_code };
        if length > descriptor.len() - index {
            return None;
        }
        let mut value: u32 = 0;
        for offset in 0..length {
            value |= u32::from(descriptor[index + offset]) << (8 * offset);
        }
        index += length;
        let kind = (prefix >> 2) & 0x03;
        let tag = prefix >> 4;
        if kind == 1 {
            // Global
            if tag == 0 {
                usage_page = value as u16;
            }
        } else if kind == 2 {
            // Local
            if tag == 0 && first_usage.is_none() {
                first_usage = Some(value as u16);
            }
        } else if kind == 0 && tag == 10 {
            // Main: Collection. The first one is the top-level application collection.
            return first_usage.map(|usage| (usage_page, usage));
        }
    }
    None
}

/// Sum the bit size of every main item with `main_tag` that belongs to `report_id`, and
/// require it to equal `payload_length` bytes. `main_tag` is the raw tag: 8 = Input,
/// 9 = Output, 11 = Feature.
pub fn matches_report_shape(
    descriptor: &[u8],
    report_id: u8,
    main_tag: u8,
    payload_length: usize,
) -> bool {
    if descriptor.is_empty() {
        return false;
    }
    let mut index = 0;
    let mut bits: u64 = 0;
    let mut size: u64 = 0;
    let mut count: u64 = 0;
    let mut id: u64 = 0;
    let mut stack: Vec<(u64, u64, u64)> = Vec::new();

    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == LONG_ITEM {
            return false;
        }
        let size_code = (prefix & 0x03) as usize;
        let length = if size_code == 3 { 4 } else { size_code };
        if length > descriptor.len() - index {
            return false;
        }
        let mut value: u64 = 0;
        for offset in 0..length {
            value |= u64::from(descriptor[index + offset]) << (8 * offset);
        }
        index += length;
        let kind = (prefix >> 2) & 0x03;
        let tag = prefix >> 4;

        if kind == 1 {
            match tag {
                7 => size = value,
                8 => id = value,
                9 => count = value,
                10 => {
                    if stack.len() == 16 {
                        return false;
                    }
                    stack.push((size, count, id));
                }
                11 => match stack.pop() {
                    Some((s, c, i)) => {
                        size = s;
                        count = c;
                        id = i;
                    }
                    None => return false,
                },
                _ => {}
            }
        }
        if kind == 0 && tag == main_tag && id == u64::from(report_id) {
            if size > 4096 || count > 4096 {
                return false;
            }
            bits += size * count;
            if bits > 4096 * 8 {
                return false;
            }
        }
    }
    bits == payload_length as u64 * 8 && bits > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_usage_is_the_first_top_level_collection() {
        // Generic Desktop / Keyboard, then a vendor collection: the first wins.
        let descriptor = [
            0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0xc0, // keyboard
            0x06, 0x02, 0xff, 0x09, 0x02, 0xa1, 0x01, 0xc0, // vendor
        ];
        assert_eq!(primary_usage(&descriptor), Some((0x0001, 0x0006)));
    }

    #[test]
    fn report_shape_sums_input_items_for_one_id() {
        // Report ID 8, 16 bytes of input.
        let descriptor = [
            0x06, 0x02, 0xff, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x08, 0x75, 0x08, 0x95, 0x10, 0x81,
            0x02, 0xc0,
        ];
        assert!(matches_report_shape(&descriptor, 8, 8, 16));
        assert!(!matches_report_shape(&descriptor, 8, 8, 15));
        assert!(!matches_report_shape(&descriptor, 9, 8, 16));
    }

    #[test]
    fn truncated_items_are_rejected() {
        assert!(!matches_report_shape(&[0x75], 0, 8, 1));
    }

    #[test]
    fn pop_restores_the_report_id() {
        // Inside the push the ID is 2; after the pop the outer ID 1 is restored.
        let descriptor = [
            0x85, 0x01, 0x75, 0x08, 0x95, 0x02, 0xa4, 0x85, 0x02, 0x95, 0x01, 0x81, 0x02, 0xb4,
            0x95, 0x03, 0x81, 0x02,
        ];
        assert!(matches_report_shape(&descriptor, 1, 8, 3));
        assert!(matches_report_shape(&descriptor, 2, 8, 1));
        assert!(!matches_report_shape(&descriptor, 1, 8, 1));
    }
}
