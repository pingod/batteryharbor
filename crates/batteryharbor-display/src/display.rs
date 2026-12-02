//! DRM connector discovery and the per-monitor row model.
//!
//! One connected connector is one row. Identity comes from the connector's EDID when the
//! kernel exposes it (it does on every connector with a working AUX channel), and the route
//! is the connector's `ddc` symlink when one exists. A connector with no route is still a
//! row: "there is a monitor here but DDC is not reachable" is a fact worth showing, and it is
//! exactly what a user needs to see before turning DDC/CI on in the monitor's menu.

use std::path::{Path, PathBuf};

use batteryharbor_core::ddc::{self, DisplayIdentity, EdidIdentity, Reply};

use crate::i2c::{I2cChannel, I2cError};

/// One external connector, as the kernel describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// `card1-DP-2`: stable for as long as the connector keeps its port.
    pub connector: String,
    /// The i2c adapter the connector's `ddc` symlink points at, when the driver created one.
    pub ddc_bus: Option<PathBuf>,
    /// The connector directory, kept so a diagnostic can show the raw sysfs view.
    pub sysfs: PathBuf,
    pub identity: DisplayIdentity,
    /// The kernel says a cable is present and the display is enabled.
    pub connected: bool,
}

impl Display {
    /// The identity string persisted between runs. The connector name is the one part that
    /// survives a reboot; a monitor moved to another port gets a new row, as it should.
    pub fn id(&self) -> String {
        format!("display:{}", self.connector)
    }

    /// The name to show: the EDID product name, else the connector.
    pub fn name(&self) -> String {
        self.identity
            .name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.connector.clone())
    }

    pub fn category(&self) -> &'static str {
        "Display"
    }
}

/// What a scan found, plus why it found it. A bare list would make "no monitors" and "monitors
/// whose DDC route could not be discovered" look identical.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub displays: Vec<Display>,
    /// `true` when at least one connected connector had no discoverable DDC route.
    pub missing_route: bool,
    /// `true` when `ddcutil` was consulted to fill in routes.
    pub used_ddcutil: bool,
}

/// Where sysfs lives; tests point this at a temporary tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysfsRoot {
    pub sys: PathBuf,
}

impl SysfsRoot {
    pub fn system() -> Self {
        Self {
            sys: PathBuf::from("/sys"),
        }
    }

    pub fn new(sys: impl Into<PathBuf>) -> Self {
        Self { sys: sys.into() }
    }

    fn class_dir(&self) -> PathBuf {
        self.sys.join("class/drm")
    }
}

/// Every connected external connector, ordered by name. Internal panels (`eDP-*`) are
/// skipped: they have no DDC/CI and their brightness is a backlight, not a VCP value.
pub fn scan(root: &SysfsRoot) -> Scan {
    let Ok(entries) = std::fs::read_dir(root.class_dir()) else {
        return Scan::default();
    };
    let mut connectors: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_connector_dir(path))
        .collect();
    connectors.sort();

    let mut displays = Vec::new();
    let mut missing_route = false;
    for connector in connectors {
        let Some(display) = describe(&connector) else {
            continue;
        };
        if display.connected && display.ddc_bus.is_none() {
            missing_route = true;
        }
        displays.push(display);
    }
    Scan {
        displays,
        missing_route,
        used_ddcutil: false,
    }
}

/// `card1-DP-2` is a connector; `card1`, `renderD128` and `card0-Writeback-1` are not.
fn is_connector_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some((_, port)) = name.split_once('-') else {
        return false;
    };
    // Connector names are `<TYPE>-<index>`, e.g. `DP-2`, `HDMI-A-1`, `eDP-1`.
    let Some((kind, _)) = port.split_once('-') else {
        return false;
    };
    matches!(kind, "DP" | "HDMI" | "DVI" | "VGA" | "eDP" | "LVDS")
}

fn describe(path: &Path) -> Option<Display> {
    let connector = path.file_name()?.to_str()?.to_string();
    if connector.contains("-eDP-") {
        return None;
    }
    let status = std::fs::read_to_string(path.join("status"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let connected = status == "connected";
    let identity = read_identity(path);
    if !connected && identity.name.is_none() {
        // A disconnected port with no EDID is not a monitor; it is an empty socket.
        return None;
    }
    Some(Display {
        connector,
        ddc_bus: read_ddc_bus(path),
        sysfs: path.to_path_buf(),
        identity,
        connected,
    })
}

fn read_identity(path: &Path) -> DisplayIdentity {
    let edid = std::fs::read(path.join("edid")).ok();
    let mut identity = edid
        .as_deref()
        .and_then(ddc::edid_identity)
        .map(DisplayIdentity::from)
        .unwrap_or_default();
    identity.location = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string);
    identity
}

/// The connector's `ddc` symlink, resolved to the adapter's sysfs node. The adapter's number
/// is its file name (`i2c-3` → bus 3).
fn read_ddc_bus(path: &Path) -> Option<PathBuf> {
    let link = path.join("ddc");
    let resolved = std::fs::canonicalize(&link).ok()?;
    let name = resolved.file_name()?.to_str()?;
    name.strip_prefix("i2c-")?;
    Some(PathBuf::from(format!("/dev/{name}")))
}

/// A row for one monitor, with the two controls the app knows how to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayRow {
    pub id: String,
    pub name: String,
    pub connector: String,
    pub bus: Option<String>,
    pub connected: bool,
    pub brightness: Option<Reply>,
    pub volume: Option<Reply>,
    pub brightness_error: Option<String>,
    pub volume_error: Option<String>,
    /// `Some` when the bus exists but could not be opened, with the errno reason.
    pub access_error: Option<String>,
    pub status: String,
}

impl DisplayRow {
    /// A row that could not be read because the node was refused: the CLI turns this into
    /// exit code 3.
    pub fn is_permission_denied(&self) -> bool {
        self.access_error
            .as_deref()
            .is_some_and(|error| error.contains("not-permitted"))
    }
}

/// Reads brightness and volume for every display. Read-only: no VCP set is ever sent.
pub fn read_displays(displays: &[Display]) -> Vec<DisplayRow> {
    displays
        .iter()
        .map(|display| {
            let mut row = DisplayRow {
                id: display.id(),
                name: display.name(),
                connector: display.connector.clone(),
                bus: display
                    .ddc_bus
                    .as_ref()
                    .map(|bus| bus.display().to_string()),
                connected: display.connected,
                brightness: None,
                volume: None,
                brightness_error: None,
                volume_error: None,
                access_error: None,
                status: String::new(),
            };
            if !display.connected {
                row.status = "未连接".to_string();
                return row;
            }
            let Some(bus) = &display.ddc_bus else {
                row.status =
                    "未找到可用的 DDC 通道 · NVIDIA 驱动不创建 ddc 链接，可用 ddcutil 回退"
                        .to_string();
                row.brightness_error = Some("没有 DDC 通道".to_string());
                row.volume_error = Some("没有 DDC 通道".to_string());
                return row;
            };
            let mut channel = match I2cChannel::open(&bus.display().to_string()) {
                Ok(channel) => channel,
                Err(error) => {
                    row.access_error = Some(error.to_string());
                    row.status = match &error {
                        I2cError::NotPermitted => {
                            "无权打开 i2c 总线；运行 `sudo batteryharbor setup udev` 后重新登录"
                                .to_string()
                        }
                        I2cError::Io(detail) => format!("无法打开 i2c 总线：{detail}"),
                    };
                    return row;
                }
            };
            row.brightness = channel.read_reply(ddc::BRIGHTNESS);
            row.volume = channel.read_reply(ddc::VOLUME);
            if row.brightness.is_none() {
                row.brightness_error =
                    Some("未取得有效读数 · 检查显示器 DDC/CI 后重试".to_string());
            }
            if row.volume.is_none() {
                row.volume_error = Some("未取得有效读数 · 检查显示器 DDC/CI 后重试".to_string());
            }
            row.status = if row.brightness.is_some() || row.volume.is_some() {
                "DDC 已读取".to_string()
            } else {
                "DDC 无响应 · 请开启显示器 DDC/CI，检查线缆或转接器".to_string()
            };
            row
        })
        .collect()
}

/// One decoded EDID, for the `--debug` view.
pub fn edid_of(display: &Display) -> Option<EdidIdentity> {
    let bytes = std::fs::read(display.sysfs.join("edid")).ok()?;
    ddc::edid_identity(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tree() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn connector(root: &Path, name: &str, status: &str, edid: Option<&[u8]>, bus: Option<u32>) {
        let dir = root.join("class/drm").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("status"), status).unwrap();
        if let Some(edid) = edid {
            std::fs::write(dir.join("edid"), edid).unwrap();
        }
        if let Some(bus) = bus {
            let adapter = root.join(format!("devices/i2c-{bus}"));
            std::fs::create_dir_all(&adapter).unwrap();
            symlink(&adapter, dir.join("ddc")).unwrap();
        }
    }

    fn sample_edid(name: &str) -> Vec<u8> {
        let mut data = vec![0u8; 128];
        data[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        data[8] = 0x05;
        data[9] = 0xe3;
        data[54..57].copy_from_slice(&[0, 0, 0]);
        data[57] = 0xfc;
        let mut text = name.as_bytes().to_vec();
        text.resize(13, b'\n');
        data[59..72].copy_from_slice(&text);
        let sum = data[..128]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        data[127] = 0u8.wrapping_sub(sum);
        data
    }

    #[test]
    fn a_connected_connector_with_a_ddc_link_becomes_a_row() {
        let temp = tree();
        connector(
            temp.path(),
            "card1-DP-2",
            "connected",
            Some(&sample_edid("AG273QG3R3B")),
            Some(3),
        );
        let scan = scan(&SysfsRoot::new(temp.path()));
        assert_eq!(scan.displays.len(), 1);
        assert!(!scan.missing_route);
        let display = &scan.displays[0];
        assert_eq!(display.connector, "card1-DP-2");
        assert_eq!(display.name(), "AG273QG3R3B");
        assert_eq!(display.id(), "display:card1-DP-2");
        assert_eq!(display.ddc_bus.as_deref(), Some(Path::new("/dev/i2c-3")));
    }

    #[test]
    fn a_connected_connector_without_a_ddc_link_is_reported_as_missing_a_route() {
        let temp = tree();
        connector(
            temp.path(),
            "card1-DP-3",
            "connected",
            Some(&sample_edid("Q27G2G3R4B")),
            None,
        );
        let scan = scan(&SysfsRoot::new(temp.path()));
        assert_eq!(scan.displays.len(), 1);
        assert!(scan.missing_route);
        assert_eq!(scan.displays[0].ddc_bus, None);
    }

    #[test]
    fn disconnected_empty_ports_are_not_monitors() {
        let temp = tree();
        connector(temp.path(), "card1-HDMI-A-1", "disconnected", None, None);
        connector(temp.path(), "card1-DP-1", "disconnected", None, Some(9));
        let scan = scan(&SysfsRoot::new(temp.path()));
        assert!(scan.displays.is_empty());
    }

    #[test]
    fn internal_panels_and_non_connectors_are_skipped() {
        let temp = tree();
        connector(
            temp.path(),
            "card0-eDP-1",
            "connected",
            Some(&sample_edid("Builtin")),
            None,
        );
        std::fs::create_dir_all(temp.path().join("class/drm/card0")).unwrap();
        std::fs::create_dir_all(temp.path().join("class/drm/card0-Writeback-1")).unwrap();
        std::fs::create_dir_all(temp.path().join("class/drm/renderD128")).unwrap();
        let scan = scan(&SysfsRoot::new(temp.path()));
        assert!(scan.displays.is_empty());
    }

    #[test]
    fn two_monitors_keep_their_own_routes() {
        let temp = tree();
        connector(
            temp.path(),
            "card1-DP-2",
            "connected",
            Some(&sample_edid("AG273QG3R3B")),
            Some(3),
        );
        connector(
            temp.path(),
            "card1-DP-3",
            "connected",
            Some(&sample_edid("Q27G2G3R4B")),
            Some(4),
        );
        let scan = scan(&SysfsRoot::new(temp.path()));
        assert_eq!(scan.displays.len(), 2);
        assert_eq!(
            scan.displays[0].ddc_bus.as_deref(),
            Some(Path::new("/dev/i2c-3"))
        );
        assert_eq!(
            scan.displays[1].ddc_bus.as_deref(),
            Some(Path::new("/dev/i2c-4"))
        );
    }

    #[test]
    fn a_connector_without_edid_falls_back_to_its_name() {
        let temp = tree();
        connector(temp.path(), "card1-DP-2", "connected", None, Some(3));
        let scan = scan(&SysfsRoot::new(temp.path()));
        assert_eq!(scan.displays.len(), 1);
        assert_eq!(scan.displays[0].name(), "card1-DP-2");
    }
}
