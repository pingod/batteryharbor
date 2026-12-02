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

/// Sum the bit size of every main item with `main_tag` that belongs to `report_id`.
///
/// `main_tag` is the raw tag: 8 = Input, 9 = Output, 11 = Feature. `None` means the
/// descriptor is one the shape matcher must reject outright (long items, unbalanced
/// push/pop, implausible sizes); `Some(0)` means it parsed but declares no such report.
pub fn report_bits(descriptor: &[u8], report_id: u8, main_tag: u8) -> Option<u64> {
    if descriptor.is_empty() {
        return None;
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
            return None;
        }
        let size_code = (prefix & 0x03) as usize;
        let length = if size_code == 3 { 4 } else { size_code };
        if length > descriptor.len() - index {
            return None;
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
                        return None;
                    }
                    stack.push((size, count, id));
                }
                11 => match stack.pop() {
                    Some((s, c, i)) => {
                        size = s;
                        count = c;
                        id = i;
                    }
                    None => return None,
                },
                _ => {}
            }
        }
        if kind == 0 && tag == main_tag && id == u64::from(report_id) {
            if size > 4096 || count > 4096 {
                return None;
            }
            bits += size * count;
            if bits > 4096 * 8 {
                return None;
            }
        }
    }
    Some(bits)
}

/// Sum the bit size of every main item with `main_tag` that belongs to `report_id`, and
/// require it to equal `payload_length` bytes.
pub fn matches_report_shape(
    descriptor: &[u8],
    report_id: u8,
    main_tag: u8,
    payload_length: usize,
) -> bool {
    report_bits(descriptor, report_id, main_tag)
        .is_some_and(|bits| bits > 0 && bits == payload_length as u64 * 8)
}

/// The declared byte length of one report, including its ID byte when the device numbers
/// reports. `None` when the descriptor has no such report or its size is not whole bytes.
pub fn report_length(descriptor: &[u8], report_id: u8, main_tag: u8) -> Option<usize> {
    let bits = report_bits(descriptor, report_id, main_tag)?;
    if bits == 0 || bits % 8 != 0 {
        return None;
    }
    let id_bytes = usize::from(report_id != 0);
    Some(bits as usize / 8 + id_bytes)
}

/// One Feature main item as the descriptor declares it.
///
/// IOKit exposes a parsed element tree; on Linux there is none, so this is the equivalent for
/// the only consumers that need it: the standard-HID battery fallback and `hid list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureItem {
    pub usage_page: u16,
    pub usage: u16,
    pub report_id: u8,
    /// Bits per element.
    pub report_size: u32,
    pub report_count: u32,
    pub logical_minimum: i32,
    pub logical_maximum: i32,
}

/// A usage range is expanded into individual items, but a descriptor that declares a huge
/// range would otherwise allocate without bound.
const MAX_USAGE_RANGE: u32 = 64;

/// Every Feature main item, one per usage, with the globals in force at that point.
///
/// Malformed framing returns an empty list rather than a partial one: a support report or a
/// battery fallback built on half a descriptor would be a false claim about the device.
pub fn feature_items(descriptor: &[u8]) -> Vec<FeatureItem> {
    let mut items = Vec::new();
    let mut index = 0;
    let mut globals = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut usages: Vec<u16> = Vec::new();
    let mut usage_min: Option<u16> = None;
    let mut usage_max: Option<u16> = None;

    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == LONG_ITEM {
            if descriptor.len() - index < 2 {
                return Vec::new();
            }
            let length = usize::from(descriptor[index]);
            index += 2;
            if length > descriptor.len() - index {
                return Vec::new();
            }
            index += length;
            continue;
        }
        let size_code = (prefix & 0x03) as usize;
        let length = if size_code == 3 { 4 } else { size_code };
        if length > descriptor.len() - index {
            return Vec::new();
        }
        let mut value: u64 = 0;
        for offset in 0..length {
            value |= u64::from(descriptor[index + offset]) << (8 * offset);
        }
        index += length;
        let kind = (prefix >> 2) & 0x03;
        let tag = prefix >> 4;

        match kind {
            1 => match tag {
                0 => globals.usage_page = value as u16,
                1 => globals.logical_minimum = sign_extend(value, length),
                2 => globals.logical_maximum = sign_extend(value, length),
                7 => globals.report_size = value as u32,
                8 => globals.report_id = value as u8,
                9 => globals.report_count = value as u32,
                10 => {
                    if stack.len() == 16 {
                        return Vec::new();
                    }
                    stack.push(globals);
                }
                11 => match stack.pop() {
                    Some(restored) => globals = restored,
                    None => return Vec::new(),
                },
                _ => {}
            },
            2 => match tag {
                0 => usages.push(value as u16),
                1 => usage_min = Some(value as u16),
                2 => usage_max = Some(value as u16),
                _ => {}
            },
            _ => {
                // Main item. Locals apply to exactly one main item and are then cleared.
                if tag == 11 {
                    // An explicit Usage and a Usage Minimum/Maximum pair can both apply to
                    // the same main item; the order is explicit usages, then the range.
                    let mut declared = usages.clone();
                    match (usage_min, usage_max) {
                        (Some(min), Some(max)) if max >= min => {
                            let span = u32::from(max) - u32::from(min) + 1;
                            if span > MAX_USAGE_RANGE {
                                return Vec::new();
                            }
                            declared.extend(
                                (u32::from(min)..=u32::from(max)).map(|usage| usage as u16),
                            );
                        }
                        (Some(usage), None) | (None, Some(usage)) => declared.push(usage),
                        _ => {}
                    }
                    for usage in declared {
                        items.push(FeatureItem {
                            usage_page: globals.usage_page,
                            usage,
                            report_id: globals.report_id,
                            report_size: globals.report_size,
                            report_count: globals.report_count,
                            logical_minimum: globals.logical_minimum,
                            logical_maximum: globals.logical_maximum,
                        });
                    }
                }
                usages.clear();
                usage_min = None;
                usage_max = None;
            }
        }
    }

    if !stack.is_empty() {
        return Vec::new();
    }
    items
}

#[derive(Debug, Clone, Copy, Default)]
struct Globals {
    usage_page: u16,
    report_size: u32,
    report_count: u32,
    report_id: u8,
    logical_minimum: i32,
    logical_maximum: i32,
}

/// Item data is little-endian and signed for logical minimum/maximum.
fn sign_extend(value: u64, length: usize) -> i32 {
    match length {
        0 => 0,
        1 => i32::from(value as u8 as i8),
        2 => i32::from(value as u16 as i16),
        4 => value as u32 as i32,
        _ => value as i32,
    }
}

/// Whether the descriptor declares numbered reports. hidraw includes the report ID as the
/// first byte of every transfer only for such devices; unnumbered reports arrive without it.
pub fn numbered_reports(descriptor: &[u8]) -> bool {
    let mut index = 0;
    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == LONG_ITEM {
            if descriptor.len() - index < 2 {
                return false;
            }
            let length = usize::from(descriptor[index]);
            index += 2 + length;
            if index > descriptor.len() {
                return false;
            }
            continue;
        }
        let size_code = (prefix & 0x03) as usize;
        let length = if size_code == 3 { 4 } else { size_code };
        if length > descriptor.len() - index {
            return false;
        }
        // Global item, tag 8: Report ID.
        if (prefix >> 2) & 0x03 == 1 && prefix >> 4 == 8 {
            let mut value: u32 = 0;
            for offset in 0..length {
                value |= u32::from(descriptor[index + offset]) << (8 * offset);
            }
            if value != 0 {
                return true;
            }
        }
        index += length;
    }
    false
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
    fn report_length_counts_the_id_byte() {
        // Report 8, 16 bytes of input; report 0 is the unnumbered form.
        let numbered = [
            0x06, 0x02, 0xff, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x08, 0x75, 0x08, 0x95, 0x10, 0x81,
            0x02, 0xc0,
        ];
        assert_eq!(report_length(&numbered, 8, 8), Some(17));
        assert_eq!(report_length(&numbered, 8, 9), None);
        assert!(numbered_reports(&numbered));

        let unnumbered = [0x75, 0x08, 0x95, 0x04, 0x81, 0x02];
        assert_eq!(report_length(&unnumbered, 0, 8), Some(4));
        assert!(!numbered_reports(&unnumbered));
    }

    #[test]
    fn feature_items_carry_their_globals() {
        // Generic Device Controls / Battery Strength, report 5, 8-bit feature, 0..100.
        let descriptor = [
            0x06, 0x06, 0x00, 0x09, 0x20, 0xa1, 0x01, 0x85, 0x05, 0x15, 0x00, 0x25, 0x64, 0x75,
            0x08, 0x95, 0x01, 0x09, 0x20, 0xb1, 0x02, 0xc0,
        ];
        let items = feature_items(&descriptor);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].usage_page, 0x0006);
        assert_eq!(items[0].usage, 0x0020);
        assert_eq!(items[0].report_id, 5);
        assert_eq!(items[0].report_size, 8);
        assert_eq!(items[0].report_count, 1);
        assert_eq!(items[0].logical_maximum, 100);
    }

    #[test]
    fn feature_items_expand_a_usage_range_and_stop_at_a_main_item() {
        // No explicit Usage here: the range alone decides. A descriptor that lists both, as
        // real ones sometimes do, would yield the duplicate 0x20 twice.
        let descriptor = [
            0x06, 0x06, 0x00, 0x19, 0x20, 0x29, 0x22, 0x75, 0x08, 0x95, 0x03, 0xb1, 0x02, 0x75,
            0x08, 0x95, 0x01, 0x81, 0x02,
        ];
        let items = feature_items(&descriptor);
        assert_eq!(
            items.iter().map(|item| item.usage).collect::<Vec<_>>(),
            vec![0x20, 0x21, 0x22]
        );
        assert!(items.iter().all(|item| item.report_count == 3));
    }

    #[test]
    fn feature_items_only_include_feature_main_items() {
        // An input main item must not be listed: it cannot be read as a feature report.
        let descriptor = [
            0x06, 0x01, 0x00, 0x09, 0x02, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02,
        ];
        assert!(feature_items(&descriptor).is_empty());
    }

    #[test]
    fn malformed_feature_items_yield_nothing() {
        assert!(feature_items(&[0x75]).is_empty());
        // A Pop with nothing pushed.
        assert!(feature_items(&[0xb4, 0x75, 0x08, 0x95, 0x01, 0xb1, 0x02]).is_empty());
    }

    #[test]
    fn a_huge_usage_range_does_not_allocate() {
        let descriptor = [
            0x06, 0x06, 0x00, 0x19, 0x00, 0x2a, 0xff, 0xff, 0x75, 0x08, 0x95, 0x01, 0xb1, 0x02,
        ];
        assert!(feature_items(&descriptor).is_empty());
    }

    #[test]
    fn signed_logical_ranges_survive_parsing() {
        // Logical Minimum -100 (0x9c as one signed byte), Maximum 100.
        let descriptor = [
            0x06, 0x06, 0x00, 0x09, 0x20, 0x15, 0x9c, 0x25, 0x64, 0x75, 0x08, 0x95, 0x01, 0xb1,
            0x02,
        ];
        let items = feature_items(&descriptor);
        assert_eq!(items[0].logical_minimum, -100);
        assert_eq!(items[0].logical_maximum, 100);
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
