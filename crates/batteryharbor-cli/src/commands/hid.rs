//! `batteryharbor hid list`: every HID interface sysfs reports, and what the table makes of it.
//!
//! This is the Linux replacement for the macOS `--hid` switch. It never opens a node, so it
//! works without any udev rule and is safe to paste into an issue (unless `--descriptors`).

use batteryharbor_core::receiver_table::ReceiverTable;
use batteryharbor_hid::SysfsRoot;
use batteryharbor_hid::sysfs::{HidDevice, enumerate};
use serde_json::json;

use crate::error::CliResult;
use crate::output::print_json;

pub fn list(as_json: bool, descriptors: bool) -> CliResult {
    let devices = enumerate(&SysfsRoot::system());
    if as_json {
        let rows: Vec<_> = devices
            .iter()
            .map(|device| describe(device, descriptors))
            .collect();
        print_json(&json!({ "devices": rows }))?;
        return Ok(());
    }
    if devices.is_empty() {
        println!("没有找到 hidraw 设备。");
        return Ok(());
    }
    for device in &devices {
        let info = &device.info;
        println!(
            "{:04x}:{:04x} hidraw{} iface={} page=0x{:04x} usage=0x{:02x} transport={} product={} kind={}",
            info.vendor_id,
            info.product_id,
            device.index,
            info.interface_number
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string()),
            info.usage_page,
            info.usage,
            info.transport,
            info.product.as_deref().unwrap_or("-"),
            ReceiverTable::kind(info).raw_value(),
        );
        if descriptors && !info.report_descriptor.is_empty() {
            let hex: Vec<String> = info
                .report_descriptor
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            println!("    descriptor: {}", hex.join(" "));
        }
    }
    Ok(())
}

fn describe(device: &HidDevice, descriptors: bool) -> serde_json::Value {
    let info = &device.info;
    let mut row = json!({
        "node": device.node.display().to_string(),
        "index": device.index,
        "usb": format!("{:04x}:{:04x}", info.vendor_id, info.product_id),
        "transport": info.transport,
        "usagePage": info.usage_page,
        "usage": info.usage,
        "interface": info.interface_number,
        "location": info.location_id,
        "physical": info.physical_id(),
        "generation": device.generation,
        "kind": ReceiverTable::kind(info).raw_value(),
        "looksLikeReceiver": ReceiverTable::looks_like_receiver(info),
    });
    if let Some(product) = &info.product {
        row["product"] = json!(product);
    }
    if descriptors {
        row["descriptor"] = json!(hex(&info.report_descriptor));
    }
    row
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
