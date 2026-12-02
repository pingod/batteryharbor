//! `batteryharbor probe`: the device table, explained.
//!
//! A port of the macOS `DeviceProbeCommand`. The table is data compiled into the binary, so
//! "why was my device not recognised" must be answerable without a debugger. Output is plain
//! text or JSON so a report can paste it verbatim.

use batteryharbor_core::receiver_table::{Protocol, ReceiverTable};
use batteryharbor_core::registry::{DeviceRecord, DeviceRegistry, MatchSpec, RECORDS, Role};
use batteryharbor_hid::SysfsRoot;
use batteryharbor_hid::sysfs::enumerate;
use serde_json::{Map, Value, json};

use crate::error::{CliError, CliResult};
use crate::output::{VERSION, print_json};

pub fn list(as_json: bool, protocol: Option<&str>) -> CliResult {
    let filter = match protocol {
        Some(text) => Some(parse_protocol(text)?),
        None => None,
    };
    let records: Vec<&DeviceRecord> = RECORDS
        .iter()
        .filter(|record| filter.is_none_or(|kind| record.protocol == kind))
        .collect();

    if as_json {
        let rows: Vec<Value> = records.iter().map(|record| record_json(record)).collect();
        print_json(&json!({ "version": VERSION, "records": rows }))?;
        return Ok(());
    }

    let battery = records
        .iter()
        .filter(|record| record.role == Role::Battery)
        .count();
    println!(
        "{} records (battery: {battery}, peer: {})",
        records.len(),
        records.len() - battery
    );
    for record in records {
        let role = if record.role == Role::Peer {
            " (peer)"
        } else {
            ""
        };
        println!(
            "  {}{role}  protocol={}  {}",
            record.id,
            record.protocol.raw_value(),
            record.name.unwrap_or("")
        );
        println!("      {}", describe(&record.match_spec));
    }
    Ok(())
}

pub fn explain(record_id: &str) -> CliResult {
    let record = DeviceRegistry::record(record_id).ok_or_else(|| {
        CliError::not_found(format!(
            "没有叫 {record_id} 的记录；用 `batteryharbor probe list` 查看全部"
        ))
    })?;
    println!("record: {}", record.id);
    println!("protocol: {}", record.protocol.raw_value());
    println!("role: {}", role_str(record.role));
    if let Some(name) = record.name {
        println!("name: {name}");
    }
    if let Some(category) = record.category {
        println!("category: {category}");
    }
    if let Some(transaction) = record.transaction {
        println!("transaction: 0x{transaction:02x}");
    }
    if let Some(report_id) = record.report_id {
        println!("reportID: 0x{report_id:02x}");
    }
    if let Some(payload) = record.payload_length {
        println!("payloadLength: {payload}");
    }
    if let Some(slots) = record.slots {
        println!("slots: {slots}");
    }
    if !record.input_reports.is_empty() {
        let reports: Vec<String> = record
            .input_reports
            .iter()
            .map(|report| format!("0x{report:02x}"))
            .collect();
        println!("inputReports: {}", reports.join(", "));
    }
    if let Some(peer) = record.peer {
        println!("peer: {peer}");
    }
    println!("verified: {}", record.verified);
    if let Some(note) = record.note {
        println!("note: {note}");
    }
    println!("match: {}", describe(&record.match_spec));
    if let Some(peer) = DeviceRegistry::peer_record(record) {
        println!("peer match: {}", describe(&peer.match_spec));
    }
    Ok(())
}

/// Enumerates HID interfaces and explains each decision. Read-only: no node is opened and no
/// frame is sent, which is why it runs without any udev rule.
pub fn decide(as_json: bool) -> CliResult {
    let devices = enumerate(&SysfsRoot::system());
    let mut rows: Vec<Value> = Vec::new();
    for device in &devices {
        let info = &device.info;
        let decision = DeviceRegistry::decide(info);
        let profile = ReceiverTable::profile(info);
        let mut row = Map::new();
        row.insert(
            "usb".into(),
            format!("{:04x}:{:04x}", info.vendor_id, info.product_id).into(),
        );
        row.insert("node".into(), device.node.display().to_string().into());
        row.insert("transport".into(), info.transport.clone().into());
        row.insert(
            "usagePage".into(),
            format!("0x{:04x}", info.usage_page).into(),
        );
        row.insert("usage".into(), format!("0x{:04x}", info.usage).into());
        if let Some(product) = info.product.as_deref().filter(|text| !text.is_empty()) {
            row.insert("product".into(), product.into());
        }
        if let Some(interface) = info.interface_number {
            row.insert("interface".into(), interface.into());
        }
        if let Some(record) = decision.record {
            row.insert("record".into(), record.id.into());
            row.insert("protocol".into(), record.protocol.raw_value().into());
            if let Some(profile) = &decision.profile {
                row.insert("name".into(), profile.name.clone().into());
            }
        }
        let rejected: Vec<Value> = decision
            .evaluated
            .iter()
            .filter_map(|(id, unmet)| {
                let unmet = unmet.as_ref()?;
                if Some(*id) == decision.record.map(|record| record.id)
                    || unmet.starts_with("MatchUsb: vendor")
                {
                    return None;
                }
                Some(json!({ "record": id, "missing": unmet }))
            })
            .collect();
        row.insert("rejected".into(), Value::Array(rejected.clone()));
        row.insert(
            "fallback".into(),
            profile
                .as_ref()
                .map_or(Value::Null, |profile| profile.kind.raw_value().into()),
        );
        rows.push(Value::Object(row));
    }

    if as_json {
        print_json(&json!({ "version": VERSION, "devices": rows }))?;
        return Ok(());
    }
    if rows.is_empty() {
        println!("no HID interfaces matched the enumerator");
    }
    for row in &rows {
        let usb = row["usb"].as_str().unwrap_or("?");
        let usage = format!(
            "{}/{}",
            row["usagePage"].as_str().unwrap_or("?"),
            row["usage"].as_str().unwrap_or("?")
        );
        let interface = row["interface"]
            .as_i64()
            .map(|value| format!(" if{value}"))
            .unwrap_or_default();
        let product = row["product"]
            .as_str()
            .map(|text| format!(" \"{text}\""))
            .unwrap_or_default();
        println!("{usb}{interface} usage={usage}{product}");
        let verdict = match row["record"].as_str() {
            Some(record) => format!("{record} → {}", row["protocol"].as_str().unwrap_or("nil")),
            None => format!(
                "no match (fallback: {})",
                row["fallback"].as_str().unwrap_or("none")
            ),
        };
        println!("    {verdict}");
        if row["record"].is_null()
            && let Some(rejected) = row["rejected"].as_array()
            && !rejected.is_empty()
        {
            let first: Vec<String> = rejected
                .iter()
                .take(3)
                .map(|entry| {
                    format!(
                        "{}: {}",
                        entry["record"].as_str().unwrap_or("?"),
                        entry["missing"].as_str().unwrap_or("?")
                    )
                })
                .collect();
            println!("    rejected by: {}", first.join("; "));
        }
    }
    Ok(())
}

fn record_json(record: &DeviceRecord) -> Value {
    let mut row = json!({
        "id": record.id,
        "protocol": record.protocol.raw_value(),
        "role": role_str(record.role),
        "verified": record.verified,
        "match": describe(&record.match_spec),
    });
    if let Some(name) = record.name {
        row["name"] = json!(name);
    }
    if let Some(category) = record.category {
        row["category"] = json!(category);
    }
    if !record.input_reports.is_empty() {
        row["inputReports"] = json!(record.input_reports);
    }
    row
}

fn role_str(role: Role) -> &'static str {
    match role {
        Role::Battery => "battery",
        Role::Peer => "peer",
    }
}

fn parse_protocol(text: &str) -> CliResult<Protocol> {
    const ALL: [Protocol; 21] = [
        Protocol::None,
        Protocol::Qhw,
        Protocol::Logitech,
        Protocol::Yjx,
        Protocol::AulaF75,
        Protocol::AulaSc580,
        Protocol::Razer,
        Protocol::Keychron,
        Protocol::Glorious,
        Protocol::SteelSeries,
        Protocol::Compx,
        Protocol::Mchose,
        Protocol::AtkKeyboard,
        Protocol::AsusMouse,
        Protocol::AsusOmni,
        Protocol::KeychronLink,
        Protocol::EndgameGear,
        Protocol::Vaxee,
        Protocol::NordicDongle,
        Protocol::Pmo,
        Protocol::StandardHid,
    ];
    ALL.into_iter()
        .find(|kind| kind.raw_value() == text)
        .ok_or_else(|| CliError::usage(format!("未知协议 {text}；用 `probe list` 查看全部")))
}

/// The same rendering the macOS command used, so pasted reports look familiar.
fn describe(spec: &MatchSpec) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !spec.vids.is_empty() {
        let vids: Vec<String> = spec
            .vids
            .iter()
            .map(|value| format!("{value:04x}"))
            .collect();
        let pids = if spec.any_pid {
            "*".to_string()
        } else {
            spec.pids
                .iter()
                .map(|value| format!("{value:04x}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        parts.push(format!("usb {}:{pids}", vids.join(",")));
    }
    if let Some(page) = spec.usage_page {
        parts.push(format!("usagePage {}", hex(page)));
    }
    if let Some(usage) = spec.usage {
        parts.push(format!("usage {}", hex(usage)));
    }
    if let Some(interface) = spec.interface_number {
        parts.push(format!("interface {interface}"));
    }
    if let Some(glob) = spec.product_glob {
        parts.push(format!("product ~ {glob}"));
    }
    if spec.requires_vendor_collection {
        parts.push("vendor collection".to_string());
    }
    if spec.requires_location {
        parts.push("location != 0".to_string());
    }
    for signature in spec.descriptor_signatures {
        let bytes: String = signature.iter().map(|byte| format!("{byte:02x}")).collect();
        parts.push(format!("descriptor {bytes}"));
    }
    for shape in spec.shapes {
        parts.push(format!(
            "report 0x{:02x}:{}:{}",
            shape.report_id, shape.main_tag, shape.payload_length
        ));
    }
    if parts.is_empty() {
        "(matches anything)".to_string()
    } else {
        parts.join(" · ")
    }
}

fn hex(value: u16) -> String {
    if value > 0xFF {
        format!("0x{value:04x}")
    } else {
        format!("0x{value:02x}")
    }
}
