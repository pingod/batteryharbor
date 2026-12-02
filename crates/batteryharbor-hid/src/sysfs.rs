//! Enumerates HID interfaces from sysfs.
//!
//! IOKit hands macOS a property dictionary per interface. Linux has no equivalent call, so
//! this module reconstructs the same [`HIDDeviceInfo`] from `/sys/class/hidraw`: the uevent
//! gives bus, vendor, product and name, the USB ancestors give the port path and interface
//! number, and the descriptor is read from sysfs (no permission needed) so the device table
//! can match on its shapes exactly as it did on macOS.

use std::fs;
use std::path::{Path, PathBuf};

use batteryharbor_core::hid::descriptor;
use batteryharbor_core::protocols::standard::StandardBattery;
use batteryharbor_core::receiver_table::HIDDeviceInfo;

use crate::hidraw;

/// Where sysfs and the device nodes live. Tests point this at a temporary tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysfsRoot {
    pub sys: PathBuf,
    pub dev: PathBuf,
}

impl SysfsRoot {
    pub fn system() -> Self {
        Self {
            sys: PathBuf::from("/sys"),
            dev: PathBuf::from("/dev"),
        }
    }

    pub fn new(sys: impl Into<PathBuf>, dev: impl Into<PathBuf>) -> Self {
        Self {
            sys: sys.into(),
            dev: dev.into(),
        }
    }

    pub fn node(&self, index: u32) -> PathBuf {
        self.dev.join(format!("hidraw{index}"))
    }

    fn class_dir(&self) -> PathBuf {
        self.sys.join("class/hidraw")
    }
}

/// One enumerated interface, with the identity and node path the engine needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidDevice {
    pub index: u32,
    pub node: PathBuf,
    pub info: HIDDeviceInfo,
    /// Changes when the interface is re-enumerated (unplug/replug, driver rebind). The macOS
    /// engine used the IORegistry entry ID for this; sysfs exposes a per-device instance
    /// suffix (`0003:3554:FA09.0004`), which is the same idea.
    pub generation: u32,
}

impl HidDevice {
    /// The descriptor declares numbered reports, so hidraw prefixes every transfer with the
    /// report ID. Without a descriptor the receivers this app talks to all number reports.
    pub fn numbered_reports(&self) -> bool {
        if self.info.report_descriptor.is_empty() {
            return true;
        }
        descriptor::numbered_reports(&self.info.report_descriptor)
    }

    pub fn open(&self) -> hidraw::HidrawChannel {
        hidraw::HidrawChannel::from_device(self)
    }
}

/// Every HID interface, ordered by hidraw index so output is stable between runs.
pub fn enumerate(root: &SysfsRoot) -> Vec<HidDevice> {
    let Ok(entries) = fs::read_dir(root.class_dir()) else {
        return Vec::new();
    };
    let mut indexed: Vec<(u32, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let index = name.strip_prefix("hidraw")?.parse().ok()?;
            Some((index, entry.path()))
        })
        .collect();
    indexed.sort_by_key(|(index, _)| *index);

    indexed
        .into_iter()
        .filter_map(|(index, class_entry)| describe(root, index, &class_entry))
        .collect()
}

fn describe(root: &SysfsRoot, index: u32, class_entry: &Path) -> Option<HidDevice> {
    let device_dir = fs::canonicalize(class_entry.join("device")).ok()?;
    let uevent = fs::read_to_string(device_dir.join("uevent")).ok()?;
    let (bus, mut vendor, mut product_id) = parse_hid_id(&uevent)?;

    let interface_dir = device_dir.parent()?;
    let usb_dir = usb_ancestor(&device_dir);
    if let Some(usb_dir) = &usb_dir {
        vendor = read_hex(usb_dir.join("idVendor")).unwrap_or(vendor);
        product_id = read_hex(usb_dir.join("idProduct")).unwrap_or(product_id);
    }

    let hid_name = uevent_value(&uevent, "HID_NAME").unwrap_or_default();
    let product = usb_dir
        .as_deref()
        .and_then(|dir| read_trim(dir.join("product")))
        .filter(|text| !text.is_empty())
        .or_else(|| (!hid_name.is_empty()).then_some(hid_name.clone()));

    let descriptor = read_descriptor(&device_dir)
        .or_else(|| hidraw::read_report_descriptor(&root.node(index)))
        .unwrap_or_default();
    let (usage_page, usage) = descriptor::primary_usage(&descriptor).unwrap_or((0, 0));

    let location_id = usb_dir.as_deref().and_then(location_id).unwrap_or(0);

    Some(HidDevice {
        index,
        node: root.node(index),
        info: HIDDeviceInfo {
            vendor_id: vendor,
            product_id,
            product,
            transport: transport_name(bus).to_string(),
            usage_page,
            usage,
            location_id,
            interface_number: read_hex(interface_dir.join("bInterfaceNumber"))
                .map(|value| value as i32),
            battery_elements: StandardBattery::elements(&descriptor),
            report_descriptor: descriptor,
        },
        generation: generation(&device_dir),
    })
}

/// `HID_ID=0003:00003554:0000FA09` → (bus, vendor, product).
fn parse_hid_id(uevent: &str) -> Option<(u16, u16, u16)> {
    let value = uevent_value(uevent, "HID_ID")?;
    let mut parts = value.split(':');
    let bus = u16::from_str_radix(parts.next()?, 16).ok()?;
    let vendor = u16::from_str_radix(parts.next()?, 16).ok()?;
    let product = u16::from_str_radix(parts.next()?, 16).ok()?;
    Some((bus, vendor, product))
}

fn uevent_value(uevent: &str, key: &str) -> Option<String> {
    uevent.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().to_string())
    })
}

fn transport_name(bus: u16) -> &'static str {
    // Values from `include/uapi/linux/input.h` (BUS_*).
    match bus {
        0x03 => "USB",
        0x05 => "Bluetooth",
        0x18 => "I2C",
        0x19 => "SPI",
        0x06 => "Virtual",
        _ => "Unknown",
    }
}

/// The USB device directory: the nearest ancestor that declares `idVendor`. Bluetooth HID
/// interfaces have none, which is why the caller treats it as optional.
fn usb_ancestor(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    for _ in 0..8 {
        let dir = current?;
        if dir.join("idVendor").is_file() {
            return Some(dir.to_path_buf());
        }
        current = dir.parent();
    }
    None
}

/// `1-2.1.3.1`, the port path macOS exposes as the IOKit location. Hashed so the persisted
/// identity stays a single 32-bit number, as it was on macOS.
fn location_id(usb_dir: &Path) -> Option<u32> {
    let bus = read_trim(usb_dir.join("busnum"))?;
    let port = read_trim(usb_dir.join("devpath"))?;
    if bus.is_empty() || port.is_empty() {
        return None;
    }
    let hash = fnv1a(format!("{bus}-{port}").as_bytes());
    Some(if hash == 0 { 1 } else { hash })
}

/// FNV-1a over the port path. Never zero, so `requires_location` rules keep working.
fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// The per-instance suffix of the HID device directory (`0003:3554:FA09.0004` → 4).
fn generation(device_dir: &Path) -> u32 {
    device_dir
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit('.').next())
        .and_then(|suffix| suffix.parse().ok())
        .unwrap_or(0)
}

fn read_descriptor(device_dir: &Path) -> Option<Vec<u8>> {
    let descriptor = fs::read(device_dir.join("report_descriptor")).ok()?;
    (!descriptor.is_empty()).then_some(descriptor)
}

fn read_trim(path: PathBuf) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_string())
}

/// USB sysfs attributes are hexadecimal without a prefix (`3554`).
fn read_hex(path: PathBuf) -> Option<u16> {
    u16::from_str_radix(read_trim(path)?.as_str(), 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// Builds a sysfs tree shaped like the one on a real machine.
    struct Tree {
        dir: tempfile::TempDir,
        root: SysfsRoot,
    }

    impl Tree {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = SysfsRoot::new(dir.path().join("sys"), dir.path().join("dev"));
            fs::create_dir_all(root.dev.clone()).unwrap();
            Self { dir, root }
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.dir.path().join(relative)
        }

        fn write(&self, relative: &str, contents: &str) {
            let path = self.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }

        fn write_bytes(&self, relative: &str, contents: &[u8]) {
            let path = self.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }

        /// Adds one USB interface and its hidraw class entry.
        fn usb(&self, index: u32, bus: u16, vendor: u16, product: u16, instance: u32) -> String {
            self.usb_with_product(
                index,
                bus,
                vendor,
                product,
                instance,
                "2.4G Wireless Receiver",
            )
        }

        fn usb_with_product(
            &self,
            index: u32,
            bus: u16,
            vendor: u16,
            product: u16,
            instance: u32,
            product_string: &str,
        ) -> String {
            let usb_dir = "sys/devices/usb1/1-2/1-2.1.3.1";
            self.write(&format!("{usb_dir}/idVendor"), &format!("{vendor:04x}"));
            self.write(&format!("{usb_dir}/idProduct"), &format!("{product:04x}"));
            self.write(&format!("{usb_dir}/product"), product_string);
            self.write(&format!("{usb_dir}/busnum"), &bus.to_string());
            self.write(&format!("{usb_dir}/devpath"), "2.1.3.1");

            let interface = format!("{usb_dir}/1-2.1.3.1:1.1");
            self.write(&format!("{interface}/bInterfaceNumber"), "01");

            let hid_dir = format!("{interface}/0003:{vendor:04X}:{product:04X}.{instance:04}");
            self.write(
                &format!("{hid_dir}/uevent"),
                &format!(
                    "HID_ID={bus:04x}:{vendor:08x}:{product:08x}\nHID_NAME=Compx 2.4G Wireless Receiver\nHID_PHYS=usb-0000:0d:00.3-2.1.3.1/input1\n"
                ),
            );
            let class_entry = format!("sys/class/hidraw/hidraw{index}");
            fs::create_dir_all(self.path(&class_entry)).unwrap();
            symlink(
                self.path(&hid_dir),
                self.path(&format!("{class_entry}/device")),
            )
            .unwrap();
            hid_dir
        }
    }

    #[test]
    fn a_usb_receiver_is_described_like_iokit_did() {
        let tree = Tree::new();
        let hid_dir = tree.usb(3, 0x0003, 0x3554, 0xfa09, 4);
        let descriptor = [
            0x06, 0x02, 0xff, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x13, 0x15, 0x00, 0x26, 0xff, 0x00,
            0x75, 0x08, 0x95, 0x13, 0x09, 0x02, 0x81, 0x00, 0xc0,
        ];
        tree.write_bytes(&format!("{hid_dir}/report_descriptor"), &descriptor);

        let devices = enumerate(&tree.root);
        assert_eq!(devices.len(), 1);
        let device = &devices[0];
        assert_eq!(device.index, 3);
        assert_eq!(device.node, tree.root.dev.join("hidraw3"));
        assert_eq!(device.generation, 4);
        assert_eq!(device.info.vendor_id, 0x3554);
        assert_eq!(device.info.product_id, 0xfa09);
        assert_eq!(
            device.info.product.as_deref(),
            Some("2.4G Wireless Receiver")
        );
        assert_eq!(device.info.transport, "USB");
        assert!(device.info.is_usb());
        assert_eq!((device.info.usage_page, device.info.usage), (0xff02, 0x02));
        assert_eq!(device.info.interface_number, Some(1));
        assert_ne!(device.info.location_id, 0);
        assert_eq!(device.info.report_descriptor, descriptor);
        assert!(device.numbered_reports());
        assert_eq!(
            device.info.physical_id(),
            format!("3554:fa09:{}", device.info.location_id)
        );
    }

    #[test]
    fn the_location_hash_is_stable_and_never_zero() {
        assert_eq!(fnv1a(b"1-2.1.3.1"), fnv1a(b"1-2.1.3.1"));
        assert_ne!(fnv1a(b"1-2.1.3.1"), fnv1a(b"1-2.1.3.2"));
        assert_ne!(fnv1a(b"0"), 0);
    }

    #[test]
    fn a_bluetooth_interface_has_no_location_and_is_not_usb() {
        let tree = Tree::new();
        let hid_dir = "sys/devices/virtual/misc/uhid/0005:0B05:1B4E.0001";
        tree.write(
            &format!("{hid_dir}/uevent"),
            "HID_ID=0005:00000B05:00001B4E\nHID_NAME=ASUS ROG Keyboard\n",
        );
        let class_entry = "sys/class/hidraw/hidraw7";
        fs::create_dir_all(tree.path(class_entry)).unwrap();
        symlink(
            tree.path(hid_dir),
            tree.path(&format!("{class_entry}/device")),
        )
        .unwrap();

        let devices = enumerate(&tree.root);
        assert_eq!(devices.len(), 1);
        let device = &devices[0];
        assert_eq!(device.info.transport, "Bluetooth");
        assert!(!device.info.is_usb());
        assert_eq!(device.info.location_id, 0);
        assert_eq!(device.info.interface_number, None);
        assert_eq!(device.info.product.as_deref(), Some("ASUS ROG Keyboard"));
    }

    #[test]
    fn the_hid_name_is_the_fallback_when_usb_has_no_product() {
        let tree = Tree::new();
        tree.usb_with_product(2, 0x0003, 0x046d, 0xc52b, 1, "");
        let devices = enumerate(&tree.root);
        assert_eq!(
            devices[0].info.product.as_deref(),
            Some("Compx 2.4G Wireless Receiver")
        );
    }

    #[test]
    fn a_missing_descriptor_still_yields_an_interface() {
        let tree = Tree::new();
        tree.usb(0, 0x0003, 0x1234, 0x5678, 0);
        let devices = enumerate(&tree.root);
        assert_eq!(devices.len(), 1);
        assert!(devices[0].info.report_descriptor.is_empty());
        assert_eq!(devices[0].info.usage_page, 0);
        assert!(devices[0].info.battery_elements.is_empty());
        assert!(
            devices[0].numbered_reports(),
            "no descriptor means assume numbered"
        );
    }

    #[test]
    fn interfaces_are_ordered_by_hidraw_index() {
        let tree = Tree::new();
        tree.usb(4, 0x0003, 0x0001, 0x0001, 1);
        tree.usb(1, 0x0003, 0x0002, 0x0002, 2);
        let devices = enumerate(&tree.root);
        assert_eq!(
            devices.iter().map(|d| d.index).collect::<Vec<_>>(),
            vec![1, 4]
        );
    }

    #[test]
    fn a_standard_battery_field_makes_the_fallback_available() {
        let tree = Tree::new();
        let hid_dir = tree.usb(0, 0x0003, 0x1234, 0x5678, 0);
        // Generic Device Controls / Battery Strength as the top-level collection, then one
        // 8-bit Feature field on report 5 with a 0..100 logical range.
        tree.write_bytes(
            &format!("{hid_dir}/report_descriptor"),
            &[
                0x06, 0x06, 0x00, 0x09, 0x20, 0xa1, 0x01, 0x85, 0x05, 0x15, 0x00, 0x25, 0x64, 0x75,
                0x08, 0x95, 0x01, 0x09, 0x20, 0xb1, 0x02, 0xc0,
            ],
        );
        let devices = enumerate(&tree.root);
        let elements = &devices[0].info.battery_elements;
        assert_eq!(elements.len(), 1);
        assert_eq!(elements[0].usage_page, 0x0006);
        assert_eq!(elements[0].usage, 0x0020);
        assert_eq!(elements[0].logical_maximum, 100);
        assert_eq!(
            batteryharbor_core::receiver_table::ReceiverTable::kind(&devices[0].info),
            batteryharbor_core::receiver_table::Protocol::StandardHid
        );
    }
}
