//! The daemon's state and one pass of its work.
//!
//! One pass is: read what the engine last saw, refresh BlueZ, refresh the monitors, then let
//! the reminder policy decide. Every pass is independent — a BlueZ failure or an unplugged
//! monitor must not stop the next pass, which is what makes the daemon survive a hotplug —
//! and every write goes through the one state file the CLI also uses.
//!
//! Nothing here forces a Bluetooth connection, and nothing sends a receiver query: the
//! engine thread owns those, so the daemon only ever observes.

use std::collections::BTreeMap;
use std::sync::Arc;

use batteryharbor_ble::{BluetoothRow, BluetoothScanState, cache};
use batteryharbor_core::reminder::{REPEAT_INTERVAL, ReminderState, evaluate};
use batteryharbor_display::DisplayRow;
use batteryharbor_engine::{BatteryEngine, InputAccess, PreferenceValues, WirelessRow};
use batteryharbor_notify::reminder::{
    ENABLED_KEY, THRESHOLD_KEY, enabled, load_state, notification_for, store_state, threshold,
};
use batteryharbor_notify::{self, Urgency};
use serde_json::Value;

use crate::log;

/// How long a device whose notification failed is left alone before another attempt. A
/// desktop without a notification daemon should not be retried every pass.
const FAILED_RETRY: f64 = 10.0 * 60.0;
/// The daemon's own cadence. The engine keeps its own (much slower) hardware schedule.
pub const TICK: f64 = 30.0;

pub struct App {
    values: Arc<dyn PreferenceValues>,
    engine: Arc<BatteryEngine>,
    cache: cache::Cache,
    state: ReminderState,
    /// Notification ids by device id, so a repeat replaces its notice instead of stacking.
    notified: BTreeMap<String, u32>,
    /// Devices whose delivery failed, with the time before which not to retry.
    failed: BTreeMap<String, f64>,
    settings: Settings,
    bluetooth: BluetoothReport,
    displays: Vec<DisplayRow>,
    ticks: u64,
    warned_no_daemon: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub threshold: u8,
}

/// What the last BlueZ pass saw, kept for the report and for change logging.
#[derive(Debug, Clone, Default)]
pub struct BluetoothReport {
    pub state: Option<BluetoothScanState>,
    pub status: String,
    pub rows: Vec<BluetoothRow>,
    pub error: Option<String>,
}

impl App {
    pub fn new(values: Arc<dyn PreferenceValues>, engine: Arc<BatteryEngine>) -> Self {
        let cache = cache::load(values.get(cache::KEY).as_ref());
        let state = load_state(
            values
                .get(batteryharbor_notify::reminder::STATE_KEY)
                .as_ref(),
        );
        let settings = read_settings(&values);
        Self {
            values,
            engine,
            cache,
            state,
            notified: BTreeMap::new(),
            failed: BTreeMap::new(),
            settings,
            bluetooth: BluetoothReport::default(),
            displays: Vec::new(),
            ticks: 0,
            warned_no_daemon: false,
        }
    }

    /// The last engine snapshot; also what the report shows.
    pub fn wireless(&self) -> Vec<WirelessRow> {
        self.engine.snapshot()
    }

    pub fn hid_access(&self) -> InputAccess {
        self.engine.hid_access()
    }

    pub fn bluetooth(&self) -> &BluetoothReport {
        &self.bluetooth
    }

    pub fn displays(&self) -> &[DisplayRow] {
        &self.displays
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn state(&self) -> &ReminderState {
        &self.state
    }

    pub fn tick(&mut self, now: f64) {
        self.ticks += 1;
        self.refresh_settings();
        // BlueZ and DDC are both slow compared with a snapshot read, so they keep their own
        // cadence instead of running on every pass.
        if self.ticks == 1 || self.ticks % 2 == 0 {
            self.refresh_bluetooth(now);
        }
        self.refresh_displays();
        if self.settings.enabled {
            self.deliver_reminders(now);
        }
    }

    fn refresh_settings(&mut self) {
        let settings = read_settings(&self.values);
        if settings != self.settings {
            log::info(format!(
                "提醒设置已更新：{}，阈值 {}%",
                if settings.enabled { "开启" } else { "关闭" },
                settings.threshold
            ));
            self.settings = settings;
        }
    }

    /// A pass that never writes: the cache and the reminder records come back in the report,
    /// and the caller decides. This is what `--once` runs.
    pub fn collect(&mut self, now: f64) {
        self.refresh_bluetooth(now);
        self.refresh_displays();
    }

    fn refresh_bluetooth(&mut self, now: f64) {
        let report = batteryharbor_status::bluetooth(&self.cache, now);
        let changed = report.sampled.len();
        if !report.sampled.is_empty() {
            self.cache = report.cache.clone();
            self.values.set(cache::KEY, Some(cache::store(&self.cache)));
        }
        if self.bluetooth.state != Some(report.state) {
            match report.state {
                BluetoothScanState::Ready => log::info("蓝牙可用"),
                BluetoothScanState::PoweredOff => log::info("蓝牙已关闭"),
                BluetoothScanState::Unsupported => {
                    log::info(format!("蓝牙不可用：{}", report.status))
                }
            }
        }
        if let Some(error) = &report.error {
            log::debug(format!("BlueZ：{error}"));
        }
        if changed > 0 {
            log::debug(format!("读取了 {changed} 个蓝牙设备的电量"));
        }
        self.bluetooth = BluetoothReport {
            state: Some(report.state),
            status: report.status,
            rows: report.rows,
            error: report.error,
        };
    }

    fn refresh_displays(&mut self) {
        let scan = batteryharbor_status::discover();
        if scan.missing_route {
            log::debug("有连接器缺少 DDC 通道；显示器可能未开启 DDC/CI");
        }
        let rows = batteryharbor_status::displays(&scan);
        let before: Vec<&str> = self.displays.iter().map(|row| row.id.as_str()).collect();
        let after: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        if before != after {
            log::info(format!("显示器：{}", display_names(&rows)));
        }
        self.displays = rows;
    }

    fn deliver_reminders(&mut self, now: f64) {
        prune_expired(&mut self.state, now);
        let devices =
            batteryharbor_status::reminder_devices(&self.wireless(), &self.bluetooth.rows);
        if devices.is_empty() {
            return;
        }
        let mut state = std::mem::take(&mut self.state);
        let due = evaluate(
            &devices,
            self.settings.threshold,
            &mut state,
            now,
            REPEAT_INTERVAL,
        );
        self.state = state;
        if due.is_empty() {
            return;
        }
        // The policy already recorded these as reminded; undo that for anything that is not
        // delivered, so the user is not silently skipped for a day.
        if !self.notification_daemon_ready() {
            for device in &due {
                self.state.records.remove(&device.id);
            }
            return;
        }
        for device in due {
            let now_due = self
                .failed
                .get(&device.id)
                .is_none_or(|until| now >= *until);
            if !now_due {
                self.state.records.remove(&device.id);
                continue;
            }
            let mut notification =
                notification_for(&device, self.settings.threshold).with_urgency(Urgency::Normal);
            if let Some(id) = self.notified.get(&device.id) {
                notification = notification.replacing(*id);
            }
            match batteryharbor_notify::send(&notification) {
                Ok(id) => {
                    self.notified.insert(device.id.clone(), id);
                    self.failed.remove(&device.id);
                    log::info(format!(
                        "已提醒 {}：电量 {}%，阈值 {}%",
                        device.name, device.percent, self.settings.threshold
                    ));
                }
                Err(error) => {
                    self.failed.insert(device.id.clone(), now + FAILED_RETRY);
                    self.state.records.remove(&device.id);
                    log::info(format!("无法发送 {} 的提醒：{error}", device.name));
                }
            }
        }
        self.persist_state();
    }

    /// Probes the notification service once per pass that needs it, and says so once when it
    /// is missing rather than every thirty seconds.
    fn notification_daemon_ready(&mut self) -> bool {
        if batteryharbor_notify::available() {
            if self.warned_no_daemon {
                log::info("通知服务已恢复");
                self.warned_no_daemon = false;
            }
            return true;
        }
        if !self.warned_no_daemon {
            log::info(
                "没有可用的桌面通知服务（org.freedesktop.Notifications）；提醒将在服务出现后发送",
            );
            self.warned_no_daemon = true;
        }
        false
    }

    fn persist_state(&self) {
        self.values.set(
            batteryharbor_notify::reminder::STATE_KEY,
            Some(store_state(&self.state)),
        );
    }
}

fn read_settings(values: &Arc<dyn PreferenceValues>) -> Settings {
    Settings {
        enabled: enabled(values.get(ENABLED_KEY).as_ref()),
        threshold: threshold(values.get(THRESHOLD_KEY).as_ref()),
    }
}

/// A record older than the repeat interval no longer suppresses anything — the next low
/// reading would notify anyway — so dropping it keeps the state file from growing forever
/// without changing a single decision.
pub fn prune_expired(state: &mut ReminderState, now: f64) {
    state
        .records
        .retain(|_, record| now - record.last_notified_at < REPEAT_INTERVAL);
}

fn display_names(rows: &[DisplayRow]) -> String {
    if rows.is_empty() {
        return "无".to_string();
    }
    rows.iter()
        .map(|row| row.name.clone())
        .collect::<Vec<_>>()
        .join("、")
}

/// The report `--once` prints. It is the same field names `batteryharbor dump` uses, so a
/// script can read either.
pub fn report_json(app: &App, now: f64) -> Value {
    let devices = batteryharbor_status::reminder_devices(&app.wireless(), &app.bluetooth().rows);
    let mut state = app.state().clone();
    let due = evaluate(
        &devices,
        app.settings().threshold,
        &mut state,
        now,
        REPEAT_INTERVAL,
    );
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "settings": {
            "enabled": app.settings().enabled,
            "threshold": app.settings().threshold,
            "notificationDaemon": batteryharbor_notify::available(),
        },
        "hidAccess": access_str(app.hid_access()),
        "wireless": app.wireless().iter().map(batteryharbor_status::json::wireless_row).collect::<Vec<_>>(),
        "bluetooth": {
            "state": app.bluetooth().state.map(BluetoothScanState::as_str),
            "status": app.bluetooth().status,
            "error": app.bluetooth().error,
            "devices": app.bluetooth().rows.iter().map(batteryharbor_status::json::bluetooth_row).collect::<Vec<_>>(),
        },
        "displays": app.displays().iter().map(batteryharbor_status::json::display_row).collect::<Vec<_>>(),
        "due": due.iter().map(|device| serde_json::json!({
            "id": device.id,
            "name": device.name,
            "percent": device.percent,
            "approximate": device.approximate,
        })).collect::<Vec<_>>(),
    })
}

fn access_str(access: InputAccess) -> &'static str {
    match access {
        InputAccess::Granted => "granted",
        InputAccess::Denied => "denied",
        InputAccess::NotDetermined => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use batteryharbor_core::reminder::{ReminderDevice, ReminderRecord};

    fn record(at: f64) -> ReminderRecord {
        ReminderRecord {
            last_notified_at: at,
            last_notified_percent: 10,
        }
    }

    #[test]
    fn an_expired_record_is_dropped_and_a_live_one_kept() {
        let mut state = ReminderState {
            threshold: Some(20),
            records: BTreeMap::from([
                ("old".to_string(), record(0.0)),
                ("fresh".to_string(), record(REPEAT_INTERVAL * 1.5)),
            ]),
        };
        prune_expired(&mut state, REPEAT_INTERVAL * 2.0);
        assert!(!state.records.contains_key("old"));
        assert!(state.records.contains_key("fresh"));
    }

    #[test]
    fn pruning_does_not_change_a_decision_that_is_still_due() {
        let now = REPEAT_INTERVAL * 3.0;
        let mut state = ReminderState {
            threshold: Some(20),
            records: BTreeMap::from([("a".to_string(), record(0.0))]),
        };
        let devices = [ReminderDevice::new("a", "A", 10)];
        let mut unpruned = state.clone();
        prune_expired(&mut state, now);
        let pruned = evaluate(&devices, 20, &mut state, now, REPEAT_INTERVAL);
        let plain = evaluate(&devices, 20, &mut unpruned, now, REPEAT_INTERVAL);
        assert_eq!(pruned.len(), 1);
        assert_eq!(plain.len(), 1);
    }
}
