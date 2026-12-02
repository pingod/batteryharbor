//! Experimental: what BlueZ can see of Apple's BLE battery advertisements.
//!
//! macOS read AirPods and Beats levels through `system_profiler`, which parses Apple's
//! Continuity advertisements. Linux has no such helper, and the private service layout is
//! not published, so this crate deliberately does **not** decode a battery level. What it
//! does is show the raw advertisement bytes BlueZ already holds, so a real fixture can be
//! captured from hardware and a decoder can be written against evidence rather than guesswork.
//!
//! Until such a fixture exists, `batteryharbor` must keep reporting these devices as unknown.
//! The module is off the normal read path: nothing calls it unless the user asks.

use batteryharbor_ble::{Battery, Snapshot};

/// Apple's Bluetooth company identifier.
pub const APPLE_COMPANY_ID: u16 = 0x004c;

/// One advertisement from an Apple device, exactly as BlueZ reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleAdvertisement {
    /// The same identity the Bluetooth rows use (`bt:AA:BB:…`), so a fixture can be tied to
    /// a device the user actually owns.
    pub id: String,
    pub name: Option<String>,
    pub connected: bool,
    /// The Continuity message type: the high nibble of the first advertisement byte. `None`
    /// when the data is too short to have one.
    pub message_type: Option<u8>,
    /// The manufacturer payload, hex, unchanged.
    pub hex: String,
}

impl AppleAdvertisement {
    fn from_battery(battery: &Battery) -> Option<Self> {
        let payload = battery.manufacturer_data.get(&APPLE_COMPANY_ID)?;
        Some(Self {
            id: battery.id(),
            name: battery.name.clone(),
            connected: battery.connected,
            message_type: payload.first().map(|byte| byte >> 4),
            hex: hex(payload),
        })
    }
}

/// Every Apple advertisement in a snapshot. Most bonded devices have none: BlueZ keeps
/// advertisement data only while a device has been seen advertising recently.
pub fn advertisements(snapshot: &Snapshot) -> Vec<AppleAdvertisement> {
    let mut found: Vec<AppleAdvertisement> = snapshot
        .devices
        .iter()
        .filter_map(AppleAdvertisement::from_battery)
        .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// The fixture shape: a JSON array a decoder test can be written against. It carries the raw
/// bytes and nothing interpreted, because an interpretation with no evidence behind it is
/// exactly what the honesty rule forbids.
pub fn fixture(snapshot: &Snapshot) -> serde_json::Value {
    serde_json::Value::Array(
        advertisements(snapshot)
            .into_iter()
            .map(|advertisement| {
                serde_json::json!({
                    "id": advertisement.id,
                    "name": advertisement.name,
                    "connected": advertisement.connected,
                    "messageType": advertisement.message_type,
                    "hex": advertisement.hex,
                })
            })
            .collect(),
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn battery(company: u16, payload: Vec<u8>) -> Battery {
        Battery {
            path: "/org/bluez/hci0/dev_AA".into(),
            address: "AA:BB:CC:DD:EE:FF".into(),
            name: Some("AirPods".into()),
            icon: Some("audio-headset".into()),
            connected: false,
            percentage: None,
            source: None,
            manufacturer_data: BTreeMap::from([(company, payload)]),
        }
    }

    fn snapshot(devices: Vec<Battery>) -> Snapshot {
        Snapshot {
            devices,
            ..Snapshot::default()
        }
    }

    #[test]
    fn an_apple_advertisement_is_reported_raw() {
        let found = advertisements(&snapshot(vec![battery(
            APPLE_COMPANY_ID,
            vec![0x07, 0x19, 0x01],
        )]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "bt:AA:BB:CC:DD:EE:FF");
        assert_eq!(found[0].message_type, Some(0));
        assert_eq!(found[0].hex, "071901");
    }

    #[test]
    fn the_message_type_is_the_high_nibble() {
        let found = advertisements(&snapshot(vec![battery(APPLE_COMPANY_ID, vec![0x75, 0x00])]));
        assert_eq!(found[0].message_type, Some(7));
    }

    #[test]
    fn another_vendor_is_not_an_apple_advertisement() {
        let found = advertisements(&snapshot(vec![battery(0x0006, vec![0x01])]));
        assert!(found.is_empty());
    }

    #[test]
    fn a_device_without_advertisement_data_is_silent() {
        let mut quiet = battery(APPLE_COMPANY_ID, Vec::new());
        quiet.manufacturer_data.clear();
        assert!(advertisements(&snapshot(vec![quiet])).is_empty());
    }

    #[test]
    fn the_fixture_carries_bytes_and_no_interpretation() {
        let value = fixture(&snapshot(vec![battery(APPLE_COMPANY_ID, vec![0x07, 0x19])]));
        let entry = &value.as_array().unwrap()[0];
        assert_eq!(entry["hex"], "0719");
        assert!(entry.get("percent").is_none());
        assert!(entry.get("battery").is_none());
    }
}
