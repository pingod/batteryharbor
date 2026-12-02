//! The standard HID battery usages: Battery Strength and Relative State of Charge.

use crate::reading::BatteryReading;
use crate::receiver_table::HIDElementInfo;

/// Usage page, usage, and a human label, in the order worth trying.
pub const USAGES: [(u16, u16, &str); 2] = [
    (0x0006, 0x0020, "Battery Strength"),
    // Remaining Capacity (0x66) is a quantity, and Absolute State of Charge (0x65) is
    // relative to design capacity. Neither is the normal runtime battery percentage.
    (0x0085, 0x0064, "Relative State of Charge"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardField {
    pub usage_page: u16,
    pub usage: u16,
    pub label: &'static str,
    pub report_id: u8,
    pub logical_max: i32,
    /// Fields are not required to start at zero; a 0…1000 or a 20…80 range both occur.
    pub logical_min: i32,
    /// 8 or 16. The transport reads whole bytes, so this decides the payload size.
    pub report_size: u32,
    pub is_feature: bool,
}

impl StandardField {
    /// Bytes this field occupies inside its Feature report.
    pub fn byte_count(&self) -> usize {
        (self.report_size / 8) as usize
    }
}

pub struct StandardBattery;

impl StandardBattery {
    pub fn label(page: u16, usage: u16) -> Option<&'static str> {
        USAGES
            .iter()
            .find(|(p, u, _)| *p == page && *u == usage)
            .map(|(_, _, label)| *label)
    }

    /// Maps a raw field value through its declared logical range. A range that does not start
    /// at zero is honoured rather than rejected, and there is no 8-bit ceiling: a device that
    /// reports 0…1000 is scaled like any other.
    pub fn percent(raw: i64, logical_min: i64, logical_max: i64) -> Option<u8> {
        if logical_max <= logical_min || raw < logical_min || raw > logical_max {
            return None;
        }
        let span = (logical_max - logical_min) as f64;
        let value = ((raw - logical_min) as f64 / span * 100.0).round();
        Some(value as u8)
    }

    /// Decode one Feature report read for `field`. A numbered report includes its ID before
    /// the Feature payload; a truncated response containing only the ID is not a reading.
    pub fn decode(field: &StandardField, report: &[u8]) -> Option<BatteryReading> {
        if !field.is_feature {
            return None;
        }
        let id_bytes = if field.report_id == 0 { 0 } else { 1 };
        let expected = id_bytes + field.byte_count();
        if report.len() != expected {
            return None;
        }
        if field.report_id != 0 && report.first() != Some(&field.report_id) {
            return None;
        }
        let payload = &report[id_bytes..];
        let mut raw: i64 = 0;
        for (index, byte) in payload.iter().enumerate() {
            raw |= i64::from(*byte) << (8 * index);
        }
        let percent = Self::percent(
            raw,
            i64::from(field.logical_min),
            i64::from(field.logical_max),
        )?;
        Some(BatteryReading::new(Some(percent)))
    }

    /// Only accept one unambiguous battery field occupying its entire Feature payload.
    ///
    /// macOS reads the parsed element tree instead of re-implementing item parsing, which
    /// also removes two coverage holes a hand-written parser had: a field wider than 8 bits,
    /// and a logical range that does not start at zero.
    pub fn field(elements: &[HIDElementInfo]) -> Option<StandardField> {
        // Prefer the documented order: Battery Strength first, then Relative State of Charge.
        // More than one candidate means the device is ambiguous about which byte is the
        // level, and guessing is worse than declining.
        let mut candidates: Vec<(StandardField, usize)> = Vec::new();
        for element in elements.iter().filter(|element| element.is_feature) {
            let Some(label) = Self::label(element.usage_page, element.usage) else {
                continue;
            };
            if element.report_count != 1
                || !(element.report_size == 8 || element.report_size == 16)
                || element.logical_maximum <= element.logical_minimum
            {
                continue;
            }
            let priority = USAGES
                .iter()
                .position(|(p, u, _)| *p == element.usage_page && *u == element.usage)
                .unwrap_or(USAGES.len());
            candidates.push((
                StandardField {
                    usage_page: element.usage_page,
                    usage: element.usage,
                    label,
                    report_id: element.report_id,
                    logical_max: element.logical_maximum,
                    logical_min: element.logical_minimum,
                    report_size: element.report_size,
                    is_feature: true,
                },
                priority,
            ));
        }
        if candidates.len() != 1 {
            return None;
        }
        candidates.pop().map(|(field, _)| field)
    }

    /// The Feature elements a parsed descriptor declares on the battery usage pages.
    ///
    /// IOKit hands macOS this list directly; on Linux the descriptor is all there is, so the
    /// same filter runs over [`crate::hid::descriptor::feature_items`].
    pub fn elements(descriptor: &[u8]) -> Vec<HIDElementInfo> {
        crate::hid::descriptor::feature_items(descriptor)
            .into_iter()
            .filter(|item| Self::label(item.usage_page, item.usage).is_some())
            .map(|item| HIDElementInfo {
                usage_page: item.usage_page,
                usage: item.usage,
                report_id: item.report_id,
                report_size: item.report_size,
                report_count: item.report_count,
                logical_minimum: item.logical_minimum,
                logical_maximum: item.logical_maximum,
                is_feature: true,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(
        page: u16,
        usage: u16,
        report_id: u8,
        size: u32,
        min: i32,
        max: i32,
    ) -> HIDElementInfo {
        HIDElementInfo {
            usage_page: page,
            usage,
            report_id,
            report_size: size,
            report_count: 1,
            logical_minimum: min,
            logical_maximum: max,
            is_feature: true,
        }
    }

    #[test]
    fn a_single_battery_field_is_accepted() {
        let field = StandardBattery::field(&[element(0x0006, 0x0020, 2, 8, 0, 100)]).unwrap();
        assert_eq!(field.report_id, 2);
        assert_eq!(field.label, "Battery Strength");
    }

    #[test]
    fn two_candidates_decline_rather_than_guess() {
        let elements = [
            element(0x0006, 0x0020, 2, 8, 0, 100),
            element(0x0085, 0x0064, 2, 8, 0, 100),
        ];
        assert_eq!(StandardBattery::field(&elements), None);
    }

    #[test]
    fn numbered_report_is_decoded_with_its_id() {
        let field = StandardBattery::field(&[element(0x0006, 0x0020, 2, 8, 0, 100)]).unwrap();
        assert_eq!(
            StandardBattery::decode(&field, &[0x02, 0x5a]),
            Some(BatteryReading::new(Some(90)))
        );
        // Wrong ID, or only the ID, is not a reading.
        assert_eq!(StandardBattery::decode(&field, &[0x03, 0x5a]), None);
        assert_eq!(StandardBattery::decode(&field, &[0x02]), None);
    }

    #[test]
    fn a_non_zero_logical_range_is_scaled() {
        assert_eq!(StandardBattery::percent(20, 20, 80), Some(0));
        assert_eq!(StandardBattery::percent(50, 20, 80), Some(50));
        assert_eq!(StandardBattery::percent(19, 20, 80), None);
    }

    #[test]
    fn sixteen_bit_field_reads_little_endian() {
        let field = StandardBattery::field(&[element(0x0006, 0x0020, 0, 16, 0, 1000)]).unwrap();
        assert_eq!(field.byte_count(), 2);
        assert_eq!(
            StandardBattery::decode(&field, &[0xe8, 0x03]),
            Some(BatteryReading::new(Some(100)))
        );
    }
}
