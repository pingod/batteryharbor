//! Prints every HID interface the way the macOS `--hid` diagnostic did.
//!
//! `cargo run -p batteryharbor-hid --example hid_list [--descriptors]`
//!
//! This is a development aid; the shipped CLI is `batteryharbor hid list`.

use batteryharbor_core::receiver_table::ReceiverTable;
use batteryharbor_hid::{SysfsRoot, enumerate};

fn main() {
    let with_descriptors = std::env::args().any(|arg| arg == "--descriptors");
    let devices = enumerate(&SysfsRoot::system());
    for device in &devices {
        let info = &device.info;
        let kind = ReceiverTable::kind(info);
        println!(
            "{:04x}:{:04x} iface={} page=0x{:04x} usage={} transport={} product={} node={} kind={}",
            info.vendor_id,
            info.product_id,
            info.interface_number
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string()),
            info.usage_page,
            info.usage,
            info.transport,
            info.product.as_deref().unwrap_or("-"),
            device.node.display(),
            kind.raw_value(),
        );
        if with_descriptors {
            let hex: Vec<String> = info
                .report_descriptor
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            println!("  descriptor: {}", hex.join(" "));
            for element in &info.battery_elements {
                println!(
                    "  battery element: page=0x{:04x} usage=0x{:04x} report={} size={} count={} range={}..{}",
                    element.usage_page,
                    element.usage,
                    element.report_id,
                    element.report_size,
                    element.report_count,
                    element.logical_minimum,
                    element.logical_maximum,
                );
            }
        }
    }
    if devices.is_empty() {
        println!("no hidraw devices");
    }
}
