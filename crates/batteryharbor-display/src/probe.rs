//! `ddcutil` fallback for route discovery.
//!
//! The kernel's `ddc` symlink is the preferred route: it is free, instant and needs no
//! external binary. NVIDIA's proprietary driver does not create it, and some MST hubs hide
//! it, so the only way to learn "connector card1-DP-2 is on /dev/i2c-3" is to ask `ddcutil`.
//!
//! `ddcutil`'s library is GPL-2.0; its binary is a separate program, so running it keeps the
//! app MIT. It is used for discovery only — every read still goes through our own i2c code,
//! so a missing or broken `ddcutil` degrades to "no route found", never to a wrong reading.

use std::process::Command;

use crate::display::{Display, Scan};

/// Whether a `ddcutil` binary is on `PATH`.
pub fn ddcutil_available() -> bool {
    which("ddcutil")
}

/// Fills in `ddc_bus` for connected displays that have none, by parsing
/// `ddcutil detect --brief`. Existing routes are never overwritten: the kernel's answer is
/// authoritative when it exists.
pub fn detect_with_ddcutil(scan: &mut Scan) {
    let missing = scan
        .displays
        .iter()
        .filter(|display| display.connected && display.ddc_bus.is_none())
        .count();
    if missing == 0 {
        return;
    }
    let Some(routes) = run_detect() else {
        return;
    };
    let mut filled = 0;
    for display in &mut scan.displays {
        if !display.connected || display.ddc_bus.is_some() {
            continue;
        }
        if let Some(bus) = routes
            .iter()
            .find(|route| route.connector == display.connector)
            .map(|route| route.bus.clone())
        {
            display.ddc_bus = Some(bus);
            filled += 1;
        }
    }
    if filled > 0 {
        scan.missing_route = scan
            .displays
            .iter()
            .any(|display| display.connected && display.ddc_bus.is_none());
        scan.used_ddcutil = true;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Route {
    connector: String,
    bus: std::path::PathBuf,
}

/// Parses `ddcutil detect --brief` output:
///
/// ```text
/// Display 1
///    I2C bus:          /dev/i2c-3
///    DRM connector:    card1-DP-2
/// ```
///
/// Only the two lines that matter are read; a display block missing either is skipped rather
/// than guessed at.
fn run_detect() -> Option<Vec<Route>> {
    let output = Command::new("ddcutil")
        .args(["detect", "--brief"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(parse_detect(&String::from_utf8_lossy(&output.stdout)))
}

fn parse_detect(text: &str) -> Vec<Route> {
    let mut routes = Vec::new();
    let mut bus: Option<std::path::PathBuf> = None;
    let mut connector: Option<String> = None;
    let mut flush = |bus: &mut Option<std::path::PathBuf>, connector: &mut Option<String>| {
        if let (Some(bus), Some(connector)) = (bus.take(), connector.take()) {
            routes.push(Route { connector, bus });
        } else {
            *bus = None;
            *connector = None;
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("I2C bus:") {
            bus = Some(std::path::PathBuf::from(value.trim()));
        } else if let Some(value) = line.strip_prefix("DRM connector:") {
            connector = Some(value.trim().to_string());
        } else if line.starts_with("Display ") {
            flush(&mut bus, &mut connector);
        }
    }
    flush(&mut bus, &mut connector);
    routes
}

fn which(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            let candidate = dir.join(program);
            candidate.is_file()
        })
    })
}

/// A display's route, for the debug view.
pub fn route_of(display: &Display) -> Option<String> {
    display
        .ddc_bus
        .as_ref()
        .map(|bus| bus.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_output_is_parsed_into_connector_routes() {
        let text = "\
Display 1
   I2C bus:          /dev/i2c-3
   DRM connector:    card1-DP-2
   drm_connector_id: 1151
   Monitor:          AOC:AG273QG3R3B:ABC

Display 2
   I2C bus:          /dev/i2c-4
   DRM connector:    card1-DP-3
   Monitor:          AOC:Q27G2G3R4B:DEF
";
        let routes = parse_detect(text);
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].connector, "card1-DP-2");
        assert_eq!(routes[0].bus, std::path::PathBuf::from("/dev/i2c-3"));
        assert_eq!(routes[1].connector, "card1-DP-3");
        assert_eq!(routes[1].bus, std::path::PathBuf::from("/dev/i2c-4"));
    }

    #[test]
    fn an_incomplete_block_is_skipped() {
        let text = "\
Display 1
   I2C bus:          /dev/i2c-3
Display 2
   DRM connector:    card1-DP-3
";
        assert!(parse_detect(text).is_empty());
    }

    #[test]
    fn empty_output_yields_no_routes() {
        assert!(parse_detect("").is_empty());
        assert!(parse_detect("ddcutil: no displays found\n").is_empty());
    }
}
