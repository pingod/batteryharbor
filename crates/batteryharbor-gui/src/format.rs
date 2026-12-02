//! Wording shared by the window and the tray.
//!
//! Every string here follows the project's honesty rule: a value that was not read is shown
//! as "—", never as 0 %, and a cached reading is labelled as such. The tray tooltip and the
//! device row must say the same thing, so they both come from this module.

use batteryharbor_ble::BluetoothRow;
use batteryharbor_core::wireless::WirelessReadingAvailability;
use batteryharbor_display::DisplayRow;
use batteryharbor_engine::WirelessRow;

use crate::report::Snapshot;

/// The percentage, with `≈` when the protocol only reported a coarse step.
pub fn percent(percent: Option<u8>, approximate: bool) -> String {
    match percent {
        Some(percent) => format!("{}{percent}%", if approximate { "≈" } else { "" }),
        None => "—".to_string(),
    }
}

/// The reading state of one 2.4 GHz row, in one phrase.
pub fn wireless_state(row: &WirelessRow) -> String {
    if row.sample.is_none() {
        return if row.connected {
            "尚无读数".to_string()
        } else {
            "接收器未连接".to_string()
        };
    }
    match row.reading_availability {
        WirelessReadingAvailability::Current => "当前".to_string(),
        WirelessReadingAvailability::Cached => "上次读数".to_string(),
        WirelessReadingAvailability::Unavailable => "读数不可用".to_string(),
    }
}

/// The reading state of one Bluetooth row.
pub fn bluetooth_state(row: &BluetoothRow) -> String {
    if row.sample.is_none() {
        return if row.connected {
            "尚无读数".to_string()
        } else {
            "未连接 · 尚无读数".to_string()
        };
    }
    match row.source {
        Some("cache") => "上次读数".to_string(),
        _ if row.connected => "当前".to_string(),
        _ => "未连接 · 上次读数".to_string(),
    }
}

/// Appends " · 充电中" to a state phrase. The row's icon no longer carries the charging state
/// (it shows the device category), so the word has to.
pub fn with_charging(state: String, charging: bool) -> String {
    if charging {
        format!("{state} · 充电中")
    } else {
        state
    }
}

/// The tooltip body: every device with a reading, lowest first.
pub fn tooltip(snapshot: &Snapshot) -> String {
    let batteries = snapshot.batteries();
    if batteries.is_empty() {
        return "没有可读的电量".to_string();
    }
    batteries
        .iter()
        .map(|battery| {
            format!(
                "{}  {}{}",
                battery.name,
                percent(Some(battery.percent), battery.approximate),
                if battery.charging {
                    " · 充电中"
                } else {
                    ""
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One display's brightness and volume, as the row's secondary line.
pub fn display_controls(row: &DisplayRow) -> String {
    let brightness = row.brightness.map_or("—".to_string(), |reply| {
        format!("{:.0}%", reply.percent())
    });
    let volume = row.volume.map_or("—".to_string(), |reply| {
        format!("{:.0}%", reply.percent())
    });
    format!("亮度 {brightness} · 音量 {volume}")
}

/// The glyph for a device category. Every name here is shipped by both Adwaita and Breeze;
/// an unknown category gets the generic "other" icon rather than a missing-image box.
pub fn category_icon(category: &str) -> &'static str {
    match category {
        "Keyboard" => "input-keyboard-symbolic",
        "Mouse" => "input-mouse-symbolic",
        "Gamepad" | "Joystick" => "applications-games-symbolic",
        "Trackpad" => "input-tablet-symbolic",
        "Headset" | "Headphones" | "Audio" => "audio-headset-symbolic",
        "Speaker" => "audio-speakers-symbolic",
        "Phone" => "phone-symbolic",
        "System" => "computer-symbolic",
        "Camera" => "camera-photo-symbolic",
        "Receiver" | "Dongle" => "drive-harddisk-usb-symbolic",
        _ => "preferences-other-symbolic",
    }
}

/// The icon name for a battery level, using the standard freedesktop battery icons.
///
/// These five names (empty/caution/low/good/full, each with a `-charging` variant) are the
/// only battery icons every icon theme ships. Adwaita's `battery-level-NN-symbolic` set looks
/// finer, but a desktop using Breeze — which does not inherit Adwaita — would draw a
/// missing-image box for every row, so the coarser names win.
pub fn battery_icon(percent: Option<u8>, charging: bool) -> String {
    let Some(percent) = percent else {
        return "battery-missing-symbolic".to_string();
    };
    if charging && percent >= 100 {
        return "battery-full-charged-symbolic".to_string();
    }
    let level = match percent {
        0..=10 => "battery-empty",
        11..=25 => "battery-caution",
        26..=50 => "battery-low",
        51..=80 => "battery-good",
        _ => "battery-full",
    };
    if charging {
        format!("{level}-charging-symbolic")
    } else {
        format!("{level}-symbolic")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_level_is_a_dash_not_a_zero() {
        assert_eq!(percent(None, false), "—");
        assert_eq!(percent(Some(0), false), "0%");
    }

    #[test]
    fn an_approximate_level_is_marked() {
        assert_eq!(percent(Some(20), true), "≈20%");
    }

    #[test]
    fn icons_follow_the_level_and_charging_state() {
        assert_eq!(battery_icon(None, false), "battery-missing-symbolic");
        assert_eq!(battery_icon(Some(0), false), "battery-empty-symbolic");
        assert_eq!(battery_icon(Some(7), false), "battery-empty-symbolic");
        assert_eq!(battery_icon(Some(20), false), "battery-caution-symbolic");
        assert_eq!(battery_icon(Some(45), false), "battery-low-symbolic");
        assert_eq!(
            battery_icon(Some(45), true),
            "battery-low-charging-symbolic"
        );
        assert_eq!(battery_icon(Some(70), false), "battery-good-symbolic");
        assert_eq!(battery_icon(Some(95), false), "battery-full-symbolic");
        assert_eq!(
            battery_icon(Some(95), true),
            "battery-full-charging-symbolic"
        );
        assert_eq!(
            battery_icon(Some(100), true),
            "battery-full-charged-symbolic"
        );
    }
}
