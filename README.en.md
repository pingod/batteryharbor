<h1 align="center">BatteryHarbor</h1>

<p align="center"><strong>Every battery, one harbor.</strong><br>
2.4 GHz and Bluetooth peripheral battery levels, on Linux.</p>

<p align="center"><sub><a href="README.md">简体中文</a> · English</sub></p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20aarch64-black?logo=linux" alt="Linux">
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT">
</p>

> **Port in progress.** This repository has been migrated from the upstream native macOS app
> (Swift + SwiftUI) to a Linux app (Rust + GTK4): the core, CLI, reminder daemon, GTK4
> window/tray, AppImage and AUR package all work. The upstream macOS sources are kept in
> [`macos/`](macos/) as a porting reference.

Three hard rules, unchanged from upstream:

- **Read-only**: query frames only — no firmware, DPI or lighting writes.
- **Local**: no account, no telemetry, no background service; nothing leaves this machine.
- **Honest**: unknown is shown as unknown; "could not read" is never rendered as
  "not charging", and code support is never claimed as tested hardware.

## What it is

BatteryHarbor reads battery levels from 2.4 GHz USB-receiver peripherals (Logitech HID++ 2.0,
Compx/ATK, Evision, Keychron, MCHOSE/QHW, Razer, ASUS, Glorious, …), with BLE peripherals and
DDC/CI external displays planned. The Linux port rewrites the core in Rust and swaps the
hardware backends for hidraw / BlueZ / i2c-dev.

## Status

| Phase | Scope | State |
|---|---|---|
| M0 | Repository re-init, Cargo workspace, device-table generator retargeted to Rust | done |
| M1 | Core protocols, HID (hidraw), scan engine, CLI | done |
| M2 | BLE (BlueZ), displays (DDC/CI), notifications, daemon | done |
| M3 | GTK4 + libadwaita tray and window | done |
| M4 | AppImage + AUR packaging | done |

## Usage

```bash
batteryharbor devices            # receiver and slot levels
batteryharbor ble scan           # BlueZ devices and their levels
batteryharbor display list       # external display brightness and volume
batteryharbor display set --bus 3 --brightness 60
batteryharbor notify test        # prove the desktop will show a reminder
batteryharbor doctor             # permissions, BlueZ, notifications, udev
```

AirPods / Beats are **experimental**: macOS decoded Apple's private advertisements through
`system_profiler`, Linux has no equivalent, so `batteryharbor apple probe` prints only the raw
advertisement bytes BlueZ holds (`--json` saves a fixture). It does not decode a level, and
these devices are never shown as having one.

## GUI

`batteryharbor-gui` is the window and tray:

```bash
batteryharbor-gui                       # open the window, with a StatusNotifierItem tray
batteryharbor-gui --screenshot out.png  # render a PNG and exit, for inspecting the layout
```

The window leads with the lowest reading — a drawn gauge, the device name and the device count —
then lists 2.4 GHz receivers, Bluetooth devices and external displays in sections. A device row's
bar is coloured by level; a device with no reading gets an empty track and the words "no reading
yet", never a bar at zero. Display rows expand into brightness and volume sliders: writes are
merged over 400 ms and confirmed by reading the monitor back.

Closing the window only hides it while the tray is present; without a tray host, closing quits.
GNOME needs the AppIndicator extension to show the tray icon. The window uses the system colours
and font and follows the desktop's light/dark preference.

Low-battery reminders come from `batteryharbord`, which needs no GUI:

```bash
batteryharbord --once            # what it would notify about now; sends nothing, writes nothing
batteryharbord -v                # run in the foreground and log each pass
```

`packaging/systemd/batteryharbord.service` is the user unit (started and stopped with
`graphical-session.target`); desktops without a systemd user manager use
`packaging/autostart/batteryharbord.desktop`.

## Build

```bash
cargo build --workspace
cargo test --workspace
```

On Arch / CachyOS, the PKGBUILD in this repository builds from the release tag and installs
everything:

```bash
cd packaging
makepkg -si
```

It installs the three binaries plus the udev rule, the systemd user unit, the XDG autostart
entry, the desktop entry and the icon.

There is also a single-file AppImage. It bundles GTK 4, libadwaita and GLib but **not glibc**:
how old a distribution it runs on is decided by the distribution it is built on.

```bash
./packaging/appimage/build.sh            # build on this host
./packaging/appimage/build-portable.sh   # build in an Ubuntu 24.04 container (needs docker/podman)
# -> target/appimage/BatteryHarbor-0.1.1-x86_64.AppImage
```

The Ubuntu 24.04 build needs glibc >= 2.39 (Ubuntu 24.04, Fedora 40, Arch, …); a host build
needs whatever glibc that host has. The AppImage carries GTK 4, libadwaita, the Adwaita icon
theme and librsvg.

The AppImage cannot write a udev rule into `/etc` by itself, so install the rule once and
replug the receiver:

```bash
sudo ./BatteryHarbor-0.1.1-x86_64.AppImage batteryharbor setup udev
./BatteryHarbor-0.1.1-x86_64.AppImage                                 # the window
./BatteryHarbor-0.1.1-x86_64.AppImage batteryharbor doctor            # the CLI, same file
./BatteryHarbor-0.1.1-x86_64.AppImage batteryharbord                  # the reminder daemon
```

It installs no autostart entry; for reminders at login, point a `.desktop` file in
`~/.config/autostart/` at `batteryharbord`.

The device table is data. After editing `data/devices/*.devices`, regenerate it and check for
drift:

```bash
./scripts/device_registry.py
./scripts/device_registry.py --check
```

## Layout

- `crates/` — Rust workspace (`batteryharbor-core` is the platform-neutral core)
- `data/devices/` — device match table (hwdb-subset syntax)
- `scripts/` — device-table generator and compatibility-doc checks
- `docs/` — protocol reference, compatibility matrix, device-table design
- `macos/` — upstream macOS implementation, read-only reference, not built here

## License and credits

MIT. The upstream project [caigg188/batteryharbor](https://github.com/caigg188/batteryharbor)
(Copyright © 2026 caigg188) — its protocol research, device table and documentation are the
foundation of this port.
