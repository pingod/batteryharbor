//! Receiver identity: the HID interface model the device table matches on, and the compiled
//! table's fallback rules.

use crate::hid::descriptor;
use crate::protocols::standard::{StandardBattery, StandardField};
use crate::registry::{self, DeviceRegistry};

/// The vendor protocol a receiver speaks. `None` is "not a receiver"; `StandardHid` is the
/// fallback for a device that declares a standard HID battery usage instead of a vendor frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Protocol {
    #[default]
    None,
    Qhw,
    Logitech,
    Yjx,
    AulaF75,
    AulaSc580,
    Razer,
    Keychron,
    Glorious,
    SteelSeries,
    Compx,
    Mchose,
    AtkKeyboard,
    AsusMouse,
    AsusOmni,
    KeychronLink,
    EndgameGear,
    Vaxee,
    NordicDongle,
    Pmo,
    StandardHid,
}

/// One HID interface as the OS reports it.
///
/// The parts of one HID element that the battery lookup needs, materialised so tests can
/// build them without hardware and so the lookup does not re-parse the descriptor by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HIDElementInfo {
    pub usage_page: u16,
    pub usage: u16,
    pub report_id: u8,
    /// Bits per element.
    pub report_size: u32,
    pub report_count: u32,
    pub logical_minimum: i32,
    pub logical_maximum: i32,
    pub is_feature: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HIDDeviceInfo {
    pub vendor_id: u16,
    pub product_id: u16,
    pub product: Option<String>,
    pub transport: String,
    pub usage_page: u16,
    pub usage: u16,
    /// A stable per-port identifier. macOS uses the IOKit location; Linux hashes the USB
    /// port path. Zero means "synthesised entry, not a real port".
    pub location_id: u32,
    pub interface_number: Option<i32>,
    pub report_descriptor: Vec<u8>,
    /// Feature elements that could carry a standard battery level, if the caller supplied
    /// them. Empty means "not inspected", and the standard-HID fallback then declines
    /// instead of guessing from the raw descriptor.
    pub battery_elements: Vec<HIDElementInfo>,
}

impl HIDDeviceInfo {
    pub fn is_usb(&self) -> bool {
        self.transport == "USB"
    }

    /// `vid:pid:location`, used as the persisted preference key.
    pub fn physical_id(&self) -> String {
        format!(
            "{:04x}:{:04x}:{}",
            self.vendor_id, self.product_id, self.location_id
        )
    }
}

/// A recognised receiver: the protocol, the display name, and how to talk to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiverProfile {
    pub kind: Protocol,
    pub name: String,
    pub category: String,
    pub transaction: Option<u8>,
    pub report_id: Option<u8>,
    /// Where and how the standard-HID battery field is read (`.standardHID` only).
    pub standard: Option<StandardField>,
    /// Output report payload length for protocols that exist in more than one report size.
    pub payload_length: Option<usize>,
}

/// The single decision point that turns a HID interface into a receiver profile.
pub struct ReceiverTable;

impl ReceiverTable {
    pub fn kind(device: &HIDDeviceInfo) -> Protocol {
        Self::profile(device)
            .map(|profile| profile.kind)
            .unwrap_or(Protocol::None)
    }

    /// The interface the ASUS OMNI driver reads the battery through. The rule lives in the
    /// device table as a `peer` record; this only asks it.
    pub fn is_asus_omni_battery_interface(device: &HIDDeviceInfo) -> bool {
        let Some(omni) = DeviceRegistry::record("asus.omni") else {
            return false;
        };
        match DeviceRegistry::peer_record(omni) {
            Some(peer) => peer.match_spec.matches(device),
            None => false,
        }
    }

    /// A vendor HID collection whose product name says "receiver"/"dongle" but that no
    /// protocol recognises. Surfacing it turns "nothing happens when I plug it in" into a
    /// report we can act on, without opening or querying the device.
    ///
    /// Keyboards hide their vendor collection behind a normal keyboard top-level usage, so
    /// the primary usage page alone is not enough: a dongle whose descriptor declares any
    /// vendor page (0xFF00 and up) counts even when the interface presents as a keyboard.
    pub fn looks_like_receiver(device: &HIDDeviceInfo) -> bool {
        if !device.is_usb() {
            return false;
        }
        let name = device.product.as_deref().unwrap_or("").to_lowercase();
        if !(name.contains("receiver") || name.contains("dongle")) {
            return false;
        }
        device.usage_page >= 0xff00 || descriptor::has_vendor_collection(&device.report_descriptor)
    }

    /// The compiled device table decides; `StandardHid` is the fallback for devices that
    /// declare a standard battery usage instead of a vendor frame.
    pub fn profile(device: &HIDDeviceInfo) -> Option<ReceiverProfile> {
        if !device.is_usb() {
            return None;
        }
        if let Some(profile) = registry::DeviceRegistry::decide(device).profile {
            return Some(profile);
        }
        Self::standard_profile(device)
    }

    /// Last resort: the device itself declares a standard battery usage. This covers
    /// receivers whose vendor frame nobody has mapped, without accepting them by brand.
    /// Top-level mouse/keyboard input collections are skipped so we never open the HID that
    /// drives the pointer, and known wired-only devices stay out.
    fn standard_profile(device: &HIDDeviceInfo) -> Option<ReceiverProfile> {
        if !device.is_usb() || !(device.usage_page >= 0xff00 || device.usage_page == 0x0006) {
            return None;
        }
        let field = StandardBattery::field(&device.battery_elements)?;
        let category = Self::standard_category(device);
        let name = match device.product.as_deref() {
            Some(product) if !product.is_empty() => product.to_string(),
            _ => "USB Receiver".to_string(),
        };
        Some(ReceiverProfile {
            kind: Protocol::StandardHid,
            name,
            category,
            transaction: None,
            report_id: None,
            standard: Some(field),
            payload_length: None,
        })
    }

    fn standard_category(device: &HIDDeviceInfo) -> String {
        match (device.usage_page, device.usage) {
            (1, 6) => "Keyboard".to_string(),
            (1, 2) => "Mouse".to_string(),
            (1, 0x80) => "System".to_string(),
            _ => "Accessory".to_string(),
        }
    }
}

impl Protocol {
    /// The Swift-era spelling, used by the golden decision tests and `probe decide` output so
    /// the Linux CLI reports the same protocol names as the macOS app.
    pub fn raw_value(self) -> &'static str {
        match self {
            Self::None => "nil",
            Self::Qhw => "qhw",
            Self::Logitech => "logitech",
            Self::Yjx => "yjx",
            Self::AulaF75 => "aulaF75",
            Self::AulaSc580 => "aulaSC580",
            Self::Razer => "razer",
            Self::Keychron => "keychron",
            Self::Glorious => "glorious",
            Self::SteelSeries => "steelSeries",
            Self::Compx => "compx",
            Self::Mchose => "mchose",
            Self::AtkKeyboard => "atkKeyboard",
            Self::AsusMouse => "asusMouse",
            Self::AsusOmni => "asusOmni",
            Self::KeychronLink => "keychronLink",
            Self::EndgameGear => "endgameGear",
            Self::Vaxee => "vaxee",
            Self::NordicDongle => "nordicDongle",
            Self::Pmo => "pmo",
            Self::StandardHid => "standardHID",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(vid: u16, pid: u16, page: u16, usage: u16) -> HIDDeviceInfo {
        HIDDeviceInfo {
            vendor_id: vid,
            product_id: pid,
            transport: "USB".to_string(),
            usage_page: page,
            usage,
            location_id: 1,
            ..Default::default()
        }
    }

    #[test]
    fn a_known_compx_receiver_is_recognised() {
        // Descriptor shape: report 0x08 input/output, 16-byte payloads.
        let mut device = usb(0x3554, 0xf508, 0xff02, 0x02);
        device.report_descriptor = vec![
            0x06, 0x02, 0xff, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x08, 0x75, 0x08, 0x95, 0x10, 0x81,
            0x02, 0x91, 0x02, 0xc0,
        ];
        assert_eq!(ReceiverTable::kind(&device), Protocol::Compx);
    }

    #[test]
    fn a_wired_mouse_does_not_match() {
        let device = usb(0x046d, 0xc077, 0x0001, 0x0002);
        assert_eq!(ReceiverTable::kind(&device), Protocol::None);
    }

    #[test]
    fn vendor_collection_is_found_by_byte_scan() {
        assert!(descriptor::has_vendor_collection(&[
            0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0xc0
        ]));
        assert!(!descriptor::has_vendor_collection(&[
            0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0xc0
        ]));
    }
}
