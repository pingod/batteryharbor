//! Desktop notifications over `org.freedesktop.Notifications`.
//!
//! macOS used `UNUserNotificationCenter`, which owns its own permission prompt and its own
//! queue. On Linux the notification daemon is a session-bus service that every desktop
//! environment provides, and the call is a single D-Bus method. There is no permission to
//! request: a daemon that is not running is the only failure, and that is reported as a
//! plain error the caller can log.
//!
//! Two details are deliberate. A notification carries a **replaces id**, so a device that
//! stays low updates its one notification instead of stacking new ones; and the app name is
//! fixed, so the desktop can group and let the user silence the app as a whole.

use std::collections::HashMap;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

pub mod reminder;

/// The service every desktop's notification daemon implements.
pub const SERVICE: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
pub const INTERFACE: &str = "org.freedesktop.Notifications";

/// The name desktops show, and the one the user silences.
pub const APP_NAME: &str = "BatteryHarbor";
/// Used by the desktop to find the app's icon and to group its notifications.
pub const DESKTOP_ENTRY: &str = "batteryharbor";

/// How urgent a notification is. The daemon maps these to its own presentation rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

impl Urgency {
    fn byte(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Normal => 1,
            Self::Critical => 2,
        }
    }
}

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub summary: String,
    pub body: String,
    pub urgency: Urgency,
    /// Replaces the notification with this id instead of adding another. `None` posts new.
    pub replaces: Option<u32>,
    /// Milliseconds; `None` uses the daemon's default.
    pub timeout: Option<i32>,
}

impl Notification {
    pub fn new(summary: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            body: body.into(),
            urgency: Urgency::Normal,
            replaces: None,
            timeout: None,
        }
    }

    pub fn with_urgency(mut self, urgency: Urgency) -> Self {
        self.urgency = urgency;
        self
    }

    pub fn replacing(mut self, id: u32) -> Self {
        self.replaces = Some(id);
        self
    }
}

/// The hints dictionary the spec defines for these two fields. Kept separate so the exact
/// D-Bus types are visible and testable: a `u8` urgency and a string desktop entry, not
/// integers or bytes arrays.
pub fn hints(notification: &Notification) -> HashMap<String, OwnedValue> {
    let mut hints = HashMap::new();
    if let Ok(value) = OwnedValue::try_from(Value::from(notification.urgency.byte())) {
        hints.insert("urgency".to_string(), value);
    }
    if let Ok(value) = OwnedValue::try_from(Value::from(DESKTOP_ENTRY)) {
        hints.insert("desktop-entry".to_string(), value);
    }
    hints
}

/// Why a notification was not delivered. Every variant is a session-level condition, never a
/// problem with the device that triggered it.
#[derive(Debug)]
pub enum NotifyError {
    /// No session bus (a cron job or a systemd service without a user session).
    Bus(String),
    /// No notification daemon is running, or it refused the call.
    Daemon(String),
}

impl std::fmt::Display for NotifyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bus(detail) | Self::Daemon(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for NotifyError {}

/// Posts one notification and returns the daemon's id, which the caller can use to replace
/// it later. `actions` is empty: a low-battery notice has nothing to click.
pub fn send(notification: &Notification) -> Result<u32, NotifyError> {
    let connection = Connection::session().map_err(|error| NotifyError::Bus(error.to_string()))?;
    send_on(&connection, notification)
}

pub fn send_on(connection: &Connection, notification: &Notification) -> Result<u32, NotifyError> {
    let proxy = Proxy::new(connection, SERVICE, PATH, INTERFACE)
        .map_err(|error| NotifyError::Bus(error.to_string()))?;
    let actions: Vec<&str> = Vec::new();
    let reply = proxy
        .call_method(
            "Notify",
            &(
                APP_NAME,
                notification.replaces.unwrap_or(0),
                DESKTOP_ENTRY,
                notification.summary.as_str(),
                notification.body.as_str(),
                actions,
                hints(notification),
                notification.timeout.unwrap_or(-1),
            ),
        )
        .map_err(|error| NotifyError::Daemon(error.to_string()))?;
    reply
        .body()
        .deserialize::<u32>()
        .map_err(|error| NotifyError::Daemon(error.to_string()))
}

/// Whether a notification daemon is reachable, without posting anything. `doctor` uses this
/// so a broken session is reported before a device ever runs low.
pub fn available() -> bool {
    let Ok(connection) = Connection::session() else {
        return false;
    };
    Proxy::new(&connection, SERVICE, PATH, INTERFACE)
        .is_ok_and(|proxy| proxy.call_method("GetCapabilities", &()).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_carry_the_spec_types() {
        let notification = Notification::new("t", "b").with_urgency(Urgency::Critical);
        let hints = hints(&notification);
        let urgency = hints.get("urgency").expect("urgency hint");
        assert_eq!(urgency.downcast_ref::<u8>().ok(), Some(2));
        let entry = hints.get("desktop-entry").expect("desktop entry hint");
        assert_eq!(entry.downcast_ref::<&str>().ok(), Some(DESKTOP_ENTRY));
    }

    #[test]
    fn the_three_urgencies_map_to_the_spec_bytes() {
        assert_eq!(Urgency::Low.byte(), 0);
        assert_eq!(Urgency::Normal.byte(), 1);
        assert_eq!(Urgency::Critical.byte(), 2);
    }

    #[test]
    fn replacing_keeps_the_same_summary_and_body() {
        let notification = Notification::new("键盘电量偏低", "电量 12%").replacing(42);
        assert_eq!(notification.replaces, Some(42));
        assert_eq!(notification.summary, "键盘电量偏低");
    }
}
