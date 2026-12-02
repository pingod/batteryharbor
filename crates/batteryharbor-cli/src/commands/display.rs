//! `batteryharbor display`: external monitors over DDC/CI.
//!
//! `list` discovers connectors and reads their brightness and volume; `read` reads one bus;
//! `set` writes one control and only reports success when the read-back confirms it. Every
//! read is a plain MCCS get; nothing here writes except `set`, and `set` prints the value the
//! monitor reported afterwards, never the value we asked for.

use batteryharbor_core::ddc::{self, Reply};
use batteryharbor_display::{DisplayRow, I2cChannel, I2cError, Scan, read_displays};
use serde_json::{Value, json};

use crate::error::{CliError, CliResult, ExitCode};
use crate::output::{VERSION, print_json};

/// Discovery, plus the `ddcutil` fallback when the kernel exposed no route. The fallback is
/// used only to *find* a bus; the reading still goes through our own i2c code.
pub(crate) fn discover() -> Scan {
    batteryharbor_status::discover()
}

/// Every display row, for `dump`. Read-only, like `list`.
pub(crate) fn rows() -> Vec<DisplayRow> {
    batteryharbor_status::displays(&discover())
}

pub fn list(as_json: bool, debug: bool) -> CliResult {
    let scan = discover();
    if scan.displays.is_empty() {
        if as_json {
            print_json(&json!({ "version": VERSION, "displays": [] }))?;
        } else {
            println!("没有发现外接显示器。`batteryharbor display list --debug` 可查看原始连接器。");
            if debug {
                print_connectors();
            }
        }
        return Ok(());
    }
    let rows = read_displays(&scan.displays);

    if as_json {
        print_json(&json!({
            "version": VERSION,
            "missingRoute": scan.missing_route,
            "usedDdcutil": scan.used_ddcutil,
            "displays": rows.iter().map(row_json).collect::<Vec<_>>(),
        }))?;
    } else {
        print_rows(&rows);
        if debug {
            print_debug(&scan);
        }
    }
    // A monitor we can see but cannot open is a permission problem, and a script checking
    // `display list` should be able to tell it apart from a monitor with DDC switched off.
    if rows.iter().any(DisplayRow::is_permission_denied) {
        return Err(CliError::silent(ExitCode::Permission));
    }
    Ok(())
}

pub fn read(bus: u32, as_json: bool) -> CliResult {
    let path = bus_path(bus);
    let mut channel = I2cChannel::open(&path).map_err(open_error)?;
    let brightness = channel.read_reply(ddc::BRIGHTNESS);
    let volume = channel.read_reply(ddc::VOLUME);
    let connector = connector_for_bus(bus);

    if as_json {
        print_json(&json!({
            "version": VERSION,
            "bus": path,
            "connector": connector,
            "brightness": brightness.map(reply_json),
            "volume": volume.map(reply_json),
        }))?;
    } else {
        if let Some(connector) = &connector {
            println!("{connector}");
        }
        println!("{path}");
        println!("  亮度 {}", reply_label(brightness));
        println!("  音量 {}", reply_label(volume));
    }
    if brightness.is_none() && volume.is_none() {
        return Err(CliError::failure(format!(
            "{path} 没有返回可用的 DDC/CI 读数；请开启显示器菜单中的 DDC/CI，并检查线缆或转接器"
        )));
    }
    Ok(())
}

/// One control's outcome: what was asked for, whether the monitor confirmed it, and what the
/// monitor then reported.
struct Applied {
    name: &'static str,
    label: &'static str,
    target_percent: u8,
    confirmed: bool,
    after: Option<Reply>,
}

/// Writes one or both controls, then reads back. `confirmed` is what the monitor said, not
/// what was requested: a monitor that ignores the write is reported as a failure.
pub fn set(bus: u32, brightness: Option<u8>, volume: Option<u8>, as_json: bool) -> CliResult {
    let path = bus_path(bus);
    let mut channel = I2cChannel::open(&path).map_err(open_error)?;

    let mut applied = Vec::new();
    if let Some(percent) = brightness {
        applied.push(set_one(
            &mut channel,
            ddc::BRIGHTNESS,
            percent,
            "brightness",
            "亮度",
        )?);
    }
    if let Some(percent) = volume {
        applied.push(set_one(
            &mut channel,
            ddc::VOLUME,
            percent,
            "volume",
            "音量",
        )?);
    }
    if applied.is_empty() {
        return Err(CliError::usage("请指定 --brightness 或 --volume。"));
    }

    let failed = applied.iter().any(|entry| !entry.confirmed);
    if as_json {
        let controls: serde_json::Map<String, Value> = applied
            .iter()
            .map(|entry| {
                (
                    entry.name.to_string(),
                    json!({
                        "targetPercent": entry.target_percent,
                        "confirmed": entry.confirmed,
                        "after": entry.after.map_or(Value::Null, reply_json),
                    }),
                )
            })
            .collect();
        print_json(&json!({ "version": VERSION, "bus": path, "controls": controls }))?;
    } else {
        for entry in &applied {
            if entry.confirmed {
                println!(
                    "{}已设为 {}%（显示器确认：{}）",
                    entry.label,
                    entry.target_percent,
                    reply_label(entry.after)
                );
            } else {
                println!(
                    "{}写入 {}% 未获确认（当前：{}）",
                    entry.label,
                    entry.target_percent,
                    reply_label(entry.after)
                );
            }
        }
    }
    if failed {
        return Err(CliError::failure(
            "显示器没有确认写入；值可能被显示器菜单或 OSD 锁定。",
        ));
    }
    Ok(())
}

/// One control: read the current reply (which also gives the maximum), write the scaled raw
/// value, then let the transport confirm it. `None` as the reply means the monitor did not
/// answer the read-back, which is not a confirmation.
fn set_one(
    channel: &mut I2cChannel,
    code: u8,
    percent: u8,
    name: &'static str,
    label: &'static str,
) -> CliResult<Applied> {
    let before = channel.read_reply(code).ok_or_else(|| {
        CliError::failure(format!(
            "未能读取当前{label}，无法换算或确认；请先运行 `batteryharbor display read --bus {}`",
            channel.path().trim_start_matches("/dev/i2c-")
        ))
    })?;
    let target = before.raw_for(f64::from(percent));
    let confirmed = channel.write(code, target, before);
    let after = channel.read_reply(code);
    Ok(Applied {
        name,
        label,
        target_percent: percent,
        confirmed,
        after,
    })
}

fn print_rows(rows: &[DisplayRow]) {
    let name_width = rows
        .iter()
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    let bus_width = rows
        .iter()
        .filter_map(|row| row.bus.as_deref())
        .map(str::len)
        .max()
        .unwrap_or(0);
    for row in rows {
        println!(
            "{:<name_width$}  {:<16}  {:<bus_width$}  {:>4}  {:>4}  {}",
            row.name,
            row.connector,
            row.bus.as_deref().unwrap_or("—"),
            row.brightness.map_or("—".to_string(), |reply| format!(
                "{:.0}%",
                reply.percent()
            )),
            row.volume.map_or("—".to_string(), |reply| format!(
                "{:.0}%",
                reply.percent()
            )),
            row.status,
        );
    }
}

/// The raw sysfs view when discovery found nothing, so "no monitors" can be told apart from
/// "the kernel has connectors but none of them is a monitor we understand".
fn print_connectors() {
    let class = std::path::Path::new("/sys/class/drm");
    let Ok(entries) = std::fs::read_dir(class) else {
        println!("  /sys/class/drm 不可读");
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name.starts_with("card"))
        .collect();
    names.sort();
    if names.is_empty() {
        println!("  /sys/class/drm 中没有连接器");
        return;
    }
    for name in names {
        let status = std::fs::read_to_string(class.join(&name).join("status"))
            .unwrap_or_default()
            .trim()
            .to_string();
        println!("  {name}  {status}");
    }
}

fn print_debug(scan: &Scan) {
    println!(
        "\n发现：{} 个连接器，缺失 DDC 通道：{}，使用 ddcutil：{}",
        scan.displays.len(),
        scan.missing_route,
        scan.used_ddcutil,
    );
    for display in &scan.displays {
        println!("  {}  sysfs={}", display.connector, display.sysfs.display());
        let identity = &display.identity;
        println!(
            "    edid vendor={:04x} product={:04x} serial={:?} name={:?} textSerial={:?}",
            identity.vendor.unwrap_or(0),
            identity.product.unwrap_or(0),
            identity.serial,
            identity.name,
            identity.text_serial,
        );
    }
}

/// The shared row shape, so `display list` and `dump` agree field for field.
pub(crate) fn row_json(row: &DisplayRow) -> Value {
    batteryharbor_status::json::display_row(row)
}

/// A reply as percent plus the raw values, so a script can act on either.
fn reply_json(reply: Reply) -> Value {
    batteryharbor_status::json::reply(reply)
}

fn reply_label(reply: Option<Reply>) -> String {
    reply.map_or("—".to_string(), |reply| {
        format!(
            "{:.0}% ({} / {})",
            reply.percent(),
            reply.current,
            reply.maximum
        )
    })
}

fn bus_path(bus: u32) -> String {
    format!("/dev/i2c-{bus}")
}

/// The connector a bus belongs to, for context. Absent when `ddcutil` supplied the route and
/// the scan could not confirm it, which is honest: we only claim what we found.
fn connector_for_bus(bus: u32) -> Option<String> {
    let scan = discover();
    let wanted = bus_path(bus);
    scan.displays
        .into_iter()
        .find(|display| display.ddc_bus.as_deref() == Some(std::path::Path::new(&wanted)))
        .map(|display| display.connector)
}

fn open_error(error: I2cError) -> CliError {
    match error {
        I2cError::NotPermitted => CliError::permission(
            "无权打开 i2c 总线；运行 `sudo batteryharbor setup udev` 后重新登录（或把用户加入 i2c 组）。",
        ),
        I2cError::Io(detail) => {
            if detail.contains("No such file") || detail.contains("ENOENT") {
                CliError::not_found(format!(
                    "{detail}；运行 `batteryharbor display list` 查看可用总线。"
                ))
            } else {
                CliError::failure(format!("无法打开 i2c 总线：{detail}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_number_becomes_its_device_node() {
        assert_eq!(bus_path(3), "/dev/i2c-3");
    }

    #[test]
    fn replies_are_reported_with_percent_and_raw_units() {
        let value = reply_json(Reply {
            current: 50,
            maximum: 100,
        });
        assert_eq!(value["percent"], 50.0);
        assert_eq!(value["current"], 50);
        assert_eq!(value["maximum"], 100);
    }

    #[test]
    fn a_permission_refusal_is_the_permission_exit_code() {
        let error = open_error(I2cError::NotPermitted);
        assert_eq!(error.code, ExitCode::Permission);
    }

    #[test]
    fn a_missing_node_is_not_found() {
        let error = open_error(I2cError::Io(
            "/dev/i2c-99: No such file or directory (os error 2)".into(),
        ));
        assert_eq!(error.code, ExitCode::NotFound);
    }
}
