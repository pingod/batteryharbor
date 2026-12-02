//! Permission diagnostics: why a receiver could not be opened, and what to do about it.
//!
//! macOS answered this with `IOHIDCheckAccess`. Linux has no such call: access is whatever
//! udev granted the user for `/dev/hidrawN`, so the check is the open itself, and the advice
//! is the udev rule that would grant it. `batteryharbor doctor` prints this as a table or as
//! JSON; the exit code follows the CLI contract (0 fine, 3 permission, 1 anything else).

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use batteryharbor_core::channel::ChannelError;

use crate::sysfs::HidDevice;

/// Where the udev rule normally lives.
pub const UDEV_RULE_PATH: &str = "/etc/udev/rules.d/60-batteryharbor.rules";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    /// Works as it should.
    Ok,
    /// Works, but something worth knowing (no udev rule, an unreadable descriptor).
    Warn,
    /// A receiver exists that this user cannot open.
    Permission,
    /// The subsystem is absent or broken; the feature cannot be used at all.
    Error,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Permission => "permission",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub id: &'static str,
    pub status: CheckStatus,
    pub detail: String,
    /// What the user can do, when something is wrong.
    pub remedy: Option<String>,
}

impl Check {
    /// A check that passed. Public so the CLI can add session-level checks (BlueZ, the
    /// notification daemon) without the report losing its shape.
    pub fn ok(id: &'static str, detail: impl Into<String>) -> Self {
        Self {
            id,
            status: CheckStatus::Ok,
            detail: detail.into(),
            remedy: None,
        }
    }

    /// A check that found something worth knowing. Also public, for the same reason.
    pub fn warn(id: &'static str, detail: impl Into<String>) -> Self {
        Self::with_status(id, CheckStatus::Warn, detail)
    }

    pub fn with_status(id: &'static str, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            id,
            status,
            detail: detail.into(),
            remedy: None,
        }
    }

    pub fn with_remedy(mut self, remedy: impl Into<String>) -> Self {
        self.remedy = Some(remedy.into());
        self
    }
}

/// The whole report. `worst` is what the CLI exit code is derived from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    pub fn worst(&self) -> CheckStatus {
        if self
            .checks
            .iter()
            .any(|check| check.status == CheckStatus::Error)
        {
            return CheckStatus::Error;
        }
        if self
            .checks
            .iter()
            .any(|check| check.status == CheckStatus::Permission)
        {
            return CheckStatus::Permission;
        }
        if self
            .checks
            .iter()
            .any(|check| check.status == CheckStatus::Warn)
        {
            return CheckStatus::Warn;
        }
        CheckStatus::Ok
    }
}

/// Runs every check that does not need root.
pub fn diagnose(devices: &[HidDevice], udev_path: &Path) -> Report {
    let mut checks = Vec::new();

    checks.push(if devices.is_empty() {
        Check::with_status(
            "hidraw",
            CheckStatus::Warn,
            "没有找到任何 hidraw 设备；接收器可能未插好，或内核未加载 hidraw 模块",
        )
    } else {
        Check::ok(
            "hidraw",
            format!(
                "{} 个 HID 接口，{} 个可识别为接收器",
                devices.len(),
                receiver_count(devices)
            ),
        )
    });

    checks.push(check_udev(udev_path));
    checks.push(check_access(devices));

    let descriptors = devices
        .iter()
        .filter(|device| device.info.report_descriptor.is_empty())
        .count();
    if descriptors > 0 {
        checks.push(
            Check::with_status(
                "descriptor",
                CheckStatus::Warn,
                format!("{descriptors} 个接口的报告描述符不可读，匹配将退化为 ID 与名称"),
            )
            .with_remedy("若为 AppArmor/SELinux 限制，请检查对应的 deny 日志"),
        );
    }

    Report { checks }
}

fn receiver_count(devices: &[HidDevice]) -> usize {
    devices
        .iter()
        .filter(|device| {
            batteryharbor_core::receiver_table::ReceiverTable::profile(&device.info).is_some()
        })
        .count()
}

/// An installed rule is reported as-is; without one the user is told how to get it.
pub fn check_udev(path: &Path) -> Check {
    match fs::read_to_string(path) {
        Ok(contents) => {
            let hidraw = contents.contains("SUBSYSTEM==\"hidraw\"");
            let uaccess = contents.contains("uaccess") || contents.contains("TAG+=\"uaccess\"");
            if hidraw && uaccess {
                Check::ok("udev", format!("{} 已安装", path.display()))
            } else {
                Check::with_status(
                    "udev",
                    CheckStatus::Warn,
                    format!("{} 存在，但缺少 hidraw + uaccess 规则", path.display()),
                )
                .with_remedy("运行 `batteryharbor setup udev` 以安装随包规则")
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Check::with_status(
            "udev",
            CheckStatus::Warn,
            format!("未安装 udev 规则（{} 不存在）", path.display()),
        )
        .with_remedy("运行 `batteryharbor setup udev` 以安装随包规则"),
        Err(error) => Check::with_status(
            "udev",
            CheckStatus::Warn,
            format!("无法读取 {}：{error}", path.display()),
        ),
    }
}

/// Opening each receiver is the only honest access test. It is read-only: no report is sent.
fn check_access(devices: &[HidDevice]) -> Check {
    let mut denied = Vec::new();
    let mut other = Vec::new();
    let mut opened = 0;
    for device in devices {
        if batteryharbor_core::receiver_table::ReceiverTable::profile(&device.info).is_none() {
            continue;
        }
        match try_open(&device.node) {
            Ok(()) => opened += 1,
            Err(error) => match error.raw_os_error() {
                Some(libc::EACCES) | Some(libc::EPERM) => denied.push(device.info.physical_id()),
                _ => other.push(format!(
                    "{}: {}",
                    device.info.physical_id(),
                    ChannelError::from_errno(error.raw_os_error().unwrap_or(0)).as_str()
                )),
            },
        }
    }

    if !denied.is_empty() {
        let mut unique: BTreeSet<String> = BTreeSet::new();
        unique.extend(denied);
        return Check::with_status(
            "access",
            CheckStatus::Permission,
            format!(
                "无权打开：{}",
                unique.into_iter().collect::<Vec<_>>().join(", ")
            ),
        )
        .with_remedy("运行 `sudo batteryharbor setup udev`，重新插拔接收器后重试");
    }
    if !other.is_empty() {
        return Check::with_status(
            "access",
            CheckStatus::Error,
            format!("无法打开：{}", other.join("; ")),
        )
        .with_remedy("确认没有其他驱动占用该接口，或查看 dmesg 中的 hidraw 错误");
    }
    if opened == 0 {
        return Check::with_status("access", CheckStatus::Warn, "当前没有可识别的接收器接口");
    }
    Check::ok("access", format!("{opened} 个接收器接口可打开"))
}

fn try_open(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map(drop)
}

/// The rule `setup udev` installs. Narrow on purpose: hidraw nodes are readable by the user
/// at the seat, not by every local account.
pub fn udev_rules() -> &'static str {
    "# BatteryHarbor: allow the seat user to talk to HID receivers and i2c monitors.\n\
     # Installed by `batteryharbor setup udev`.\n\
     SUBSYSTEM==\"hidraw\", TAG+=\"uaccess\"\n\
     SUBSYSTEM==\"i2c-dev\", TAG+=\"uaccess\"\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryharbor_core::receiver_table::HIDDeviceInfo;

    fn device(vendor: u16, product: u16) -> HidDevice {
        HidDevice {
            index: 0,
            node: std::path::PathBuf::from("/dev/null"),
            info: HIDDeviceInfo {
                vendor_id: vendor,
                product_id: product,
                transport: "USB".to_string(),
                usage_page: 0xff02,
                usage: 0x02,
                location_id: 1,
                ..Default::default()
            },
            generation: 0,
        }
    }

    #[test]
    fn a_missing_rule_is_a_warning_with_a_remedy() {
        let check = check_udev(Path::new("/nonexistent/60-batteryharbor.rules"));
        assert_eq!(check.status, CheckStatus::Warn);
        assert!(check.remedy.unwrap().contains("setup udev"));
    }

    #[test]
    fn a_rule_without_uaccess_is_not_enough() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules");
        fs::write(&path, "SUBSYSTEM==\"hidraw\", MODE=\"0660\"\n").unwrap();
        assert_eq!(check_udev(&path).status, CheckStatus::Warn);
        fs::write(&path, udev_rules()).unwrap();
        assert_eq!(check_udev(&path).status, CheckStatus::Ok);
    }

    /// The packaged file is what AppImage and AUR users install by hand; it must be the exact
    /// rules `setup udev` writes, or `doctor` would report a package rule it disagrees with.
    #[test]
    fn the_packaged_rule_file_matches_the_generated_rules() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packaging/udev/60-batteryharbor.rules");
        let packaged = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        assert_eq!(packaged, udev_rules());
    }

    #[test]
    fn no_devices_is_a_warning_not_an_error() {
        let report = diagnose(&[], Path::new("/nonexistent"));
        assert_eq!(report.worst(), CheckStatus::Warn);
        assert!(report.checks.iter().any(|check| check.id == "hidraw"));
    }

    #[test]
    fn an_unreadable_descriptor_is_reported() {
        let mut listed = device(0x3554, 0xfa09);
        listed.node = Path::new("/dev/null").to_path_buf();
        let report = diagnose(&[listed], Path::new("/nonexistent"));
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.id == "descriptor" && check.status == CheckStatus::Warn)
        );
    }

    #[test]
    fn the_worst_status_wins() {
        let report = Report {
            checks: vec![
                Check::ok("a", "fine"),
                Check::with_status("b", CheckStatus::Warn, "meh"),
                Check::with_status("c", CheckStatus::Permission, "no"),
            ],
        };
        assert_eq!(report.worst(), CheckStatus::Permission);
        let broken = Report {
            checks: vec![
                Check::with_status("c", CheckStatus::Permission, "no"),
                Check::with_status("d", CheckStatus::Error, "broken"),
            ],
        };
        assert_eq!(broken.worst(), CheckStatus::Error);
    }
}
