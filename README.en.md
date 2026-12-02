<h1 align="center">BatteryHarbor</h1>

<p align="center"><strong>Every battery, one harbor.</strong><br>
2.4 GHz and Bluetooth peripheral battery levels, on Linux.</p>

<p align="center"><sub><a href="README.md">简体中文</a> · English</sub></p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20aarch64-black?logo=linux" alt="Linux">
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT">
</p>

> **Port in progress.** This repository is being migrated from the upstream native macOS app
> (Swift + SwiftUI) to a Linux app (Rust + GTK4). The current milestone is the **headless
> core and CLI**; the tray GUI and packaging come later. The upstream macOS sources are kept
> in [`macos/`](macos/) as a porting reference.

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
| M1 | Core protocols, HID (hidraw), scan engine, CLI | in progress |
| M2 | BLE (BlueZ), displays (DDC/CI), notifications, daemon | planned |
| M3 | GTK4 + libadwaita tray and window | planned |
| M4 | AppImage + AUR packaging | planned |

## Build

```bash
cargo build --workspace
cargo test --workspace
```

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
