//! `batteryharbord`: the headless reminder daemon.
//!
//! The macOS app was a menu-bar app that was always running, so its `ChargeReminderService`
//! lived inside the UI process. On Linux the GUI may not be running — and a reminder must
//! still arrive — so the policy, the BlueZ reads and the notification call live here, in a
//! process with no window. It is deliberately small: the engine owns the receivers, BlueZ and
//! the monitors are read once a minute, and the reminder policy is the shared, tested one.
//!
//! Run by `systemd --user` (see `packaging/systemd/batteryharbord.service`) or, on a desktop
//! with no user manager, from the XDG autostart entry. `--once` prints what it would do
//! without writing anything, which is what makes it diagnosable.

mod app;
mod log;
mod signals;

use std::path::PathBuf;
use std::sync::Arc;

use batteryharbor_engine::{JsonPreferenceValues, PreferenceValues, ReceiverPreferences};
use batteryharbor_status::xdg;
use clap::Parser;
use serde_json::Value;

#[derive(Parser)]
#[command(
    name = "batteryharbord",
    version = env!("CARGO_PKG_VERSION"),
    about = "BatteryHarbor 的低电量提醒守护进程（Linux）"
)]
struct Cli {
    /// 只检查一次并打印结果，不发送通知、不写状态
    #[arg(long)]
    once: bool,
    /// 打印每次轮询的细节
    #[arg(long, short)]
    verbose: bool,
    /// `--once` 时以 JSON 输出
    #[arg(long)]
    json: bool,
    /// 状态文件（默认 `$XDG_STATE_HOME/batteryharbor/state.json`）
    #[arg(long, value_name = "PATH")]
    state: Option<PathBuf>,
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    log::set_verbose(cli.verbose);
    let path = match cli.state.clone().map(Ok).unwrap_or_else(xdg::state_path) {
        Ok(path) => path,
        Err(error) => {
            log::info(format!("无法定位状态文件：{error}"));
            return std::process::ExitCode::FAILURE;
        }
    };
    match run(cli, path) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            log::info(error);
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, path: PathBuf) -> Result<(), String> {
    if cli.once {
        return once(&path, cli.json);
    }

    let values = Arc::new(load_values(&path)?);
    let engine = Arc::new(batteryharbor_status::engine_with(
        batteryharbor_status::live_receiver_source(),
        ReceiverPreferences::new(values.clone()),
    ));
    let mut app = app::App::new(values, engine.clone());
    signals::install();
    engine.start();
    let settings = app.settings();
    log::info(format!(
        "batteryharbord {} 已启动（pid {}，状态文件 {}）",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        xdg::display_path(&path)
    ));
    log::info(format!(
        "低电量提醒：{}，阈值 {}%，每 {} 秒检查一次",
        if settings.enabled { "开启" } else { "关闭" },
        settings.threshold,
        app::TICK as u32
    ));

    while !signals::stop_requested() {
        let now = now_seconds();
        app.tick(now);
        log::debug(format!(
            "轮询：{} 个接收器行，{} 个蓝牙行，{} 台显示器",
            app.wireless().len(),
            app.bluetooth().rows.len(),
            app.displays().len()
        ));
        signals::sleep(app::TICK);
    }

    log::info("收到停止请求，正在退出");
    engine.stop();
    Ok(())
}

/// One pass, no writes: what the daemon would notify about right now, and why it would not.
fn once(path: &PathBuf, as_json: bool) -> Result<(), String> {
    let values: Arc<dyn PreferenceValues> = Arc::new(ReadOnly(load_values(path)?));
    let engine = Arc::new(batteryharbor_status::engine(values.clone()));
    let mut app = app::App::new(values, engine.clone());
    let now = now_seconds();
    app.collect(now);
    let report = app::report_json(&app, now);
    if as_json {
        let text = serde_json::to_string_pretty(&report)
            .map_err(|error| format!("无法序列化 JSON：{error}"))?;
        println!("{text}");
        return Ok(());
    }
    let settings = app.settings();
    println!(
        "提醒：{}，阈值 {}%，通知服务：{}",
        if settings.enabled { "开启" } else { "关闭" },
        settings.threshold,
        if batteryharbor_notify::available() {
            "可用"
        } else {
            "不可用"
        }
    );
    let wireless = app.wireless();
    if wireless.is_empty() {
        println!("接收器：无");
    } else {
        for row in &wireless {
            let percent = row
                .sample
                .as_ref()
                .and_then(|sample| sample.percent)
                .map_or("—".to_string(), |percent| format!("{percent}%"));
            println!("接收器：{}  {}  {}", row.name, percent, row.status);
        }
    }
    if let Some(error) = &app.bluetooth().error {
        println!("蓝牙：{error}");
    } else {
        println!("蓝牙：{} 个设备", app.bluetooth().rows.len());
    }
    if app.displays().is_empty() {
        println!("显示器：无");
    } else {
        for row in app.displays() {
            println!("显示器：{}  {}", row.name, row.status);
        }
    }
    let due = report["due"].as_array().cloned().unwrap_or_default();
    if due.is_empty() {
        println!("没有到期的提醒。");
    } else {
        println!("到期提醒：");
        for device in due {
            println!(
                "  {}  {}%",
                device["name"].as_str().unwrap_or("?"),
                device["percent"]
            );
        }
        if !settings.enabled {
            println!("（提醒已关闭，实际不会发送）");
        }
    }
    Ok(())
}

fn load_values(path: &PathBuf) -> Result<JsonPreferenceValues, String> {
    JsonPreferenceValues::load(path).map_err(|error| {
        format!(
            "无法读取状态文件 {}：{error}；修复或移走该文件后重试",
            xdg::display_path(path)
        )
    })
}

/// Reads the store but drops every write. `--once` is a diagnostic: it must leave the state
/// file exactly as it found it, including the cache it uses for its rows.
struct ReadOnly(JsonPreferenceValues);

impl PreferenceValues for ReadOnly {
    fn get(&self, key: &str) -> Option<Value> {
        self.0.get(key)
    }

    fn set(&self, _: &str, _: Option<Value>) {}
}

fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}
