//! `batteryharbor doctor`: why a receiver cannot be read, and what to do about it.

use std::path::Path;

use batteryharbor_hid::SysfsRoot;
use batteryharbor_hid::doctor::{CheckStatus, Report, UDEV_RULE_PATH, diagnose};
use batteryharbor_hid::sysfs::enumerate;
use serde_json::json;

use crate::error::{CliError, CliResult, ExitCode};
use crate::output::print_json;

pub fn run(as_json: bool) -> CliResult {
    let devices = enumerate(&SysfsRoot::system());
    let report = diagnose(&devices, Path::new(UDEV_RULE_PATH));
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
