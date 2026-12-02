//! The live sysfs source and the headless engines the CLI drives.
//!
//! The engine is platform-neutral; this module is the only place that turns
//! `batteryharbor_hid::enumerate` into [`ReceiverEndpoint`]s. Every command that reads a
//! receiver goes through here, so `devices`, `read`, `watch`, `dump` and `support preview`
//! all observe the same scheduler.
//!
//! The CLI never writes the user's state file while reading: the engine caches samples by
//! calling `set`, and a diagnostic run must not modify what the GUI will later show. The
//! store is opened for reads and its writes are dropped.

use std::sync::Arc;

use batteryharbor_engine::{
    BatteryEngine, JsonPreferenceValues, MemoryPreferenceValues, NoopSink, PreferenceValues,
    ReceiverClock, ReceiverEndpoint, ReceiverPreferences, ReceiverSource,
};
use batteryharbor_hid::SysfsRoot;
use batteryharbor_hid::sysfs::{HidDevice, enumerate};
use serde_json::Value;

use crate::error::{CliError, CliResult, ExitCode};
use crate::state;

/// Every USB HID interface on this machine, as engine endpoints.
pub fn source() -> ReceiverSource {
    endpoints_source(enumerate(&SysfsRoot::system()))
}

/// A source over a fixed interface list, for `support preview`'s verified-endpoint scope.
///
/// Linux has no Input Monitoring grant to report: the honest equivalent is whether the
/// hidraw nodes can actually be opened, which is what the access seam says here.
pub fn endpoints_source(devices: Vec<HidDevice>) -> ReceiverSource {
    let access = access_state(&devices);
    let endpoints: Vec<ReceiverEndpoint> = devices
        .into_iter()
        .filter(|device| device.info.is_usb())
        .map(|device| {
            let generation = u64::from(device.generation);
            ReceiverEndpoint::new(device.info.clone(), move || Box::new(device.open()))
                .with_generation(Some(generation))
        })
        .collect();
    ReceiverSource::new(move || endpoints.clone(), move || access)
}

/// Whether this user can open the USB interfaces. "denied" only when an open was actually
/// refused, so a report never claims a permission problem it did not observe.
pub fn access_state(devices: &[HidDevice]) -> batteryharbor_engine::InputAccess {
    let mut denied = false;
    for device in devices.iter().filter(|device| device.info.is_usb()) {
        match check_open(device) {
            Ok(()) => {}
            Err(error) if error.code == ExitCode::Permission => denied = true,
            Err(_) => return batteryharbor_engine::InputAccess::NotDetermined,
        }
    }
    if denied {
        batteryharbor_engine::InputAccess::Denied
    } else {
        batteryharbor_engine::InputAccess::Granted
    }
}

/// A one-shot engine over the live machine. It publishes nowhere: Linux has no power-source
/// list to write to, and a CLI run must not touch the user's session.
pub fn engine() -> CliResult<Arc<BatteryEngine>> {
    Ok(Arc::new(BatteryEngine::new(
        source(),
        read_only_preferences()?,
        Arc::new(NoopSink),
        ReceiverClock::system(),
        false,
    )))
}

/// The persisted store, readable but never written. Mapping flags and cached readings are
/// what `devices` reports, so reading them matters; rewriting them from a diagnostic does not.
pub fn read_only_preferences() -> CliResult<ReceiverPreferences> {
    let path = state::state_path()?;
    let values = JsonPreferenceValues::load(&path).map_err(|error| {
        CliError::failure(format!(
            "无法读取状态文件 {}：{error}；修复或移走该文件后重试",
            path.display()
        ))
    })?;
    Ok(ReceiverPreferences::new(Arc::new(ReadOnly(values))))
}

/// A support probe must not inherit live preferences: its slot sweep is isolated.
pub fn discarded_preferences() -> ReceiverPreferences {
    ReceiverPreferences::new(Arc::new(MemoryPreferenceValues::new()))
}

struct ReadOnly(JsonPreferenceValues);

impl PreferenceValues for ReadOnly {
    fn get(&self, key: &str) -> Option<Value> {
        self.0.get(key)
    }

    fn set(&self, _: &str, _: Option<Value>) {}
}

/// Opens a node exactly as the transport will, without sending anything. This is the only
/// honest access test on Linux, and it is what decides the CLI's permission exit code.
pub fn check_open(device: &HidDevice) -> CliResult {
    use std::os::unix::fs::OpenOptionsExt;
    let path = device.node.as_path();
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map(drop)
        .map_err(|error| match error.raw_os_error() {
            Some(libc::EACCES) | Some(libc::EPERM) => CliError::new(
                ExitCode::Permission,
                format!(
                    "无权打开 {}；运行 `sudo batteryharbor setup udev` 后重新插拔接收器",
                    path.display()
                ),
            ),
            _ => CliError::failure(format!("无法打开 {}：{error}", path.display())),
        })
}

/// Opens every endpoint, reporting the first failure. Used before a scoped read so the exit
/// code says "permission" instead of a device that merely reported no level.
pub fn check_open_all(devices: &[HidDevice]) -> CliResult {
    devices.iter().try_for_each(check_open)
}
