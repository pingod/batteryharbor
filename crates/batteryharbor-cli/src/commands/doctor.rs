//! `batteryharbor doctor`: why a receiver cannot be read, and what to do about it.
//!
//! The hidraw checks come from `batteryharbor-hid`, which is the only place that knows what a
//! receiver interface looks like. The M2 checks (BlueZ, the notification daemon) are added
//! here, because they are session conditions rather than receiver conditions: a missing
//! notification daemon never stops `devices` from working, so it is a warning.

use std::path::Path;

use batteryharbor_ble::BluetoothScanState;
use batteryharbor_hid::SysfsRoot;
use batteryharbor_hid::doctor::{Check, CheckStatus, Report, UDEV_RULE_PATH, diagnose};
use batteryharbor_hid::sysfs::enumerate;
use serde_json::json;

use crate::error::{CliError, CliResult, ExitCode};
use crate::output::print_json;

pub fn run(as_json: bool) -> CliResult {
    let devices = enumerate(&SysfsRoot::system());
    let mut report = diagnose(&devices, Path::new(UDEV_RULE_PATH));
    report.checks.extend(session_checks());
    if as_json {
        print_json(&report_json(&report))?;
    } else {
        print_report(&report);
    }
    match report.worst() {
        CheckStatus::Ok | CheckStatus::Warn => Ok(()),
        CheckStatus::Permission => Err(CliError::silent(ExitCode::Permission)),
        CheckStatus::Error => Err(CliError::silent(ExitCode::Failure)),
    }
}

/// The two session services the reminders depend on. Both are warnings: neither affects
/// reading a receiver, and a machine with no desktop at all is a supported configuration.
fn session_checks() -> Vec<Check> {
    let mut checks = Vec::new();
    match batteryharbor_ble::snapshot() {
        Ok(snapshot) => {
            let bluetooth = if snapshot.scan_state == BluetoothScanState::Ready {
                Check::ok(
                    "bluetooth",
                    format!("BlueZ 可用，{} 个已知设备", snapshot.devices.len()),
                )
            } else {
                Check::warn("bluetooth", format!("BlueZ：{}", snapshot.status))
                    .with_remedy("蓝牙关闭或适配器不可用时，蓝牙设备行会保持未知；其余功能不受影响")
            };
            checks.push(bluetooth);
        }
        Err(error) => checks.push(
            Check::warn("bluetooth", format!("BlueZ 不可用：{error}"))
                .with_remedy("systemctl status bluetooth；没有蓝牙时此项可以忽略"),
        ),
    }
    checks.push(if batteryharbor_notify::available() {
        Check::ok("notify", "桌面通知服务可用")
    } else {
        Check::warn("notify", "没有可用的桌面通知服务")
            .with_remedy("确认桌面会话正在运行；无桌面时低电量提醒不可用，其余功能不受影响")
    });
    checks
}

fn report_json(report: &Report) -> serde_json::Value {
    json!({
        "worst": report.worst().as_str(),
        "checks": report.checks.iter().map(|check| json!({
            "id": check.id,
            "status": check.status.as_str(),
            "detail": check.detail,
            "remedy": check.remedy,
        })).collect::<Vec<_>>(),
    })
}

fn print_report(report: &Report) {
    for check in &report.checks {
        let marker = match check.status {
            CheckStatus::Ok => "ok  ",
            CheckStatus::Warn => "warn",
            CheckStatus::Permission => "perm",
            CheckStatus::Error => "err ",
        };
        println!("{marker}  {:<10}  {}", check.id, check.detail);
        if let Some(remedy) = &check.remedy {
            println!("        → {remedy}");
        }
    }
    match report.worst() {
        CheckStatus::Ok => println!("\n一切正常。"),
        CheckStatus::Warn => println!("\n可用，但有需要留意的地方（见上方 warn）。"),
        CheckStatus::Permission => {
            println!(
                "\n接收器存在，但当前用户无权打开。运行 `sudo batteryharbor setup udev` 后重新插拔。"
            )
        }
        CheckStatus::Error => println!("\n存在无法恢复的错误，见上方 err。"),
    }
}
