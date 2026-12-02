//! Parsing tests for `GetManagedObjects`. The bus is not touched: a fake object map exercises
//! exactly the rules that decide what a user sees.

use std::collections::BTreeMap;

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Str};

use crate::state::BluetoothScanState;
use crate::{ManagedObjects, Source, build_snapshot};

/// One device's interfaces, as `GetManagedObjects` reports them.
type Interfaces = BTreeMap<String, BTreeMap<String, OwnedValue>>;

fn string(text: &str) -> OwnedValue {
    OwnedValue::from(Str::from(text))
}

fn value<T>(value: T) -> OwnedValue
where
    zbus::zvariant::Value<'static>: From<T>,
{
    OwnedValue::try_from(zbus::zvariant::Value::from(value)).unwrap()
}

fn adapter(powered: bool) -> BTreeMap<String, OwnedValue> {
    let mut properties = BTreeMap::new();
    properties.insert("Powered".to_string(), value(powered));
    properties.insert("Alias".to_string(), string("cachyos"));
    properties
}

fn device(
    address: &str,
    name: Option<&str>,
    connected: bool,
    percentage: Option<u8>,
) -> Interfaces {
    let mut properties = BTreeMap::new();
    properties.insert("Address".to_string(), string(address));
    properties.insert("Connected".to_string(), value(connected));
    if let Some(name) = name {
        properties.insert("Alias".to_string(), string(name));
        properties.insert("Icon".to_string(), string("input-keyboard"));
    }
    let mut interfaces = BTreeMap::new();
    interfaces.insert("org.bluez.Device1".to_string(), properties);
    if let Some(percentage) = percentage {
        let mut battery = BTreeMap::new();
        battery.insert("Percentage".to_string(), value(percentage));
        interfaces.insert("org.bluez.Battery1".to_string(), battery);
    }
    interfaces
}

fn snapshot(objects: &[(&str, Interfaces)]) -> crate::Snapshot {
    let mut managed: ManagedObjects = std::collections::HashMap::new();
    for (path, interfaces) in objects {
        managed.insert(
            OwnedObjectPath::try_from(path.to_string()).unwrap(),
            interfaces.clone(),
        );
    }
    build_snapshot(&managed)
}

#[test]
fn a_powered_adapter_with_devices_is_ready() {
    let devices = [
        (
            "/org/bluez/hci0",
            BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(true))]),
        ),
        (
            "/org/bluez/hci0/dev_AA",
            device("AA:BB:CC:DD:EE:FF", Some("Keyboard"), true, Some(72)),
        ),
    ];
    let snapshot = snapshot(&devices);
    assert_eq!(snapshot.scan_state, BluetoothScanState::Ready);
    assert!(snapshot.status.is_empty());
    assert_eq!(snapshot.devices.len(), 1);
    let battery = &snapshot.devices[0];
    assert_eq!(battery.address, "AA:BB:CC:DD:EE:FF");
    assert_eq!(battery.id(), "bt:AA:BB:CC:DD:EE:FF");
    assert_eq!(battery.percentage, Some(72));
    assert_eq!(battery.source, Some(Source::Battery1));
    assert_eq!(battery.name.as_deref(), Some("Keyboard"));
    assert_eq!(battery.icon.as_deref(), Some("input-keyboard"));
}

#[test]
fn a_powered_off_adapter_is_reported_with_an_explanation() {
    let devices = [(
        "/org/bluez/hci0",
        BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(false))]),
    )];
    let snapshot = snapshot(&devices);
    assert_eq!(snapshot.scan_state, BluetoothScanState::PoweredOff);
    assert_eq!(snapshot.status, "蓝牙已关闭");
}

#[test]
fn no_adapter_at_all_is_unsupported() {
    let snapshot = snapshot(&[]);
    assert_eq!(snapshot.scan_state, BluetoothScanState::Unsupported);
    assert!(snapshot.status.contains("BlueZ"));
}

#[test]
fn a_device_without_battery1_has_no_percentage() {
    let devices = [
        (
            "/org/bluez/hci0",
            BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(true))]),
        ),
        (
            "/org/bluez/hci0/dev_BB",
            device("{{MAC_ejwwx6vi}}", None, false, None),
        ),
    ];
    let snapshot = snapshot(&devices);
    let battery = &snapshot.devices[0];
    assert_eq!(battery.percentage, None);
    assert_eq!(battery.source, None);
    assert_eq!(battery.name, None);
}

#[test]
fn an_impossible_percentage_is_dropped_rather_than_shown() {
    let devices = [
        (
            "/org/bluez/hci0",
            BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(true))]),
        ),
        (
            "/org/bluez/hci0/dev_CC",
            device("{{MAC_cgqnbnqb}}", Some("Odd"), true, Some(150)),
        ),
    ];
    let snapshot = snapshot(&devices);
    assert_eq!(snapshot.devices[0].percentage, None);
}

#[test]
fn devices_are_sorted_by_name() {
    let devices = [
        (
            "/org/bluez/hci0",
            BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(true))]),
        ),
        (
            "/org/bluez/hci0/dev_BB",
            device("{{MAC_ejwwx6vi}}", Some("Zebra"), true, None),
        ),
        (
            "/org/bluez/hci0/dev_AA",
            device("AA:BB:CC:DD:EE:FF", Some("Alpha"), true, None),
        ),
    ];
    let snapshot = snapshot(&devices);
    assert_eq!(snapshot.devices[0].name.as_deref(), Some("Alpha"));
    assert_eq!(snapshot.devices[1].name.as_deref(), Some("Zebra"));
}

/// BlueZ reports advertisement data as `a{qv}`. A missing key is the normal case for a bonded
/// device out of range, so absence must read as "no data", never as an error.
#[test]
fn manufacturer_data_is_read_when_bluez_has_it() {
    let mut interfaces = device("AA:BB:CC:DD:EE:FF", Some("Buds"), false, None);
    let mut properties = interfaces
        .get("org.bluez.Device1")
        .cloned()
        .unwrap_or_default();
    properties.insert(
        "ManufacturerData".to_string(),
        value(std::collections::HashMap::from([(
            76u16,
            vec![0x07u8, 0x19, 0x01],
        )])),
    );
    interfaces.insert("org.bluez.Device1".to_string(), properties);
    let devices = [
        (
            "/org/bluez/hci0",
            BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(true))]),
        ),
        ("/org/bluez/hci0/dev_AA", interfaces),
    ];
    let snapshot = snapshot(&devices);
    assert_eq!(
        snapshot.devices[0].manufacturer_data.get(&76),
        Some(&vec![0x07, 0x19, 0x01])
    );
}

#[test]
fn a_device_without_manufacturer_data_is_not_an_error() {
    let devices = [
        (
            "/org/bluez/hci0",
            BTreeMap::from([("org.bluez.Adapter1".to_string(), adapter(true))]),
        ),
        (
            "/org/bluez/hci0/dev_AA",
            device("AA:BB:CC:DD:EE:FF", Some("Keyboard"), true, Some(72)),
        ),
    ];
    let snapshot = snapshot(&devices);
    assert!(snapshot.devices[0].manufacturer_data.is_empty());
}
