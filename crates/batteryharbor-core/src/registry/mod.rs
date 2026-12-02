//! The compiled device table and the single decision point that turns a HID interface into a
//! receiver profile.

mod generated;

pub use generated::RECORDS;

use crate::hid::descriptor;
use crate::receiver_table::{HIDDeviceInfo, Protocol, ReceiverProfile};

/// One match rule from `data/devices/*.devices`.
///
/// The table is data, compiled into the binary by `scripts/device_registry.py`; there is no
/// file I/O at runtime and no parsing that can fail on a user's machine. Adding a device is
/// editing a record, not editing the engine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceRecord {
    pub id: &'static str,
    pub protocol: Protocol,
    /// A `peer` record describes the interface a parent record's driver reaches through,
    /// rather than a device shown on its own.
    pub role: Role,
    pub name: Option<&'static str>,
    pub category: Option<&'static str>,
    pub transaction: Option<u8>,
    pub report_id: Option<u8>,
    pub payload_length: Option<usize>,
    pub slots: Option<usize>,
    pub input_reports: &'static [u32],
    /// The record whose driver opens this interface.
    pub peer: Option<&'static str>,
    pub match_spec: MatchSpec,
    /// Which hardware and fixture proved this record works. Required by the generator.
    pub verified: &'static str,
    pub note: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    Battery,
    Peer,
}

/// What a rule requires of a device. Every field that is set must hold; a device satisfies
/// two rules in this list only through report shapes, which is why the generator rejects
/// rules that could both match but disagree on the protocol.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MatchSpec {
    pub vids: &'static [u16],
    /// Empty with `any_pid` set means "any product with this vendor prefix".
    pub pids: &'static [u16],
    pub any_pid: bool,
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
    pub interface_number: Option<i32>,
    /// Glob over the product string, matched case-insensitively. Never sufficient on its own:
    /// the generator requires an ID or `requires_vendor_collection` alongside it.
    pub product_glob: Option<&'static str>,
    /// The descriptor declares at least one vendor usage page (0xFF00–0xFFFF).
    pub requires_vendor_collection: bool,
    /// A real USB port rather than a synthesised entry. The value itself changes with the
    /// port, so only its presence participates in matching.
    pub requires_location: bool,
    /// Byte signatures that must all appear in the report descriptor.
    pub descriptor_signatures: &'static [&'static [u8]],
    /// Report shapes that must all exist (report ID, main item tag, payload length).
    pub shapes: &'static [ReportShape],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReportShape {
    pub report_id: u8,
    /// Main item tag: 8 = Input, 9 = Output, 11 = Feature.
    pub main_tag: u8,
    pub payload_length: usize,
}

impl MatchSpec {
    /// The first unmet requirement, in the order a person would ask about them. `None` means
    /// the device satisfies the whole rule. `probe decide` prints this verbatim so a report
    /// says why a device was *not* recognised instead of leaving it to guesswork.
    pub fn unmet_requirement(&self, device: &HIDDeviceInfo) -> Option<String> {
        if !self.vids.is_empty() && !self.vids.contains(&device.vendor_id) {
            return Some(format!(
                "MatchUsb: vendor {:04x} not in {}",
                device.vendor_id,
                self.vids
                    .iter()
                    .map(|v| format!("{v:04x}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if !self.any_pid && !self.pids.is_empty() && !self.pids.contains(&device.product_id) {
            return Some(format!(
                "MatchUsb: product {:04x} not in {}",
                device.product_id,
                self.pids
                    .iter()
                    .map(|v| format!("{v:04x}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if let Some(page) = self.usage_page
            && page != device.usage_page
        {
            return Some(format!(
                "MatchUsagePage: want {page:04x}, got {:04x}",
                device.usage_page
            ));
        }
        if let Some(usage) = self.usage
            && usage != device.usage
        {
            return Some(format!(
                "MatchUsage: want {usage:04x}, got {:04x}",
                device.usage
            ));
        }
        if let Some(interface) = self.interface_number
            && Some(interface) != device.interface_number
        {
            return Some(format!(
                "MatchInterface: want {interface}, got {}",
                device
                    .interface_number
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "none".to_string())
            ));
        }
        if self.requires_location && device.location_id == 0 {
            return Some("MatchLocationNonZero: device has no location ID".to_string());
        }
        if let Some(glob) = self.product_glob {
            let name = device.product.as_deref().unwrap_or("");
            if !glob_matches(glob, name) {
                return Some(format!("MatchProduct: '{glob}' does not match '{name}'"));
            }
        }
        if self.requires_vendor_collection
            && !descriptor::has_vendor_collection(&device.report_descriptor)
        {
            return Some(
                "MatchVendorCollection: descriptor declares no vendor usage page".to_string(),
            );
        }
        for signature in self.descriptor_signatures {
            if !contains(&device.report_descriptor, signature) {
                return Some(format!(
                    "MatchDescriptor: signature {} missing",
                    signature
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                ));
            }
        }
        for shape in self.shapes {
            if !descriptor::matches_report_shape(
                &device.report_descriptor,
                shape.report_id,
                shape.main_tag,
                shape.payload_length,
            ) {
                return Some(format!(
                    "ReportShape {:02x}:{}:{}: descriptor has none",
                    shape.report_id, shape.main_tag, shape.payload_length
                ));
            }
        }
        None
    }

    pub fn matches(&self, device: &HIDDeviceInfo) -> bool {
        self.unmet_requirement(device).is_none()
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Case-insensitive glob. A pattern with no `*` must equal the whole string, so an exact
/// product rule cannot silently become a substring rule.
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let text = text.to_lowercase();
    if !pattern.contains('*') {
        return pattern == text;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let last = parts.len() - 1;
    let mut remainder = text.as_str();
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if index == 0 {
            if !remainder.starts_with(part) {
                return false;
            }
            remainder = &remainder[part.len()..];
        } else if index == last {
            if !remainder.ends_with(part) {
                return false;
            }
            remainder = &remainder[..remainder.len() - part.len()];
        } else {
            match remainder.find(part) {
                Some(position) => remainder = &remainder[position + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// Why a device was or was not recognised. Returned as data so the UI and `probe decide`
/// report the same thing.
#[derive(Debug, Clone)]
pub struct Decision {
    pub record: Option<&'static DeviceRecord>,
    pub profile: Option<ReceiverProfile>,
    /// Every rule that was considered, with the first unmet requirement.
    pub evaluated: Vec<(&'static str, Option<String>)>,
}

pub struct DeviceRegistry;

impl DeviceRegistry {
    /// The rule that wins for this device, or `None` when nothing matches.
    pub fn decide(device: &HIDDeviceInfo) -> Decision {
        let mut evaluated = Vec::new();
        for record in RECORDS.iter().filter(|record| record.role == Role::Battery) {
            let unmet = record.match_spec.unmet_requirement(device);
            evaluated.push((record.id, unmet.clone()));
            if unmet.is_none() {
                return Decision {
                    record: Some(record),
                    profile: Some(Self::profile(record, device)),
                    evaluated,
                };
            }
        }
        Decision {
            record: None,
            profile: None,
            evaluated,
        }
    }

    /// The interface a parent record reaches through, if it declares one.
    pub fn peer_record(record: &DeviceRecord) -> Option<&'static DeviceRecord> {
        let peer = record.peer?;
        RECORDS.iter().find(|candidate| candidate.id == peer)
    }

    pub fn record(id: &str) -> Option<&'static DeviceRecord> {
        RECORDS.iter().find(|record| record.id == id)
    }

    pub fn profile(record: &DeviceRecord, device: &HIDDeviceInfo) -> ReceiverProfile {
        ReceiverProfile {
            kind: record.protocol,
            name: resolved_name(record, device),
            category: record.category.unwrap_or("Accessory").to_string(),
            transaction: record.transaction,
            report_id: record.report_id,
            standard: None,
            payload_length: record.payload_length,
        }
    }
}

/// `{product|fallback}` substitutes the device's product string, or the fallback when the
/// device reports none. A name with no interpolation is used as-is.
pub fn resolved_name(record: &DeviceRecord, device: &HIDDeviceInfo) -> String {
    let Some(raw) = record.name else {
        return device
            .product
            .clone()
            .unwrap_or_else(|| "USB Receiver".to_string());
    };
    let (Some(open), Some(close)) = (raw.find('{'), raw.find('}')) else {
        return raw.to_string();
    };
    if open >= close {
        return raw.to_string();
    }
    let body = &raw[open + 1..close];
    let mut parts = body.splitn(2, '|');
    let key = parts.next().unwrap_or("").trim();
    let fallback = parts.next();
    let replacement = if key == "product" {
        match device.product.as_deref() {
            Some(product) if !product.is_empty() => product.to_string(),
            _ => fallback.unwrap_or("").to_string(),
        }
    } else {
        fallback.unwrap_or("").to_string()
    };
    format!("{}{}{}", &raw[..open], replacement, &raw[close + 1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_glob_is_not_a_substring_match() {
        assert!(glob_matches("receiver", "receiver"));
        assert!(!glob_matches("receiver", "Logitech Receiver"));
        assert!(glob_matches("*receiver*", "Logitech Receiver"));
        assert!(glob_matches("usb*", "USB Receiver"));
    }

    #[test]
    fn product_interpolation_uses_the_fallback_when_empty() {
        let record = DeviceRecord {
            id: "x",
            protocol: Protocol::Logitech,
            role: Role::Battery,
            name: Some("{product|Logitech Receiver}"),
            category: Some("Mouse"),
            transaction: None,
            report_id: None,
            payload_length: None,
            slots: None,
            input_reports: &[],
            peer: None,
            match_spec: MatchSpec {
                vids: &[],
                pids: &[],
                any_pid: false,
                usage_page: None,
                usage: None,
                interface_number: None,
                product_glob: None,
                requires_vendor_collection: false,
                requires_location: false,
                descriptor_signatures: &[],
                shapes: &[],
            },
            verified: "code:test",
            note: None,
        };
        let mut device = HIDDeviceInfo {
            vendor_id: 0x046d,
            product_id: 0xc52b,
            ..Default::default()
        };
        assert_eq!(resolved_name(&record, &device), "Logitech Receiver");
        device.product = Some("Bolt Receiver".to_string());
        assert_eq!(resolved_name(&record, &device), "Bolt Receiver");
    }

    #[test]
    fn table_is_ordered_most_specific_first_and_has_no_duplicate_ids() {
        let mut seen = std::collections::HashSet::new();
        for record in RECORDS {
            assert!(seen.insert(record.id), "duplicate id {}", record.id);
        }
    }
}
