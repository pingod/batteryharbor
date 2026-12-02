//! The device table replaced a hand-written if chain. These tests pin the decisions it makes:
//! one row per device family, including the near misses that must *not* match. A regression in
//! matching, naming or report parameters shows up as a diff against the golden table.
//!
//! Ported from `macos/BatteryHarborTests/RegistryDecisionTests.swift`.

use batteryharbor_core::receiver_table::{HIDDeviceInfo, HIDElementInfo, ReceiverTable};

fn descriptor(shapes: &[(u8, u8, usize)]) -> Vec<u8> {
    // A real enough descriptor for the shape matcher: it sums `size * count` for the requested
    // main tag and report ID, so each shape needs its own Report ID, Report Size/Count pair
    // and Main item.
    let mut bytes: Vec<u8> = vec![0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01];
    for &(id, tag, length) in shapes {
        let main: u8 = (tag << 4) | 0x01; // Main item, one data byte (0x02 below)
        bytes.extend_from_slice(&[
            0x85,
            id,
            0x75,
            0x08, // Report Size (8 bits)
            0x95,
            length as u8, // Report Count
            main,
            0x02,
        ]);
    }
    bytes.push(0xc0);
    bytes
}

#[allow(clippy::too_many_arguments)]
fn device(
    vendor: u16,
    product: u16,
    name: Option<&str>,
    transport: &str,
    page: u16,
    usage: u16,
    location: u32,
    interface: Option<i32>,
    descriptor: Vec<u8>,
    elements: Vec<HIDElementInfo>,
) -> HIDDeviceInfo {
    HIDDeviceInfo {
        vendor_id: vendor,
        product_id: product,
        product: name.map(str::to_string),
        transport: transport.to_string(),
        usage_page: page,
        usage,
        location_id: location,
        interface_number: interface,
        report_descriptor: descriptor,
        battery_elements: elements,
    }
}

fn usb(vendor: u16, product: u16, name: Option<&str>, page: u16, usage: u16) -> HIDDeviceInfo {
    device(
        vendor,
        product,
        name,
        "USB",
        page,
        usage,
        0x0011_0000,
        Some(1),
        Vec::new(),
        Vec::new(),
    )
}

#[allow(clippy::vec_init_then_push)]
fn matrix() -> Vec<(&'static str, HIDDeviceInfo)> {
    let hidpp = descriptor(&[(0x10, 9, 6)]);
    let compx = descriptor(&[(8, 9, 16), (8, 8, 16)]);
    let mut cases: Vec<(&'static str, HIDDeviceInfo)> = Vec::new();

    // Logitech: named, known-ID and Superstrike branches.
    cases.push((
        "logitech named",
        device(
            0x046d,
            0xc547,
            Some("USB Receiver"),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            hidpp.clone(),
            vec![],
        ),
    ));
    cases.push((
        "logitech known id",
        device(
            0x046d,
            0xc548,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            hidpp.clone(),
            vec![],
        ),
    ));
    cases.push((
        "logitech superstrike",
        device(
            0x046d,
            0xc54d,
            Some("Lightspeed"),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            hidpp.clone(),
            vec![],
        ),
    ));
    cases.push((
        "wired logitech mouse",
        device(
            0x046d,
            0xc094,
            Some("PRO X Superlight"),
            "USB",
            1,
            2,
            0x0011_0000,
            Some(0),
            vec![],
            vec![],
        ),
    ));
    cases.push((
        "logitech over BLE",
        device(
            0x046d,
            0xc548,
            Some("USB Receiver"),
            "Bluetooth Low Energy",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            hidpp.clone(),
            vec![],
        ),
    ));

    // Keychron pair.
    cases.push(("keychron link", usb(0x3434, 0xd030, Some(""), 0xff60, 0x61)));
    cases.push((
        "keychron ultralink",
        device(
            0x3434,
            0xd028,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(4),
            descriptor(&[(0xb3, 9, 63), (0xb4, 8, 63)]),
            vec![],
        ),
    ));

    // MCHOSE: exact product string and both feature-report widths.
    cases.push((
        "mchose k87",
        usb(0x3837, 0x1015, Some("MCHOSE K87 V3 2.4G"), 0xff80, 1),
    ));
    cases.push((
        "mchose k87 wrong name",
        usb(0x3837, 0x1015, Some("MCHOSE K87 V3"), 0xff80, 1),
    ));
    cases.push((
        "mchose l7 r11",
        device(
            0x5253,
            0x1020,
            Some(""),
            "USB",
            0xff01,
            1,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x11, 11, 20)]),
            vec![],
        ),
    ));
    cases.push((
        "mchose l7 r12",
        device(
            0x5253,
            0x1020,
            Some(""),
            "USB",
            0xff01,
            1,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x12, 11, 64)]),
            vec![],
        ),
    ));
    cases.push((
        "mchose a7 r11",
        device(
            0x3837,
            0x100b,
            Some(""),
            "USB",
            0xff01,
            1,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x11, 11, 20)]),
            vec![],
        ),
    ));

    // Compx family, including the composite interface that reports 0xff05.
    cases.push((
        "compx pulsar",
        device(
            0x3554,
            0xf508,
            Some(""),
            "USB",
            0xff02,
            2,
            0x0011_0000,
            Some(1),
            compx.clone(),
            vec![],
        ),
    ));
    cases.push((
        "compx atk a9",
        device(
            0x373b,
            0x11d9,
            Some(""),
            "USB",
            0xff05,
            2,
            0x0011_0000,
            Some(1),
            compx.clone(),
            vec![],
        ),
    ));
    cases.push((
        "compx corsair",
        device(
            0x1b1c,
            0x2b2a,
            Some(""),
            "USB",
            0xff02,
            2,
            0x0011_0000,
            Some(1),
            compx.clone(),
            vec![],
        ),
    ));

    // Evision 31 vs 63 byte frames on the same ID.
    cases.push((
        "atk v75x",
        device(
            0x320f,
            0x5088,
            Some(""),
            "USB",
            0xff02,
            2,
            0x0011_0000,
            Some(1),
            descriptor(&[(4, 9, 31), (4, 8, 31)]),
            vec![],
        ),
    ));
    let evision63 = descriptor(&[(4, 9, 63), (4, 8, 63)]);
    cases.push((
        "vgn s99",
        device(
            0x320f,
            0x5088,
            Some("VGN S99 Keyboard"),
            "USB",
            1,
            6,
            0x0011_0000,
            Some(1),
            evision63.clone(),
            vec![],
        ),
    ));
    cases.push((
        "evision unnamed",
        device(
            0x320f,
            0x5088,
            Some(""),
            "USB",
            1,
            6,
            0x0011_0000,
            Some(1),
            evision63,
            vec![],
        ),
    ));

    // Glorious family incl. LAMZU / WLmouse / MCHOSE A5.
    cases.push((
        "glorious model o",
        device(
            0x258a,
            0x2022,
            Some(""),
            "USB",
            0xffa0,
            1,
            0x0011_0000,
            Some(1),
            descriptor(&[(0, 11, 64)]),
            vec![],
        ),
    ));
    cases.push((
        "lamzu maya x",
        device(
            0x373e,
            0x001e,
            Some(""),
            "USB",
            0xffff,
            0,
            0x0011_0000,
            Some(2),
            descriptor(&[(0, 11, 64)]),
            vec![],
        ),
    ));
    cases.push((
        "mchose a5",
        device(
            0x2023,
            0xf013,
            Some(""),
            "USB",
            0xffff,
            0,
            0x0011_0000,
            Some(1),
            descriptor(&[(0, 11, 64)]),
            vec![],
        ),
    ));

    // ASUS: mouse, OMNI receiver, and the OMNI peer interface.
    cases.push((
        "asus harpe",
        device(
            0x0b05,
            0x1ad0,
            Some(""),
            "USB",
            0xff01,
            3,
            0x0011_0000,
            Some(2),
            descriptor(&[(3, 9, 63), (3, 8, 63)]),
            vec![],
        ),
    ));
    cases.push((
        "asus omni",
        device(
            0x0b05,
            0x1ace,
            Some(""),
            "USB",
            0xff02,
            1,
            0x0011_0000,
            Some(2),
            descriptor(&[(1, 9, 63), (1, 8, 63)]),
            vec![],
        ),
    ));
    cases.push((
        "asus omni no location",
        device(
            0x0b05,
            0x1ace,
            Some(""),
            "USB",
            0xff02,
            1,
            0,
            Some(2),
            descriptor(&[(1, 9, 63), (1, 8, 63)]),
            vec![],
        ),
    ));
    cases.push((
        "asus omni peer",
        device(
            0x0b05,
            0x1ace,
            Some(""),
            "USB",
            0xff00,
            2,
            0x0011_0000,
            Some(2),
            descriptor(&[(2, 9, 63)]),
            vec![],
        ),
    ));

    // Remaining singles.
    cases.push((
        "aula f75",
        device(
            0x3554,
            0xfa09,
            Some(""),
            "USB",
            0xff02,
            0,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x13, 9, 19), (0x13, 8, 19)]),
            vec![],
        ),
    ));
    cases.push((
        "aula sc580",
        device(
            0x089d,
            0x062f,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x0f, 11, 32)]),
            vec![],
        ),
    ));
    cases.push((
        "yjx",
        device(
            0xa8a5,
            0x2255,
            None,
            "USB",
            1,
            2,
            0x0011_0000,
            Some(1),
            vec![
                0x06, 0xab, 0xff, 0x09, 0x00, 0xa1, 0x01, 0x85, 0xab, 0x06, 0x01, 0xff, 0x09, 0x10,
                0xa1, 0x01, 0x85, 0xf0,
            ],
            vec![],
        ),
    ));
    cases.push((
        "endgame",
        device(
            0x3367,
            0x1234,
            Some(""),
            "USB",
            0xff01,
            1,
            0x0011_0000,
            Some(1),
            descriptor(&[(0xa1, 11, 64)]),
            vec![],
        ),
    ));
    cases.push((
        "vaxee",
        device(
            0x3057,
            0x1234,
            Some(""),
            "USB",
            0xff05,
            0,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x0e, 11, 64)]),
            vec![],
        ),
    ));
    cases.push((
        "nordic",
        device(
            0x1915,
            0x1234,
            Some(""),
            "USB",
            0xffa0,
            0,
            0x0011_0000,
            Some(1),
            descriptor(&[(0x05, 11, 32)]),
            vec![],
        ),
    ));
    cases.push(("pmo", usb(0x36b0, 0x3002, Some(""), 0xff60, 0x61)));
    cases.push((
        "steelseries aerox 3",
        device(
            0x1038,
            0x1838,
            Some(""),
            "USB",
            0xffc0,
            0,
            0x0011_0000,
            Some(1),
            descriptor(&[(0, 9, 64)]),
            vec![],
        ),
    ));
    cases.push((
        "steelseries unknown pid",
        device(
            0x1038,
            0x9999,
            Some(""),
            "USB",
            0xffc0,
            0,
            0x0011_0000,
            Some(1),
            descriptor(&[(0, 9, 64)]),
            vec![],
        ),
    ));

    // Razer: keyboards on interface 2, mice on interface 0, and the wrong interface.
    cases.push((
        "razer blackwidow",
        device(
            0x1532,
            0x025c,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(2),
            vec![],
            vec![],
        ),
    ));
    cases.push((
        "razer viper v3 pro",
        device(
            0x1532,
            0x00c1,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(0),
            vec![],
            vec![],
        ),
    ));
    cases.push((
        "razer mini layout",
        device(
            0x1532,
            0x0271,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(3),
            vec![],
            vec![],
        ),
    ));
    cases.push((
        "razer wrong interface",
        device(
            0x1532,
            0x025c,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            vec![],
            vec![],
        ),
    ));
    cases.push((
        "razer unknown pid",
        device(
            0x1532,
            0x9999,
            Some(""),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(2),
            vec![],
            vec![],
        ),
    ));

    // Standard HID fallback: declared battery usage under a vendor page.
    let standard = vec![
        0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x06, 0x06, 0x00, 0x09, 0x20, 0x15, 0x00, 0x25,
        0x64, 0x75, 0x08, 0x95, 0x01, 0xb1, 0x02, 0xc0,
    ];
    cases.push((
        "standard hid",
        device(
            0x1234,
            0x5678,
            Some("Generic Receiver"),
            "USB",
            0xff00,
            1,
            0x0011_0000,
            Some(1),
            standard,
            vec![HIDElementInfo {
                usage_page: 0x0006,
                usage: 0x0020,
                report_id: 0,
                report_size: 8,
                report_count: 1,
                logical_minimum: 0,
                logical_maximum: 100,
                is_feature: true,
            }],
        ),
    ));
    cases.push((
        "unknown vendor",
        usb(0x9999, 0x0001, Some("Mystery"), 0xff00, 1),
    ));
    cases
}

/// (label, kind, name, category, transaction, report id, payload length). The registry used to
/// be a hand-written if chain; this table is the behaviour contract that replaced it.
#[allow(clippy::type_complexity)]
const GOLDEN: &[(
    &str,
    &str,
    Option<&str>,
    Option<&str>,
    Option<u8>,
    Option<u8>,
    Option<usize>,
)] = &[
    (
        "logitech named",
        "logitech",
        Some("USB Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "logitech known id",
        "logitech",
        Some("Logitech Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "logitech superstrike",
        "logitech",
        Some("Lightspeed"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    ("wired logitech mouse", "nil", None, None, None, None, None),
    ("logitech over BLE", "nil", None, None, None, None, None),
    (
        "keychron link",
        "keychronLink",
        Some("Keychron Link 键盘"),
        Some("Keyboard"),
        None,
        None,
        None,
    ),
    (
        "keychron ultralink",
        "keychron",
        Some("Keychron Ultra-Link 8K (M5 / M6 8K)"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "mchose k87",
        "qhw",
        Some("MCHOSE K87 V3"),
        Some("Keyboard"),
        None,
        None,
        None,
    ),
    ("mchose k87 wrong name", "nil", None, None, None, None, None),
    (
        "mchose l7 r11",
        "mchose",
        Some("MCHOSE L7 / M7 Receiver"),
        Some("Mouse"),
        None,
        Some(17),
        None,
    ),
    (
        "mchose l7 r12",
        "mchose",
        Some("MCHOSE L7 / M7 Receiver"),
        Some("Mouse"),
        None,
        Some(18),
        None,
    ),
    (
        "mchose a7 r11",
        "mchose",
        Some("MCHOSE A7 V2 Ultra Receiver"),
        Some("Mouse"),
        None,
        Some(17),
        None,
    ),
    (
        "compx pulsar",
        "compx",
        Some("Pulsar X2 V2 / X2H / X2A / Xlite V3 Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "compx atk a9",
        "compx",
        Some("ATK A9 Pro / 8K dongle"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "compx corsair",
        "compx",
        Some("Corsair SABRE v2 PRO ULTRALIGHT"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "atk v75x",
        "atkKeyboard",
        Some("ATK V75X"),
        Some("Keyboard"),
        None,
        Some(4),
        Some(31),
    ),
    (
        "vgn s99",
        "atkKeyboard",
        Some("VGN S99"),
        Some("Keyboard"),
        None,
        Some(4),
        Some(63),
    ),
    (
        "evision unnamed",
        "atkKeyboard",
        Some("VGN / ATK 2.4G Keyboard"),
        Some("Keyboard"),
        None,
        Some(4),
        Some(63),
    ),
    (
        "glorious model o",
        "glorious",
        Some("Glorious Model O Wireless"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "lamzu maya x",
        "glorious",
        Some("LAMZU Maya X 8K"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "mchose a5",
        "glorious",
        Some("MCHOSE A5 Pro Max"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "asus harpe",
        "asusMouse",
        Some("ASUS ROG Harpe II Ace / Extreme Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "asus omni",
        "asusOmni",
        Some("ASUS ROG OMNI Keyboard"),
        Some("Keyboard"),
        None,
        None,
        None,
    ),
    ("asus omni no location", "nil", None, None, None, None, None),
    ("asus omni peer", "nil", None, None, None, None, None),
    (
        "aula f75",
        "aulaF75",
        Some("AULA F75"),
        Some("Keyboard"),
        None,
        None,
        None,
    ),
    (
        "aula sc580",
        "aulaSC580",
        Some("AULA SC580"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "yjx",
        "yjx",
        Some("USB Receiver (YJX)"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "endgame",
        "endgameGear",
        Some("Endgame Gear XM2w / OP1W Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "vaxee",
        "vaxee",
        Some("VAXEE / ZYGEN Wireless Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "nordic",
        "nordicDongle",
        Some("Nordic 2.4G Receiver"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "pmo",
        "pmo",
        Some("PMO80 键盘"),
        Some("Keyboard"),
        None,
        None,
        None,
    ),
    (
        "steelseries aerox 3",
        "steelSeries",
        Some("SteelSeries Aerox 3 Wireless"),
        Some("Mouse"),
        None,
        None,
        None,
    ),
    (
        "steelseries unknown pid",
        "nil",
        None,
        None,
        None,
        None,
        None,
    ),
    (
        "razer blackwidow",
        "razer",
        Some("Razer BlackWidow V3 Pro"),
        Some("Keyboard"),
        Some(159),
        None,
        None,
    ),
    (
        "razer viper v3 pro",
        "razer",
        Some("Razer Viper V3 Pro"),
        Some("Mouse"),
        Some(31),
        None,
        None,
    ),
    (
        "razer mini layout",
        "razer",
        Some("Razer BlackWidow V3 Mini HyperSpeed"),
        Some("Keyboard"),
        Some(159),
        None,
        None,
    ),
    ("razer wrong interface", "nil", None, None, None, None, None),
    ("razer unknown pid", "nil", None, None, None, None, None),
    (
        "standard hid",
        "standardHID",
        Some("Generic Receiver"),
        Some("Accessory"),
        None,
        None,
        None,
    ),
    ("unknown vendor", "nil", None, None, None, None, None),
];

#[test]
fn every_device_decides_to_its_recorded_profile() {
    for (label, device) in matrix() {
        let entry = GOLDEN
            .iter()
            .find(|entry| entry.0 == label)
            .unwrap_or_else(|| panic!("no golden expectation for {label}"));
        let profile = ReceiverTable::profile(&device);
        let kind = profile
            .as_ref()
            .map(|profile| profile.kind.raw_value())
            .unwrap_or("nil");
        assert_eq!(kind, entry.1, "{label}: kind");
        assert_eq!(
            profile.as_ref().map(|p| p.name.as_str()),
            entry.2,
            "{label}: name"
        );
        assert_eq!(
            profile.as_ref().map(|p| p.category.as_str()),
            entry.3,
            "{label}: category"
        );
        assert_eq!(
            profile.as_ref().and_then(|p| p.transaction),
            entry.4,
            "{label}: transaction"
        );
        assert_eq!(
            profile.as_ref().and_then(|p| p.report_id),
            entry.5,
            "{label}: report id"
        );
        assert_eq!(
            profile.as_ref().and_then(|p| p.payload_length),
            entry.6,
            "{label}: payload length"
        );
    }
}
