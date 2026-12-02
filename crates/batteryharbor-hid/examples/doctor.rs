//! Prints the permission report the way `batteryharbor doctor` will.
//!
//! `cargo run -p batteryharbor-hid --example doctor`

use batteryharbor_hid::doctor::{UDEV_RULE_PATH, diagnose};
use batteryharbor_hid::{SysfsRoot, enumerate};
use std::path::Path;

fn main() {
    let devices = enumerate(&SysfsRoot::system());
    let report = diagnose(&devices, Path::new(UDEV_RULE_PATH));
    for check in &report.checks {
        println!(
            "{:<10} {:<10} {}",
            check.status.as_str(),
            check.id,
            check.detail
        );
        if let Some(remedy) = &check.remedy {
            println!("           remedy: {remedy}");
        }
    }
    println!("worst: {}", report.worst().as_str());
}
