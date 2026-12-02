//! BlueZ D-Bus access for BLE peripherals.
//!
//! The macOS app used CoreBluetooth and read the standard Battery Service (0x180F / 0x2A19)
//! over GATT. BlueZ exposes two paths, and they are not equivalent:
//!
//! - `org.bluez.Battery1.Percentage` is BlueZ's own cache. It is free to read and often the
//!   only value available for a sleeping device, but it can be stale or absent.
//! - GATT characteristics are the source of truth. Reading them needs the device connected,
//!   and a keyboard that is asleep is allowed to fail — that is a normal state, not an error.
//!
//! This crate reports both and never merges them silently: [`Battery::source`] says where the
//! value came from, so the UI and a support report can be honest about it.

use std::collections::BTreeMap;

use batteryharbor_core::time_status::BatteryTimeStatus;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

pub mod cache;
pub mod gatt;
pub mod state;

pub use cache::{Cache, category_from_icon, record};
pub use gatt::{GattError, GattReading};
pub use state::{BluetoothRow, BluetoothScanState, CachedEntry, idle_rows, row_from, rows};

/// The BlueZ service and the object-manager interface.
const BLUEZ: &str = "org.bluez";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

/// Where a reported level came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `org.bluez.Battery1` — BlueZ's cache.
    Battery1,
    /// The GATT Battery Service, read over a live link.
    Gatt,
    /// The persisted cache from an earlier session.
    Cache,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Battery1 => "battery1",
            Self::Gatt => "gatt",
            Self::Cache => "cache",
        }
    }
}

/// One peripheral as the scan sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    /// The BlueZ object path, e.g. `/org/bluez/hci0/dev_04_C1_D8_FC_A8_78`.
    pub path: String,
    /// The 48-bit address, upper-case with colons.
    pub address: String,
    pub name: Option<String>,
    /// The BlueZ `Icon` hint (`input-keyboard`, `audio-card`, …), when present.
    pub icon: Option<String>,
    pub connected: bool,
    /// `Battery1.Percentage`, when BlueZ has one.
    pub percentage: Option<u8>,
    /// `Battery1` also exposes these on newer BlueZ; absent on older versions.
    pub source: Option<Source>,
    /// `ManufacturerData` as BlueZ has it: company id → bytes. Advertisement data is only
    /// populated while the device is in range, so this is empty for most bonded devices and
    /// must never be treated as an error.
    pub manufacturer_data: BTreeMap<u16, Vec<u8>>,
}

impl Battery {
    /// The identity persisted between runs: the address, not the object path, because the
    /// path carries the adapter (`hci0`) and an address survives moving to another adapter.
    pub fn id(&self) -> String {
        format!("bt:{}", self.address.to_ascii_uppercase())
    }
}

/// A snapshot of the adapter and every known device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub scan_state: BluetoothScanState,
    pub devices: Vec<Battery>,
    /// The reason the adapter is not usable, when it is not. Empty when ready.
    pub status: String,
}

/// Errors that mean "BlueZ is not answering", not "this device has no battery".
#[derive(Debug)]
pub enum BleError {
    /// No system bus, or BlueZ is not running.
    Bus(String),
    /// BlueZ answered but the objects could not be read.
    Dbus(String),
}

impl std::fmt::Display for BleError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bus(detail) => formatter.write_str(detail),
            Self::Dbus(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for BleError {}

/// Connects to the system bus and reads every object once. Blocking by design: the engine
/// is a synchronous state machine and there is no reason to drag a runtime in for one call.
pub fn snapshot() -> Result<Snapshot, BleError> {
    let connection = Connection::system().map_err(|error| BleError::Bus(error.to_string()))?;
    let objects = managed_objects(&connection)?;
    Ok(build_snapshot(&objects))
}

/// The raw `GetManagedObjects` reply, keyed by object path then interface.
pub type ManagedObjects =
    std::collections::HashMap<OwnedObjectPath, BTreeMap<String, BTreeMap<String, OwnedValue>>>;

pub fn managed_objects(connection: &Connection) -> Result<ManagedObjects, BleError> {
    let proxy = Proxy::new(connection, BLUEZ, "/", OBJECT_MANAGER)
        .map_err(|error| BleError::Bus(error.to_string()))?;
    proxy
        .call_method("GetManagedObjects", &())
        .map_err(|error| BleError::Dbus(error.to_string()))
        .and_then(|reply| {
            reply
                .body()
                .deserialize::<ManagedObjects>()
                .map_err(|error| BleError::Dbus(error.to_string()))
        })
}

/// Turns a `GetManagedObjects` reply into a snapshot. Pure, so the parsing rules are testable
/// without a bus.
pub fn build_snapshot(objects: &ManagedObjects) -> Snapshot {
    let mut adapter: Option<(bool, Option<String>)> = None;
    let mut devices = Vec::new();
    for (path, interfaces) in objects {
        if let Some(properties) = interfaces.get("org.bluez.Adapter1") {
            let powered = property_bool(properties, "Powered").unwrap_or(false);
            let alias = property_string(properties, "Alias")
                .or_else(|| property_string(properties, "Name"));
            adapter = Some((powered, alias));
        }
        let Some(properties) = interfaces.get("org.bluez.Device1") else {
            continue;
        };
        let Some(address) = property_string(properties, "Address") else {
            continue;
        };
        let battery = interfaces.get("org.bluez.Battery1");
        let percentage = battery
            .and_then(|properties| property_u8(properties, "Percentage"))
            .filter(|percent| *percent <= 100);
        devices.push(Battery {
            path: path.to_string(),
            address,
            name: property_string(properties, "Alias")
                .or_else(|| property_string(properties, "Name")),
            icon: property_string(properties, "Icon"),
            connected: property_bool(properties, "Connected").unwrap_or(false),
            percentage,
            source: percentage.map(|_| Source::Battery1),
            manufacturer_data: property_manufacturer_data(properties),
        });
    }
    devices.sort_by(|a, b| {
        a.name
            .as_deref()
            .unwrap_or(&a.address)
            .cmp(b.name.as_deref().unwrap_or(&b.address))
    });
    let scan_state = match &adapter {
        None => BluetoothScanState::Unsupported,
        Some((false, _)) => BluetoothScanState::PoweredOff,
        Some((true, _)) => BluetoothScanState::Ready,
    };
    let status = scan_state.explanation().unwrap_or_default().to_string();
    Snapshot {
        scan_state,
        devices,
        status,
    }
}

fn property_string(properties: &BTreeMap<String, OwnedValue>, key: &str) -> Option<String> {
    properties
        .get(key)?
        .downcast_ref::<&str>()
        .ok()
        .map(str::to_string)
}

fn property_bool(properties: &BTreeMap<String, OwnedValue>, key: &str) -> Option<bool> {
    properties.get(key)?.downcast_ref::<bool>().ok()
}

fn property_u8(properties: &BTreeMap<String, OwnedValue>, key: &str) -> Option<u8> {
    properties.get(key)?.downcast_ref::<u8>().ok()
}

/// `ManufacturerData` is `a{qv}`. Missing is the normal case: BlueZ keeps advertisement data
/// only while a device has been seen recently.
fn property_manufacturer_data(properties: &BTreeMap<String, OwnedValue>) -> BTreeMap<u16, Vec<u8>> {
    let Some(value) = properties.get("ManufacturerData") else {
        return BTreeMap::new();
    };
    let Ok(inner) = value.downcast_ref::<zbus::zvariant::Value<'_>>() else {
        return BTreeMap::new();
    };
    let Ok(dict) = inner.downcast_ref::<zbus::zvariant::Dict<'_, '_>>() else {
        return BTreeMap::new();
    };
    dict.iter()
        .filter_map(|(key, value)| {
            let company = key.downcast_ref::<u16>().ok()?;
            let array = value.downcast_ref::<zbus::zvariant::Array<'_>>().ok()?;
            let bytes = (0..array.len())
                .map_while(|index| array.get::<u8>(index).ok().flatten())
                .collect::<Vec<u8>>();
            Some((company, bytes))
        })
        .collect()
}

/// Reads the GATT Battery Service for one connected device. `Ok(None)` means the link is up
/// but the device exposes no battery characteristic; `Err` means the link could not be used,
/// which is normal for a sleeping peripheral and must not be shown as a device error.
pub fn read_gatt(
    connection: &Connection,
    battery: &Battery,
) -> Result<Option<GattReading>, GattError> {
    gatt::read_battery_service(connection, &battery.path)
}

/// The time-status characteristic (0x2BEE), when the device reports one.
pub fn read_time_status(
    connection: &Connection,
    battery: &Battery,
    now: f64,
) -> Result<Option<BatteryTimeStatus>, GattError> {
    gatt::read_time_status(connection, &battery.path, now)
}

/// Reads the GATT Battery Service for every connected device, recording what answered into
/// `cache`, and returns the identities that produced a fresh reading. A device that refuses
/// is skipped, not reported as broken: a sleeping peripheral is allowed to say nothing.
///
/// Only already-connected devices are tried. Forcing `Connect()` on everything would wake the
/// user's devices and make a diagnostic change their state, which this app does not do.
pub fn sample_connected(
    snapshot: &Snapshot,
    cache: &mut Cache,
    now: f64,
) -> std::collections::BTreeSet<String> {
    let mut sampled = std::collections::BTreeSet::new();
    let connected: Vec<&Battery> = snapshot
        .devices
        .iter()
        .filter(|device| device.connected)
        .collect();
    if connected.is_empty() {
        return sampled;
    }
    let Ok(connection) = Connection::system() else {
        return sampled;
    };
    for device in connected {
        let Ok(Some(reading)) = gatt::read_battery_service(&connection, &device.path) else {
            continue;
        };
        let name = device.name.as_deref().or(reading.model.as_deref());
        let category = cache::category_from_icon(device.icon.as_deref());
        cache::record(cache, &device.id(), name, category, &reading, now);
        sampled.insert(device.id());
    }
    sampled
}

#[cfg(test)]
mod tests;
