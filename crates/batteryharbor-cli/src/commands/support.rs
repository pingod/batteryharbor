//! `batteryharbor support`: a shareable, bounded report for one USB receiver.
//!
//! A port of the macOS `ReceiverSupport` / `--receiver-support`. The report never contains
//! raw frames, full descriptors, serial numbers, custom names or timestamps: only typed
//! metadata, the interface layout summary, and one slot's reading.
//!
//! Schema version 1. The macOS report called the OS field `macOS` and the permission field
//! `inputMonitoring`; Linux has no TCC gate, so this one says `platform: "linux"`, an `os`
//! string, and an `access` value derived from whether the hidraw nodes can actually be opened.

use batteryharbor_core::protocols::standard::StandardField;
use batteryharbor_core::receiver_table::{Protocol, ReceiverProfile, ReceiverTable};
use batteryharbor_core::support::{Direction, SupportReportShape, summarize};
use batteryharbor_engine::BatteryEngine;
use batteryharbor_hid::SysfsRoot;
use batteryharbor_hid::sysfs::{HidDevice, enumerate};
use serde_json::{Map, Value, json};

use crate::error::{CliError, CliResult};
use crate::live;
use crate::output::{VERSION, os_description};

const MAX_INTERFACES: usize = 32;

pub struct Candidate {
    pub model: String,
    pub count: usize,
}

/// Models that have at least one interface the table recognises or that looks like a dongle.
pub fn candidates() -> Vec<Candidate> {
    let devices = enumerate(&SysfsRoot::system());
    let mut by_model: std::collections::BTreeMap<String, Vec<&HidDevice>> =
        std::collections::BTreeMap::new();
    for device in devices.iter().filter(|device| device.info.is_usb()) {
        by_model
            .entry(model_of(&device.info))
            .or_default()
            .push(device);
    }
    by_model
        .into_iter()
        .filter_map(|(model, devices)| {
            let interesting = devices.iter().any(|device| {
                ReceiverTable::profile(&device.info).is_some()
                    || ReceiverTable::looks_like_receiver(&device.info)
            });
            interesting.then(|| {
                let locations: std::collections::BTreeSet<u32> = devices
                    .iter()
                    .map(|device| device.info.location_id)
                    .collect();
                Candidate {
                    model,
                    count: locations.len(),
                }
            })
        })
        .collect()
}

/// The interfaces one VID:PID exposes, plus the table's verdict for each. Building this is
/// read-only; nothing is opened until [`capture`] is called.
pub struct Selection {
    pub model: String,
    pub endpoints: Vec<HidDevice>,
    profiles: Vec<Option<ReceiverProfile>>,
    layouts: Vec<Option<Vec<SupportReportShape>>>,
    primary: Option<usize>,
    kind: Option<Protocol>,
}

pub fn selection(model: &str) -> CliResult<Selection> {
    let model = parse_model(model)?;
    let endpoints: Vec<HidDevice> = enumerate(&SysfsRoot::system())
        .into_iter()
        .filter(|device| device.info.is_usb() && model_of(&device.info) == model)
        .collect();
    if endpoints.is_empty() {
        return Err(CliError::not_found(format!(
            "没有找到 {model} 的 USB 接收器。运行 `batteryharbor support list` 查看可用型号。"
        )));
    }
    let locations: std::collections::BTreeSet<u32> = endpoints
        .iter()
        .map(|device| device.info.location_id)
        .collect();
    if locations.contains(&0) {
        return Err(CliError::failure(
            "无法区分该接收器的 USB 位置，不能安全地生成单设备报告。",
        ));
    }
    if locations.len() != 1 {
        return Err(CliError::failure(
            "检测到多个同型号 USB 设备。请只留下要报告的那个，再重试。",
        ));
    }
    if endpoints.len() > MAX_INTERFACES {
        return Err(CliError::failure(format!(
            "这个接收器有 {} 个接口，超过 {MAX_INTERFACES} 的上限，无法生成有界的诊断报告。",
            endpoints.len()
        )));
    }

    let profiles: Vec<Option<ReceiverProfile>> = endpoints
        .iter()
        .map(|device| ReceiverTable::profile(&device.info))
        .collect();
    let layouts: Vec<Option<Vec<SupportReportShape>>> = endpoints
        .iter()
        .map(|device| summarize(&device.info.report_descriptor))
        .collect();
    let matches: Vec<usize> = profiles
        .iter()
        .enumerate()
        .filter_map(|(index, profile)| profile.as_ref().map(|_| index))
        .collect();
    let vendor: Vec<usize> = matches
        .iter()
        .copied()
        .filter(|index| {
            profiles[*index]
                .as_ref()
                .is_some_and(|profile| profile.kind != Protocol::StandardHid)
        })
        .collect();
    let preferred = if vendor.is_empty() { matches } else { vendor };
    let primary = (preferred.len() == 1).then(|| preferred[0]);
    let kind = primary.and_then(|index| profiles[index].as_ref().map(|profile| profile.kind));

    Ok(Selection {
        model,
        endpoints,
        profiles,
        layouts,
        primary,
        kind,
    })
}

/// The endpoints a reading may be taken through. Logitech needs a genuine HID++ short output
/// plus a short or long input; ASUS OMNI reads through one secondary interface. Anything else
/// uses the single matched interface.
fn verified_endpoints(selection: &Selection) -> CliResult<Vec<HidDevice>> {
    let Some(primary) = selection.primary else {
        return Ok(Vec::new());
    };
    let Some(Some(reports)) = selection.layouts.get(primary) else {
        return Ok(Vec::new());
    };
    if reports.is_empty() {
        return Ok(Vec::new());
    }
    match selection.kind {
        Some(Protocol::Logitech) => {
            let short_output = SupportReportShape {
                direction: Direction::Output,
                report_id: 0x10,
                payload_bits: 6 * 8,
            };
            let short_input = SupportReportShape {
                direction: Direction::Input,
                report_id: 0x10,
                payload_bits: 6 * 8,
            };
            let long_input = SupportReportShape {
                direction: Direction::Input,
                report_id: 0x11,
                payload_bits: 19 * 8,
            };
            if !reports.contains(&short_output)
                || !(reports.contains(&short_input) || reports.contains(&long_input))
            {
                return Ok(Vec::new());
            }
            Ok(vec![selection.endpoints[primary].clone()])
        }
        Some(Protocol::AsusOmni) => {
            let secondary: Vec<usize> = selection
                .endpoints
                .iter()
                .enumerate()
                .filter(|(_, device)| ReceiverTable::is_asus_omni_battery_interface(&device.info))
                .map(|(index, _)| index)
                .collect();
            if secondary.len() > 1 {
                return Err(CliError::failure(
                    "多个接口符合电量协议。请省略槽号，仅导出接口元数据。",
                ));
            }
            let Some(index) = secondary.first().copied() else {
                return Ok(Vec::new());
            };
            if selection.layouts[index].as_ref().is_none_or(Vec::is_empty) {
                return Ok(Vec::new());
            }
            Ok(vec![
                selection.endpoints[primary].clone(),
                selection.endpoints[index].clone(),
            ])
        }
        _ => Ok(vec![selection.endpoints[primary].clone()]),
    }
}

fn validate_slot(kind: Option<Protocol>, slot: u8) -> CliResult<()> {
    let valid = if kind == Some(Protocol::Logitech) {
        (1..=6).contains(&slot)
    } else {
        slot == 0
    };
    if valid {
        Ok(())
    } else {
        Err(CliError::usage(
            "Logitech 接收器请指定 1–6 号槽；其他接收器使用 0。",
        ))
    }
}

/// Runs one isolated, read-only pass and returns the `reading` object of the report.
pub fn capture(selection: &Selection, slot: u8) -> CliResult<Value> {
    let preferred_count = selection
        .profiles
        .iter()
        .flatten()
        .filter(|profile| profile.kind != Protocol::StandardHid)
        .count();
    let matches = selection.profiles.iter().flatten().count();
    let ambiguous = if preferred_count == 0 {
        matches
    } else {
        preferred_count
    };
    if ambiguous > 1 {
        return Err(CliError::failure(
            "多个接口符合电量协议。请省略槽号，仅导出接口元数据。",
        ));
    }
    validate_slot(selection.kind, slot)?;

    let endpoints = verified_endpoints(selection)?;
    let Some(receiver) = endpoints.first() else {
        return Ok(unsupported_reading(slot));
    };
    live::check_open_all(&endpoints)?;
    let physical = receiver.info.physical_id();
    let engine = BatteryEngine::with_support_slot(
        live::endpoints_source(endpoints),
        live::discarded_preferences(),
        std::sync::Arc::new(batteryharbor_engine::NoopSink),
        batteryharbor_engine::ReceiverClock::system(),
        false,
        Some(slot),
    );
    let engine = std::sync::Arc::new(engine);
    let reading = engine.capture_support_reading(&physical, slot);
    let mut map = Map::new();
    map.insert("slot".into(), slot.into());
    map.insert(
        "outcome".into(),
        if reading.completed {
            "completed".into()
        } else {
            "budgetLimited".into()
        },
    );
    map.insert(
        "peripheralLink".into(),
        reading.peripheral_link.as_str().into(),
    );
    map.insert("availability".into(), reading.availability.as_str().into());
    if let Some(issue) = reading.issue {
        map.insert("issue".into(), issue.as_str().into());
    }
    if let Some(percent) = reading.percent {
        map.insert("percent".into(), percent.into());
    }
    if let Some(charging) = reading.charging {
        map.insert("charging".into(), charging.into());
    }
    if let Some(full) = reading.full {
        map.insert("full".into(), full.into());
    }
    if reading.percent.is_some() {
        map.insert("approximate".into(), reading.approximate.into());
    }
    Ok(Value::Object(map))
}

/// A reading that was never attempted: the interface does not carry the protocol.
fn unsupported_reading(slot: u8) -> Value {
    json!({
        "slot": slot,
        "outcome": "notSupported",
        "peripheralLink": "unconfirmed",
        "availability": "unavailable",
        "issue": "unsupportedProtocol",
    })
}

/// The whole schema-version-1 report.
pub fn preview(model: &str, slot: Option<u8>) -> CliResult<Value> {
    let selection = selection(model)?;
    let reading = match slot {
        Some(slot) => Some(capture(&selection, slot)?),
        None => None,
    };
    let access = access_state(&selection.endpoints);

    let mut report = Map::new();
    report.insert("schemaVersion".into(), 1.into());
    report.insert("connection".into(), "usbReceiver".into());
    report.insert("appVersion".into(), VERSION.into());
    report.insert("platform".into(), "linux".into());
    report.insert("os".into(), os_description().into());
    report.insert("vidPid".into(), selection.model.clone().into());
    report.insert("access".into(), access.into());
    report.insert(
        "matchedProtocol".into(),
        selection
            .kind
            .map_or(Value::Null, |kind| kind.raw_value().into()),
    );
    report.insert("interfaces".into(), interfaces_json(&selection));
    if let Some(reading) = reading {
        report.insert("reading".into(), reading);
    }
    Ok(Value::Object(report))
}

fn interfaces_json(selection: &Selection) -> Value {
    let mut interfaces = Vec::new();
    for (index, device) in selection.endpoints.iter().enumerate() {
        let info = &device.info;
        let mut map = Map::new();
        if let Some(interface) = info
            .interface_number
            .and_then(|value| u8::try_from(value).ok())
        {
            map.insert("interfaceNumber".into(), interface.into());
        }
        map.insert("usagePage".into(), info.usage_page.into());
        map.insert("usage".into(), info.usage.into());
        if let Some(profile) = &selection.profiles[index] {
            map.insert("matchedProtocol".into(), profile.kind.raw_value().into());
            if let Some(field) = &profile.standard {
                map.insert("standardLogicalMaximum".into(), logical_max(field).into());
            }
        }
        if let Some(Some(shapes)) = selection.layouts.get(index) {
            map.insert(
                "reports".into(),
                Value::Array(shapes.iter().map(shape_json).collect()),
            );
        }
        interfaces.push(Value::Object(map));
    }
    Value::Array(interfaces)
}

fn shape_json(shape: &SupportReportShape) -> Value {
    json!({
        "direction": match shape.direction {
            Direction::Input => "input",
            Direction::Output => "output",
            Direction::Feature => "feature",
        },
        "reportID": shape.report_id,
        "payloadBits": shape.payload_bits,
    })
}

fn logical_max(field: &StandardField) -> i64 {
    i64::from(field.logical_max)
}

/// The report's `access` field: the shared access probe, rendered the way the schema says.
fn access_state(endpoints: &[HidDevice]) -> &'static str {
    match live::access_state(endpoints) {
        batteryharbor_engine::InputAccess::Granted => "granted",
        batteryharbor_engine::InputAccess::Denied => "denied",
        batteryharbor_engine::InputAccess::NotDetermined => "unknown",
    }
}

pub fn model_of(info: &batteryharbor_core::receiver_table::HIDDeviceInfo) -> String {
    format!("{:04x}:{:04x}", info.vendor_id, info.product_id)
}

/// Four hex digits on each side, as the macOS command accepted them.
fn parse_model(text: &str) -> CliResult<String> {
    let parts: Vec<&str> = text.split(':').collect();
    let valid = parts.len() == 2
        && parts
            .iter()
            .all(|part| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if !valid {
        return Err(CliError::usage(
            "请用 4 位十六进制 VID:PID（例如 046d:c53f）。",
        ));
    }
    Ok(text.to_ascii_lowercase())
}
