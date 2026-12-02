//! The GATT Battery Service (0x180F) over BlueZ.
//!
//! BlueZ exposes a connected device's GATT tree as D-Bus objects under the device path
//! (`/org/bluez/hci0/dev_XX/.../service0011/char0012`). Discovery is free to ask for, but a
//! device that is asleep refuses `Connect()` — so every failure here is reported as "the link
//! could not be used right now", which the row model renders as "connected, no new reading",
//! never as a broken device.
//!
//! Reads only. The macOS app also subscribed to notifications; Linux reads on a poll cadence
//! instead, which is simpler and behaves identically for a value that changes slowly.

use batteryharbor_core::time_status::BatteryTimeStatus;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const BATTERY_SERVICE: &str = "0000180f-0000-1000-8000-00805f9b34fb";
const BATTERY_LEVEL: &str = "00002a19-0000-1000-8000-00805f9b34fb";
const TIME_STATUS: &str = "00002bee-0000-1000-8000-00805f9b34fb";
const MODEL: &str = "00002a24-0000-1000-8000-00805f9b34fb";

#[derive(Debug)]
pub enum GattError {
    /// The device could not be connected or the bus refused the call. Normal while asleep.
    Unavailable(String),
    /// The device answered but the value was malformed. Also not fatal; the next poll retries.
    Dbus(String),
}

impl std::fmt::Display for GattError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(detail) | Self::Dbus(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for GattError {}

/// One level read over GATT, with what else the device said.
#[derive(Debug, Clone, PartialEq)]
pub struct GattReading {
    pub percent: u8,
    /// 0x2BEE, when the device exposes it and sent a usable value.
    pub time_status: Option<BatteryTimeStatus>,
    /// 0x2A24, when the device exposes it.
    pub model: Option<String>,
}

/// Connects (if needed) and reads the Battery Service. `Ok(None)` when the device is reachable
/// but has no 0x180F service at all; `Err` when the link could not be used.
pub fn read_battery_service(
    connection: &Connection,
    device_path: &str,
) -> Result<Option<GattReading>, GattError> {
    let path = OwnedObjectPath::try_from(device_path.to_string())
        .map_err(|error| GattError::Dbus(error.to_string()))?;
    let device = Proxy::new(connection, "org.bluez", path.as_str(), "org.bluez.Device1")
        .map_err(|error| GattError::Unavailable(error.to_string()))?;

    let connected = device.get_property::<bool>("Connected").unwrap_or(false);
    if !connected {
        device
            .call_method("Connect", &())
            .map_err(|error| GattError::Unavailable(error.to_string()))?;
    }

    let objects = device_objects(connection, path.as_str())?;
    let Some((service_path, level_path)) = find_battery(&objects) else {
        return Ok(None);
    };
    let level = read_u8(
        connection,
        &level_path,
        "org.bluez.GattCharacteristic1",
        "Value",
    )?;
    if level > 100 {
        return Err(GattError::Dbus(format!(
            "{service_path} reported an impossible level {level}"
        )));
    }
    let now = now_seconds();
    let time_status = find_characteristic(&objects, TIME_STATUS)
        .and_then(|path| {
            read_bytes(connection, &path, "org.bluez.GattCharacteristic1", "Value").ok()
        })
        .and_then(|bytes| BatteryTimeStatus::decode(&bytes, now));
    let model = find_characteristic(&objects, MODEL)
        .and_then(|path| {
            read_bytes(connection, &path, "org.bluez.GattCharacteristic1", "Value").ok()
        })
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|text| !text.trim().is_empty());
    Ok(Some(GattReading {
        percent: level,
        time_status,
        model,
    }))
}

/// Reads only the 0x2BEE value, for callers that already have the level.
pub fn read_time_status(
    connection: &Connection,
    device_path: &str,
    now: f64,
) -> Result<Option<BatteryTimeStatus>, GattError> {
    let path = OwnedObjectPath::try_from(device_path.to_string())
        .map_err(|error| GattError::Dbus(error.to_string()))?;
    let objects = device_objects(connection, path.as_str())?;
    Ok(find_characteristic(&objects, TIME_STATUS)
        .and_then(|path| {
            read_bytes(connection, &path, "org.bluez.GattCharacteristic1", "Value").ok()
        })
        .and_then(|bytes| BatteryTimeStatus::decode(&bytes, now)))
}

type Objects = std::collections::HashMap<
    OwnedObjectPath,
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, OwnedValue>>,
>;

/// Every object below the device: services and characteristics.
fn device_objects(connection: &Connection, device_path: &str) -> Result<Objects, GattError> {
    let proxy = Proxy::new(
        connection,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .map_err(|error| GattError::Unavailable(error.to_string()))?;
    let objects: Objects = proxy
        .call_method("GetManagedObjects", &())
        .map_err(|error| GattError::Unavailable(error.to_string()))?
        .body()
        .deserialize()
        .map_err(|error| GattError::Dbus(error.to_string()))?;
    Ok(objects
        .into_iter()
        .filter(|(path, _)| path.as_str().starts_with(device_path))
        .collect())
}

/// The Battery Service's 0x2A19 characteristic, found by walking the device's objects. A
/// device may expose several services with the same UUID; only the 0x180F parent counts.
fn find_battery(objects: &Objects) -> Option<(String, String)> {
    for (path, interfaces) in objects {
        let Some(properties) = interfaces.get("org.bluez.GattService1") else {
            continue;
        };
        if property_string(properties, "UUID").as_deref() != Some(BATTERY_SERVICE) {
            continue;
        }
        let service = path.as_str();
        for (candidate, interfaces) in objects {
            let Some(properties) = interfaces.get("org.bluez.GattCharacteristic1") else {
                continue;
            };
            if property_string(properties, "UUID").as_deref() != Some(BATTERY_LEVEL) {
                continue;
            }
            if property_string(properties, "Service").as_deref() != Some(service) {
                continue;
            }
            return Some((service.to_string(), candidate.as_str().to_string()));
        }
    }
    None
}

fn find_characteristic(objects: &Objects, uuid: &str) -> Option<String> {
    objects.iter().find_map(|(path, interfaces)| {
        let properties = interfaces.get("org.bluez.GattCharacteristic1")?;
        (property_string(properties, "UUID").as_deref() == Some(uuid))
            .then(|| path.as_str().to_string())
    })
}

fn read_u8(
    connection: &Connection,
    path: &str,
    interface: &str,
    property: &str,
) -> Result<u8, GattError> {
    let bytes = read_bytes(connection, path, interface, property)?;
    bytes
        .first()
        .copied()
        .ok_or_else(|| GattError::Dbus(format!("{path} returned an empty value")))
}

/// BlueZ exposes a characteristic's value through a method, not a property: `Value` is
/// `ReadValue(a{sv} options) -> ay`.
fn read_bytes(
    connection: &Connection,
    path: &str,
    interface: &str,
    _property: &str,
) -> Result<Vec<u8>, GattError> {
    let proxy = Proxy::new(connection, "org.bluez", path, interface)
        .map_err(|error| GattError::Unavailable(error.to_string()))?;
    let options: std::collections::HashMap<&str, OwnedValue> = Default::default();
    proxy
        .call_method("ReadValue", &(options,))
        .map_err(|error| GattError::Unavailable(error.to_string()))?
        .body()
        .deserialize::<Vec<u8>>()
        .map_err(|error| GattError::Dbus(error.to_string()))
}

fn property_string(
    properties: &std::collections::BTreeMap<String, OwnedValue>,
    key: &str,
) -> Option<String> {
    properties
        .get(key)?
        .downcast_ref::<&str>()
        .ok()
        .map(str::to_string)
}

fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn objects(entries: &[(&str, &str, &str)]) -> Objects {
        // (path, interface, uuid-or-service)
        let mut objects = Objects::new();
        for (path, interface, uuid) in entries {
            let mut properties = std::collections::BTreeMap::new();
            properties.insert(
                "UUID".to_string(),
                OwnedValue::from(zbus::zvariant::Str::from(*uuid)),
            );
            // A characteristic's parent service is its path minus the last component, which is
            // how BlueZ lays the tree out.
            if *interface == "org.bluez.GattCharacteristic1"
                && let Some((service, _)) = path.rsplit_once('/')
            {
                properties.insert(
                    "Service".to_string(),
                    OwnedValue::from(zbus::zvariant::Str::from(service)),
                );
            }
            let mut interfaces = std::collections::BTreeMap::new();
            interfaces.insert(interface.to_string(), properties);
            objects.insert(
                OwnedObjectPath::try_from(path.to_string()).unwrap(),
                interfaces,
            );
        }
        objects
    }

    #[test]
    fn the_battery_characteristic_is_found_under_its_service() {
        let objects = objects(&[
            ("/d/service0010", "org.bluez.GattService1", BATTERY_SERVICE),
            (
                "/d/service0010/char0011",
                "org.bluez.GattCharacteristic1",
                BATTERY_LEVEL,
            ),
            (
                "/d/service0010/char0012",
                "org.bluez.GattCharacteristic1",
                TIME_STATUS,
            ),
        ]);
        let (service, level) = find_battery(&objects).unwrap();
        assert_eq!(service, "/d/service0010");
        assert_eq!(level, "/d/service0010/char0011");
        assert_eq!(
            find_characteristic(&objects, TIME_STATUS).as_deref(),
            Some("/d/service0010/char0012")
        );
    }

    #[test]
    fn a_device_without_the_battery_service_is_not_an_error() {
        let objects = objects(&[(
            "/d/service0020",
            "org.bluez.GattService1",
            "0000180a-0000-1000-8000-00805f9b34fb",
        )]);
        assert!(find_battery(&objects).is_none());
    }

    #[test]
    fn a_characteristic_under_another_service_is_not_mistaken_for_the_battery() {
        let mut objects = objects(&[
            ("/d/service0010", "org.bluez.GattService1", BATTERY_SERVICE),
            (
                "/d/service0010/char0011",
                "org.bluez.GattCharacteristic1",
                BATTERY_LEVEL,
            ),
        ]);
        // Rewrite the characteristic's parent so it no longer matches.
        let char_path = OwnedObjectPath::try_from("/d/service0010/char0011".to_string()).unwrap();
        let mut properties = std::collections::BTreeMap::new();
        properties.insert(
            "UUID".to_string(),
            OwnedValue::from(zbus::zvariant::Str::from(BATTERY_LEVEL)),
        );
        properties.insert(
            "Service".to_string(),
            OwnedValue::from(zbus::zvariant::Str::from("/d/service0099")),
        );
        objects
            .get_mut(&char_path)
            .unwrap()
            .insert("org.bluez.GattCharacteristic1".to_string(), properties);
        assert!(find_battery(&objects).is_none());
    }
}
