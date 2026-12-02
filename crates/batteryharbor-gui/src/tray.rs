//! The StatusNotifierItem tray, drawn by the desktop's own tray host.
//!
//! `ksni` owns a worker thread and a D-Bus name; this module only decides what the item says.
//! The tray shows the lowest reading — a tray icon is one number, and the lowest battery is
//! the one worth looking at — while the tooltip and the menu list every device.
//!
//! The menu's device entries are plain labels, not controls: the tray is a readout, and the
//! window is where a user changes anything. Clicking the item (or "打开窗口") asks the GTK
//! thread to present the window through an [`Action`], never by touching a widget here.

use std::sync::mpsc::Sender;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use ksni::{ToolTip, Tray as TrayTrait};

use crate::format;
use crate::report::{Battery, Snapshot};

/// What a tray interaction asks the GTK thread to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Present,
    Quit,
}

/// The running tray, as the GTK thread sees it. Kept in one place so the window can push
/// snapshots into it and shut it down without knowing how `ksni` is wired.
pub struct Bridge {
    handle: Handle<Tray>,
}

impl Bridge {
    /// Starts the tray, or returns `None` when the desktop has no StatusNotifier host. That is
    /// not an error: the window still works, it just has no icon to hide behind.
    pub fn start(actions: Sender<Action>) -> Option<Self> {
        match Tray::new(actions).assume_sni_available(true).spawn() {
            Ok(handle) => Some(Self { handle }),
            Err(error) => {
                eprintln!("batteryharbor: 托盘不可用：{error}");
                None
            }
        }
    }

    /// Hands a snapshot to the tray worker. `ksni` diffs properties and only emits what
    /// changed, so calling this every second is cheap.
    pub fn update(&self, snapshot: &Snapshot) {
        let snapshot = snapshot.clone();
        self.handle.update(|tray| tray.snapshot = snapshot);
    }

    pub fn shutdown(self) {
        self.handle.shutdown().wait();
    }
}

/// One device line in the tooltip/menu: `名称  45% · 充电中`.
fn battery_line(battery: &Battery) -> String {
    format!(
        "{}  {}{}",
        battery.name,
        format::percent(Some(battery.percent), battery.approximate),
        if battery.charging {
            " · 充电中"
        } else {
            ""
        }
    )
}

/// The item's mutable state: the last snapshot the window handed over.
pub struct Tray {
    pub snapshot: Snapshot,
    pub actions: Sender<Action>,
}

impl Tray {
    pub fn new(actions: Sender<Action>) -> Self {
        Self {
            snapshot: Snapshot::default(),
            actions,
        }
    }
}

impl TrayTrait for Tray {
    fn id(&self) -> String {
        "batteryharbor".to_string()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn title(&self) -> String {
        "BatteryHarbor".to_string()
    }

    /// A low battery is worth a highlight; everything else is an ordinary readout.
    fn status(&self) -> ksni::Status {
        match self.snapshot.lowest() {
            Some(battery) if battery.percent <= 20 => ksni::Status::NeedsAttention,
            _ => ksni::Status::Active,
        }
    }

    fn icon_name(&self) -> String {
        match self.snapshot.lowest() {
            Some(battery) => format::battery_icon(Some(battery.percent), battery.charging),
            None => "battery-symbolic".to_string(),
        }
    }

    fn tool_tip(&self) -> ToolTip {
        let batteries = self.snapshot.batteries();
        let title = match batteries.first() {
            Some(lowest) => format!(
                "BatteryHarbor · 最低 {}",
                format::percent(Some(lowest.percent), lowest.approximate)
            ),
            None => "BatteryHarbor".to_string(),
        };
        ToolTip {
            icon_name: self.icon_name(),
            title,
            description: format::tooltip(&self.snapshot),
            ..ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.actions.send(Action::Present);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = Vec::new();
        let batteries = self.snapshot.batteries();
        if batteries.is_empty() {
            items.push(
                StandardItem {
                    label: "没有可读的电量".to_string(),
                    enabled: false,
                    ..StandardItem::default()
                }
                .into(),
            );
        } else {
            for battery in &batteries {
                items.push(
                    StandardItem {
                        label: battery_line(battery),
                        enabled: false,
                        icon_name: format::battery_icon(Some(battery.percent), battery.charging),
                        ..StandardItem::default()
                    }
                    .into(),
                );
            }
        }
        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "打开窗口".to_string(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.actions.send(Action::Present);
                }),
                ..StandardItem::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "退出".to_string(),
                icon_name: "application-exit-symbolic".to_string(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.actions.send(Action::Quit);
                }),
                ..StandardItem::default()
            }
            .into(),
        );
        items
    }
}
