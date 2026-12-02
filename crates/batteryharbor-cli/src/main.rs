//! `batteryharbor`: the Linux command-line front end.
//!
//! Every subcommand is read-only unless it says otherwise (`setup udev` is the only writer,
//! and `config set` writes the user's own state file). Exit codes follow one contract:
//! `0` success, `1` runtime error, `2` usage, `3` permission, `4` not found, `5` timeout.
//! `--json` works everywhere so the output can be piped into another tool.

mod commands;
mod error;
mod live;
mod output;
mod state;

use std::process::ExitCode as ProcessExit;

use clap::{Args, Parser, Subcommand};

use error::{CliError, CliResult};

#[derive(Parser)]
#[command(
    name = "batteryharbor",
    version = output::VERSION,
    about = "读取 2.4 GHz USB 接收器外设的电量（Linux 版 BatteryHarbor）",
    disable_help_subcommand = true,
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 版本与运行平台
    Version(JsonFlag),
    /// 当前接收器与槽位电量
    Devices(DevicesArgs),
    /// 设备表诊断：列出、解释、判定
    Probe {
        #[command(subcommand)]
        command: ProbeCommand,
    },
    /// 本机 HID 接口
    Hid {
        #[command(subcommand)]
        command: HidCommand,
    },
    /// 蓝牙外设（BlueZ）
    Ble {
        #[command(subcommand)]
        command: BleCommand,
    },
    /// 外接显示器（DDC/CI）
    Display {
        #[command(subcommand)]
        command: DisplayCommand,
    },
    /// Apple 设备广播探针（实验性，只采集原始字节）
    Apple {
        #[command(subcommand)]
        command: AppleCommand,
    },
    /// 读取指定接收器的电量
    Read(ReadArgs),
    /// 持续输出读数变化
    Watch(WatchArgs),
    /// 一次性快照（macOS `--dump` 的等价物）
    Dump(DumpArgs),
    /// 生成可分享的单接收器支持报告
    Support {
        #[command(subcommand)]
        command: SupportCommand,
    },
    /// 桌面通知（低电量提醒的送达测试）
    Notify {
        #[command(subcommand)]
        command: NotifyCommand,
    },
    /// 权限与依赖诊断
    Doctor(JsonFlag),
    /// 查看或修改持久化设置
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// 系统级安装步骤（需要 root）
    Setup {
        #[command(subcommand)]
        command: SetupCommand,
    },
}

#[derive(Args)]
struct JsonFlag {
    /// 以 JSON 输出
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct DevicesArgs {
    /// 以 JSON 输出
    #[arg(long)]
    json: bool,
    /// 最多等待多少秒（默认 5）
    #[arg(long, default_value_t = 5.0)]
    timeout: f64,
}

#[derive(Subcommand)]
enum ProbeCommand {
    /// 列出编译进二进制的设备表
    List {
        /// 只列某个协议（如 aulaF75）
        #[arg(long)]
        protocol: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// 打印一条记录的全部条件与来源
    Explain {
        /// 记录 id（例如 aula.f75）
        #[arg(long)]
        record: String,
    },
    /// 逐台说明本机接口命中了哪条记录
    Decide {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum HidCommand {
    /// 列出 sysfs 中的全部 HID 接口
    List {
        /// 附带报告描述符（可能很长，勿贴进公开 issue）
        #[arg(long)]
        descriptors: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BleCommand {
    /// 列出 BlueZ 已知设备及其电量
    Scan {
        /// 把本次读到的电量写入状态文件（默认只读，不改变任何状态）
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum DisplayCommand {
    /// 列出外接显示器、亮度与音量
    List {
        /// 附带 sysfs 连接器与 EDID 原始信息
        #[arg(long)]
        debug: bool,
        #[arg(long)]
        json: bool,
    },
    /// 读取一条 i2c 总线上的亮度与音量
    Read {
        /// i2c 总线号（例如 `/dev/i2c-3` 的 3）
        #[arg(long)]
        bus: u32,
        #[arg(long)]
        json: bool,
    },
    /// 设置亮度或音量，并以显示器回读确认
    Set {
        /// i2c 总线号
        #[arg(long)]
        bus: u32,
        /// 亮度百分比 0–100
        #[arg(long)]
        brightness: Option<u8>,
        /// 音量百分比 0–100
        #[arg(long)]
        volume: Option<u8>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AppleCommand {
    /// 打印 BlueZ 看到的 Apple 广播原始字节
    Probe {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum NotifyCommand {
    /// 发送一条测试通知
    Test {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
struct ReadArgs {
    /// 只读这个 VID:PID（例如 3554:fa09）
    #[arg(long)]
    vidpid: Option<String>,
    /// 只读这个槽位（Logitech 为 1–6）
    #[arg(long)]
    slot: Option<usize>,
    #[arg(long)]
    json: bool,
    /// 最多等待多少秒（默认 5）
    #[arg(long, default_value_t = 5.0)]
    timeout: f64,
}

#[derive(Args)]
struct WatchArgs {
    #[arg(long)]
    json: bool,
    /// 运行多少秒后退出；默认一直运行
    #[arg(long)]
    timeout: Option<f64>,
}

#[derive(Args)]
struct DumpArgs {
    /// 采集多少秒（默认 8，与 macOS `--dump` 一致）
    #[arg(long, default_value_t = 8.0)]
    timeout: f64,
}

#[derive(Subcommand)]
enum SupportCommand {
    /// 列出可生成报告的接收器型号
    List {
        #[arg(long)]
        json: bool,
    },
    /// 生成报告；不给槽号时只含接口元数据
    Preview {
        /// VID:PID
        vidpid: String,
        /// 槽号：Logitech 1–6，其余 0
        slot: Option<u8>,
        /// 报告本身就是 JSON；保留此开关以统一命令行
        #[arg(long)]
        json: bool,
    },
    /// 预览后确认，再写入一个新的 .json 文件（绝不覆盖）
    Export {
        /// 要写入的新文件
        path: String,
        /// VID:PID
        vidpid: String,
        /// 槽号：Logitech 1–6，其余 0
        slot: Option<u8>,
        /// 文件内容就是 JSON；保留此开关以统一命令行
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// 状态文件路径
    Path {
        #[arg(long)]
        json: bool,
    },
    /// 列出已知设置
    List {
        #[arg(long)]
        json: bool,
    },
    /// 读取一项设置
    Get {
        key: String,
        #[arg(long)]
        json: bool,
    },
    /// 写入一项设置（值按 JSON 解析，失败则存为字符串）
    Set { key: String, value: String },
    /// 移除一项设置
    Unset { key: String },
}

#[derive(Subcommand)]
enum SetupCommand {
    /// 安装 hidraw/i2c-dev 的 uaccess 规则（需要 root）
    Udev {
        /// 只打印规则，不写入
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ProcessExit {
    restore_sigpipe();
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ProcessExit::SUCCESS,
        Err(error) => {
            if !error.message.is_empty() {
                eprintln!("batteryharbor: {}", error.message);
            }
            ProcessExit::from(error.code.code() as u8)
        }
    }
}

/// Rust ignores `SIGPIPE` at startup, so `batteryharbor probe list | head` panics on the closed
/// pipe instead of ending quietly like every other Unix filter. Restoring the default makes the
/// kernel end the process on the next write, which is the behaviour a pipeline expects.
fn restore_sigpipe() {
    // SAFETY: restoring a disposition is process-wide and touches no memory.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

fn run(cli: Cli) -> CliResult {
    match cli.command {
        Command::Version(args) => commands::version::run(args.json),
        Command::Devices(args) => commands::read::devices(args.json, args.timeout),
        Command::Probe { command } => match command {
            ProbeCommand::List { protocol, json } => {
                commands::probe::list(json, protocol.as_deref())
            }
            ProbeCommand::Explain { record } => commands::probe::explain(&record),
            ProbeCommand::Decide { json } => commands::probe::decide(json),
        },
        Command::Hid { command } => match command {
            HidCommand::List { descriptors, json } => commands::hid::list(json, descriptors),
        },
        Command::Ble { command } => match command {
            BleCommand::Scan { refresh, json } => commands::ble::scan(json, refresh),
        },
        Command::Display { command } => match command {
            DisplayCommand::List { debug, json } => commands::display::list(json, debug),
            DisplayCommand::Read { bus, json } => commands::display::read(bus, json),
            DisplayCommand::Set {
                bus,
                brightness,
                volume,
                json,
            } => {
                if brightness.is_some_and(|value| value > 100)
                    || volume.is_some_and(|value| value > 100)
                {
                    return Err(CliError::usage("百分比必须在 0–100 之间。"));
                }
                commands::display::set(bus, brightness, volume, json)
            }
        },
        Command::Read(args) => {
            commands::read::read(args.vidpid.as_deref(), args.slot, args.json, args.timeout)
        }
        Command::Watch(args) => commands::read::watch(args.json, args.timeout),
        Command::Dump(args) => commands::read::dump(args.timeout),
        Command::Support { command } => match command {
            SupportCommand::List { json } => support_list(json),
            SupportCommand::Preview {
                vidpid,
                slot,
                json: _,
            } => support_preview(&vidpid, slot),
            SupportCommand::Export {
                path,
                vidpid,
                slot,
                json: _,
            } => support_export(&path, &vidpid, slot),
        },
        Command::Apple { command } => match command {
            AppleCommand::Probe { json } => commands::apple::probe(json),
        },
        Command::Notify { command } => match command {
            NotifyCommand::Test { json } => commands::notify::test(json),
        },
        Command::Doctor(args) => commands::doctor::run(args.json),
        Command::Config { command } => match command {
            ConfigCommand::Path { json } => commands::config::path(json),
            ConfigCommand::List { json } => commands::config::list(json),
            ConfigCommand::Get { key, json } => commands::config::get(&key, json),
            ConfigCommand::Set { key, value } => commands::config::set(&key, &value),
            ConfigCommand::Unset { key } => commands::config::unset(&key),
        },
        Command::Setup { command } => match command {
            SetupCommand::Udev { dry_run, json } => commands::setup::udev(dry_run, json),
        },
    }
}

fn support_list(as_json: bool) -> CliResult {
    let candidates = commands::support::candidates();
    if as_json {
        let rows: Vec<_> = candidates
            .iter()
            .map(|candidate| {
                serde_json::json!({ "vidPid": candidate.model, "count": candidate.count })
            })
            .collect();
        output::print_json(&serde_json::json!({ "devices": rows }))?;
    } else if candidates.is_empty() {
        println!("没有发现可生成报告的 USB 接收器。");
    } else {
        for candidate in &candidates {
            println!("{}  ({})", candidate.model, candidate.count);
        }
    }
    Ok(())
}

fn support_preview(vidpid: &str, slot: Option<u8>) -> CliResult {
    let report = commands::support::preview(vidpid, slot)?;
    output::print_json(&report)
}

/// The terminal is the approval surface: the exact bytes shown are the bytes written, and an
/// existing file is never replaced.
fn support_export(path: &str, vidpid: &str, slot: Option<u8>) -> CliResult {
    if !std::path::Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        return Err(CliError::usage("请指定新的 .json 文件。"));
    }
    if !isatty(libc::STDIN_FILENO) || !isatty(libc::STDOUT_FILENO) {
        return Err(CliError::usage(
            "导出需要在交互式终端查看 JSON 并确认；只查看请用 `support preview`。",
        ));
    }
    if std::path::Path::new(path).exists() {
        return Err(CliError::failure(format!(
            "{path} 已存在；导出只写新文件，不覆盖。"
        )));
    }

    let report = commands::support::preview(vidpid, slot)?;
    let text = serde_json::to_string_pretty(&report)
        .map_err(|error| CliError::failure(format!("无法序列化报告：{error}")))?;
    println!("{text}");

    // Drop anything typed before the preview finished, so a queued "yes" cannot approve it.
    // SAFETY: tcflush only acts on the terminal attached to stdin.
    if unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) } != 0 {
        return Err(CliError::failure("无法确认终端输入，未写文件。"));
    }
    eprintln!("以上是将写入的完整内容。请输入 yes 保存到 {path}；其他输入取消：");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|error| CliError::failure(format!("无法读取确认：{error}")))?;
    if answer.trim() != "yes" {
        eprintln!("已取消，未写文件。");
        return Ok(());
    }
    // `create_new` is the atomic version of "never overwrite": it fails if the file appeared
    // between the check above and this write.
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(text.as_bytes())
                .and_then(|()| file.write_all(b"\n"))
                .map_err(|error| CliError::failure(format!("写入 {path} 失败：{error}")))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(CliError::failure(format!(
                "{path} 已存在；导出只写新文件，不覆盖。"
            )));
        }
        Err(error) => {
            return Err(CliError::failure(format!(
                "无法写入 {path}：{error}；请确认目录可写。"
            )));
        }
    }
    eprintln!("已保存到 {path}，未上传。");
    Ok(())
}

fn isatty(fd: i32) -> bool {
    // SAFETY: isatty only inspects the descriptor.
    unsafe { libc::isatty(fd) == 1 }
}
