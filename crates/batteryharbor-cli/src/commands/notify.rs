//! `batteryharbor notify`: prove the desktop will actually show a reminder.
//!
//! macOS hid this behind a system permission dialog. Linux has no permission to grant — the
//! notification daemon either answers on the session bus or it does not — so the useful
//! diagnostic is to send one real notification and report what the daemon said. Nothing is
//! persisted and no device is touched.

use batteryharbor_notify::{Notification, Urgency};
use serde_json::json;

use crate::error::{CliError, CliResult};
use crate::output::print_json;

/// Posts one notification. A desktop without a daemon is reported as a runtime failure, with
/// the reason the call failed, rather than as success with no visible effect.
pub fn test(as_json: bool) -> CliResult {
    let notification = Notification::new(
        "BatteryHarbor 通知测试",
        "如果你看到这条消息，低电量提醒可以送达。",
    )
    .with_urgency(Urgency::Normal);

    match batteryharbor_notify::send(&notification) {
        Ok(id) => {
            if as_json {
                print_json(&json!({ "sent": true, "id": id }))?;
            } else {
                println!("已发送测试通知（id {id}）。没有看到的话，检查桌面通知设置。");
            }
            Ok(())
        }
        Err(error) => {
            if as_json {
                print_json(&json!({ "sent": false, "error": error.to_string() }))?;
            }
            Err(CliError::failure(format!(
                "无法发送通知：{error}；确认桌面正在运行，且 org.freedesktop.Notifications 可用"
            )))
        }
    }
}
