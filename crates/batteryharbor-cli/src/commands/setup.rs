//! `batteryharbor setup udev`: install the udev rule that grants the seat user access.
//!
//! The AppImage cannot ship a rule into `/etc` itself, so this is the one command that needs
//! root. It writes exactly the rule the doctor check looks for and then reloads udev.

use std::path::Path;

use batteryharbor_hid::doctor::{UDEV_RULE_PATH, udev_rules};

use crate::error::{CliError, CliResult, ExitCode};
use crate::output::print_json;
use serde_json::json;

pub fn udev(dry_run: bool, as_json: bool) -> CliResult {
    let rules = udev_rules();
    if dry_run {
        if as_json {
            print_json(&json!({ "path": UDEV_RULE_PATH, "rules": rules }))?;
        } else {
            print!("{rules}");
        }
        return Ok(());
    }
    if !is_root() {
        return Err(CliError::new(
            ExitCode::Permission,
            "安装 udev 规则需要 root：运行 `sudo batteryharbor setup udev`。",
        ));
    }

    let path = Path::new(UDEV_RULE_PATH);
    std::fs::write(path, rules)
        .map_err(|error| CliError::failure(format!("无法写入 {}：{error}", path.display())))?;
    println!("已写入 {}", path.display());

    // Reload is best effort: the rule is installed either way, and a container without udev
    // must not turn a successful install into a failure.
    let reload = run("udevadm", &["control", "--reload-rules"]);
    let trigger = run("udevadm", &["trigger"]);
    let reloaded = reload.is_ok() && trigger.is_ok();
    if reloaded {
        println!("udev 规则已重新加载；重新插拔接收器后生效。");
    } else {
        println!("规则已安装，但 udevadm 未能重新加载；重新插拔接收器或重启后生效。");
    }
    if as_json {
        print_json(&json!({
            "path": UDEV_RULE_PATH,
            "written": true,
            "reloaded": reloaded,
        }))?;
    }
    Ok(())
}

fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

fn run(command: &str, args: &[&str]) -> std::io::Result<()> {
    let status = std::process::Command::new(command)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{command} exited with {status}"
        )))
    }
}
