//! `batteryharbor apple`: the experimental Apple advertisement probe.
//!
//! macOS read AirPods and Beats levels through `system_profiler`. Linux has no equivalent,
//! and Apple's Continuity service is not published, so this prints the raw advertisement
//! bytes BlueZ holds — enough to capture a fixture from real hardware, and deliberately not
//! a battery level. The normal `ble scan` keeps reporting these devices as unknown.

use batteryharbor_ble::snapshot;
use serde_json::json;

use crate::error::{CliError, CliResult};
use crate::output::print_json;

pub fn probe(as_json: bool) -> CliResult {
    let snapshot = snapshot().map_err(|error| {
        CliError::failure(format!(
            "无法连接 BlueZ：{error}；确认 bluetooth 服务已启动（systemctl status bluetooth）"
        ))
    })?;
    let found = batteryharbor_apple::advertisements(&snapshot);
    if as_json {
        print_json(&json!({
            "advertisements": batteryharbor_apple::fixture(&snapshot),
        }))?;
        return Ok(());
    }
    if found.is_empty() {
        println!("没有看到 Apple 设备的广播数据。");
        println!(
            "广播只在设备处于可发现范围时由 BlueZ 保留；已配对但没在广播的 AirPods 不会出现。"
        );
        println!("这一项是实验性的：目前只采集原始字节，不解析电量。");
        return Ok(());
    }
    for advertisement in &found {
        let name = advertisement.name.as_deref().unwrap_or("(未命名)");
        let link = if advertisement.connected {
            "已连接"
        } else {
            "未连接"
        };
        let message = advertisement
            .message_type
            .map_or("—".to_string(), |kind| format!("{kind:#x}"));
        println!("{name}  {link}  消息类型 {message}  {}", advertisement.hex);
    }
    println!("\n以上是原始广播字节，不是电量。可用 `--json` 保存为夹具。");
    Ok(())
}
