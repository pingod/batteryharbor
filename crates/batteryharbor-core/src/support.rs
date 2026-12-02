//! Layout metadata for a support attachment, independent of device or protocol matching.
//!
//! Sums the payload bits (excluding the report ID byte) of every main item per direction and
//! report ID. It answers `None` rather than a partial summary when item framing, the layout
//! globals, or the limits do not permit one, so a support file never claims a layout the
//! descriptor does not actually declare.

const MAX_DESCRIPTOR_BYTES: usize = 65_536;
const MAX_PAYLOAD_BITS: u32 = 32_768;
const MAX_STACK_DEPTH: usize = 16;
const MAX_SHAPES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Direction {
    Input,
    Output,
    Feature,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SupportReportShape {
    pub direction: Direction,
    #[cfg_attr(feature = "serde", serde(rename = "reportID"))]
    pub report_id: u8,
    #[cfg_attr(feature = "serde", serde(rename = "payloadBits"))]
    pub payload_bits: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Globals {
    size: u32,
    count: u32,
    report_id: u8,
}

/// Summarises a report descriptor into its report shapes, sorted by report ID then direction.
pub fn summarize(descriptor: &[u8]) -> Option<Vec<SupportReportShape>> {
    if descriptor.len() > MAX_DESCRIPTOR_BYTES {
        return None;
    }

    let mut index = 0;
    let mut globals = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    // BTreeMap keeps the output deterministic before the final sort.
    let mut totals: std::collections::BTreeMap<(u8, Direction), u32> =
        std::collections::BTreeMap::new();
    let mut numbered: Option<bool> = None;

    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == 0xfe {
            // Read only the long item's length; skip its tag and payload as opaque bytes.
            if descriptor.len() - index < 2 {
                return None;
            }
            let length = usize::from(descriptor[index]);
            index += 2;
            if length > descriptor.len() - index {
                return None;
            }
            index += length;
            continue;
        }

        let size_code = usize::from(prefix & 0x03);
        let length = if size_code == 3 { 4 } else { size_code };
        if length > descriptor.len() - index {
            return None;
        }
        let payload_offset = index;
        index += length;

        let kind = prefix & 0xfc; // Both tag and type, without the length bits.
        match kind {
            0x74 | 0x94 => {
                // Report Size, Report Count
                if length == 0 {
                    return None;
                }
                let mut value: u32 = 0;
                for offset in 0..length {
                    value |= u32::from(descriptor[payload_offset + offset]) << (8 * offset);
                }
                if kind == 0x74 {
                    globals.size = value;
                } else {
                    globals.count = value;
                }
            }
            0x84 => {
                // Report ID
                if length != 1 || descriptor[payload_offset] == 0 {
                    return None;
                }
                globals.report_id = descriptor[payload_offset];
            }
            0xa4 => {
                // Push
                if length != 0 || stack.len() >= MAX_STACK_DEPTH {
                    return None;
                }
                stack.push(globals);
            }
            0xb4 => {
                // Pop
                if length != 0 {
                    return None;
                }
                let restored = stack.pop()?;
                globals = restored;
            }
            0x80 | 0x90 | 0xb0 => {
                // Input, Output, Feature, including constant padding.
                if length == 0 || globals.size == 0 || globals.count == 0 {
                    return None;
                }
                let has_report_id = globals.report_id != 0;
                if numbered.is_some_and(|previous| previous != has_report_id) {
                    return None;
                }
                numbered = Some(has_report_id);
                let direction = match kind {
                    0x80 => Direction::Input,
                    0x90 => Direction::Output,
                    _ => Direction::Feature,
                };
                let key = (globals.report_id, direction);
                let previous = totals.get(&key).copied();
                let subtotal = previous.unwrap_or(0);
                // Two u32 factors always fit in u64. Bound before adding or narrowing.
                let bits = u64::from(globals.size) * u64::from(globals.count);
                if (previous.is_none() && totals.len() >= MAX_SHAPES)
                    || bits > u64::from(MAX_PAYLOAD_BITS - subtotal)
                {
                    return None;
                }
                totals.insert(key, subtotal + bits as u32);
            }
            _ => {} // Ignore all other items without decoding their data.
        }
    }

    if !stack.is_empty() {
        return None;
    }

    let mut shapes: Vec<SupportReportShape> = totals
        .into_iter()
        .map(
            |((report_id, direction), payload_bits)| SupportReportShape {
                direction,
                report_id,
                payload_bits,
            },
        )
        .collect();
    shapes.sort_by(|left, right| {
        left.report_id
            .cmp(&right.report_id)
            .then_with(|| direction_rank(left.direction).cmp(&direction_rank(right.direction)))
    });
    Some(shapes)
}

/// Swift sorts by the raw string ("feature" < "input" < "output"), which is what a support
/// file already on disk contains.
fn direction_rank(direction: Direction) -> u8 {
    match direction {
        Direction::Feature => 0,
        Direction::Input => 1,
        Direction::Output => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(direction: Direction, report_id: u8, payload_bits: u32) -> SupportReportShape {
        SupportReportShape {
            direction,
            report_id,
            payload_bits,
        }
    }

    #[test]
    fn sums_unnumbered_main_items_including_constant_padding() {
        let wrapped = [
            0xfe, // Not part of the descriptor (nonzero slice index).
            0x75, 3, 0x95, 2, 0x81, 0x02, // 6 data bits
            0x75, 1, 0x95, 3, 0x81, 0x01, // 3 constant bits
            0x95, 1, 0x81, 0x02, // 1 data bit, inheriting Report Size
        ];
        assert_eq!(
            summarize(&wrapped[1..]),
            Some(vec![shape(Direction::Input, 0, 10)])
        );
    }

    #[test]
    fn separates_directions_and_ids_and_sorts_without_counting_the_prefix() {
        let descriptor = [
            0x75, 4, 0x95, 2, 0x85, 0xff, 0x91, 0x02, // ID 255 output: 8 bits
            0x85, 2, 0x81, 0x02, // ID 2 input: 8 bits
            0x95, 3, 0x91, 0x02, // ID 2 output: 12 bits
            0x95, 4, 0xb1, 0x02, // ID 2 feature: 16 bits
            0x85, 0xff, 0x95, 5, 0x81, 0x02, // ID 255 input: 20 bits
        ];
        assert_eq!(
            summarize(&descriptor),
            Some(vec![
                shape(Direction::Feature, 2, 16),
                shape(Direction::Input, 2, 8),
                shape(Direction::Output, 2, 12),
                shape(Direction::Input, 255, 20),
                shape(Direction::Output, 255, 8),
            ])
        );
    }

    #[test]
    fn nested_push_pop_restores_size_count_and_id() {
        let descriptor = [
            0x85, 2, 0x75, 3, 0x95, 4, 0x81, 0x02, 0xa4, 0x85, 9, 0x75, 2, 0x95, 5, 0x81, 0x02,
            0xa4, 0x85, 6, 0x75, 7, 0x95, 1, 0xb1, 0x02, 0xb4, 0x81, 0x02, 0xb4, 0x81, 0x02,
        ];
        assert_eq!(
            summarize(&descriptor),
            Some(vec![
                shape(Direction::Input, 2, 24),
                shape(Direction::Feature, 6, 7),
                shape(Direction::Input, 9, 20),
            ])
        );
    }

    #[test]
    fn truncation_is_rejected_rather_than_returning_a_partial_layout() {
        let valid: [u8; 6] = [0x75, 1, 0x95, 1, 0x81, 0x02];
        let truncated: [&[u8]; 5] = [
            &[0x85],                   // Short item missing its value.
            &[0x0b, 0xaa, 0xbb, 0xcc], // Ignored short item whose size code means four bytes.
            &[0xfe],                   // Long item missing length and tag.
            &[0xfe, 0x00],             // Long item missing tag.
            &[0xfe, 0x02, 0xbe, 0xff], // Long item missing a payload byte.
        ];
        for (index, suffix) in truncated.iter().enumerate() {
            let mut descriptor = valid.to_vec();
            descriptor.extend_from_slice(suffix);
            assert_eq!(summarize(&descriptor), None, "truncated fixture {index}");
        }
    }

    #[test]
    fn malformed_layout_items_are_rejected() {
        let malformed: [&[u8]; 7] = [
            &[0x75, 8, 0x81, 0x02], // Report Count has not been set.
            &[0x74],                // Report Size has no value.
            &[0x85, 0],             // Zero is reserved (unnumbered reports omit Report ID).
            &[0x86, 0, 1],          // Report ID does not fit in one byte.
            &[0xa5, 0, 0xb4],       // Push must not carry a value.
            &[0xa4, 0xb5, 0],       // Pop must not carry a value.
            &[0x75, 8, 0x95, 1, 0x81, 0x02, 0x85, 1, 0x81, 0x02], // Mixed numbered and unnumbered.
        ];
        for (index, descriptor) in malformed.iter().enumerate() {
            assert_eq!(summarize(descriptor), None, "malformed fixture {index}");
        }
    }

    #[test]
    fn stack_depth_is_bounded_and_must_balance() {
        fn balanced(depth: usize) -> Vec<u8> {
            let mut descriptor = vec![0xa4; depth];
            descriptor.extend(std::iter::repeat_n(0xb4, depth));
            descriptor
        }

        assert_eq!(summarize(&balanced(16)), Some(vec![]));
        assert_eq!(summarize(&balanced(17)), None);
        assert_eq!(summarize(&[0xb4]), None);
        assert_eq!(summarize(&[0xa4, 0xa4, 0xb4]), None);
    }

    #[test]
    fn long_items_and_usage_or_string_items_never_enter_the_summary() {
        let globals: [u8; 6] = [0x85, 17, 0x75, 3, 0x95, 4];
        let unrelated_short_items: [u8; 7] = [0x06, 0x34, 0xff, 0x09, 0xd3, 0x79, 0x66];
        // Includes bytes that would change the ID, add a report, and unbalance the stack if decoded.
        let mut opaque_payload = vec![0x85, 0x7f, 0x91, 0x02, 0xa4];
        opaque_payload.extend_from_slice(b"fixture text");
        let main_items: [u8; 2] = [0x81, 0x02];

        let mut descriptor = globals.to_vec();
        descriptor.extend_from_slice(&unrelated_short_items);
        descriptor.extend_from_slice(&[0xfe, opaque_payload.len() as u8, 0xbb]);
        descriptor.extend_from_slice(&opaque_payload);
        descriptor.extend_from_slice(&main_items);

        let shapes = summarize(&descriptor).unwrap();
        let mut plain = globals.to_vec();
        plain.extend_from_slice(&main_items);
        assert_eq!(summarize(&plain), Some(shapes.clone()));
        assert_eq!(shapes, vec![shape(Direction::Input, 17, 12)]);
    }

    #[test]
    fn the_descriptor_byte_limit_is_enforced() {
        assert_eq!(summarize(&[]), Some(vec![]));
        let report: [u8; 6] = [0x75, 1, 0x95, 1, 0x81, 0x02];
        // Pad with ignored, zero-length short items so only the byte limit is crossed.
        let mut descriptor = vec![0x0c; MAX_DESCRIPTOR_BYTES - report.len()];
        descriptor.extend_from_slice(&report);
        assert_eq!(
            summarize(&descriptor),
            Some(vec![shape(Direction::Input, 0, 1)])
        );
        descriptor.push(0x0c);
        assert_eq!(summarize(&descriptor), None);
    }

    #[test]
    fn the_payload_bit_limit_is_per_shape_and_includes_all_main_items() {
        let mut descriptor = vec![
            0x77, 0x08, 0x00, 0x00, 0x00, // 4-byte Report Size = 8
            0x96, 0x00, 0x10, // 2-byte Report Count = 4096
            0x81, 0x02, 0x91, 0x02,
        ];
        assert_eq!(
            summarize(&descriptor),
            Some(vec![
                shape(Direction::Input, 0, 32_768),
                shape(Direction::Output, 0, 32_768),
            ])
        );
        descriptor.extend_from_slice(&[0x95, 1, 0x81, 0x02]);
        assert_eq!(summarize(&descriptor), None);

        let huge_product = [
            0x77, 0xff, 0xff, 0xff, 0xff, 0x97, 0xff, 0xff, 0xff, 0xff, 0x81, 0x02,
        ];
        assert_eq!(summarize(&huge_product), None);
    }

    #[test]
    fn the_shape_limit_rejects_rather_than_truncating() {
        let mut descriptor = vec![0x75, 1, 0x95, 1];
        for id in (1..=32u8).rev() {
            descriptor.extend_from_slice(&[0x85, id, 0x81, 0x02]);
        }
        descriptor.extend_from_slice(&[0x85, 1, 0x81, 0x01]); // Still the same shape.
        let shapes = summarize(&descriptor).unwrap();
        let expected: Vec<SupportReportShape> = (1..=32u8)
            .map(|id| shape(Direction::Input, id, if id == 1 { 2 } else { 1 }))
            .collect();
        assert_eq!(shapes, expected);
        descriptor.extend_from_slice(&[0xb1, 0x02]); // A distinct direction counts as another shape.
        assert_eq!(summarize(&descriptor), None);
    }
}
