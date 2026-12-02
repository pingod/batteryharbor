<h1 align="center">BatteryHarbor</h1>

<p align="center"><strong>Every battery, one harbor.</strong><br>
Linux 上的 2.4G 与蓝牙外设电量工具。</p>

<p align="center"><sub><a href="README.en.md">English</a> · 简体中文</sub></p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20aarch64-black?logo=linux" alt="Linux">
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT">
</p>

> **移植进行中。** 本仓库正从上游的 macOS 原生应用（Swift + SwiftUI）迁移为 Linux 版
> （Rust + GTK4）。当前里程碑只包含**无界面核心与 CLI**；托盘 GUI 与打包在后续阶段。
> 上游的 macOS 源码保留在 [`macos/`](macos/) 作为移植对照。

三条硬约束，与上游一致：

- **只读**：只发查询帧，不写设备、不改 DPI、灯效或固件。
- **本地**：无账号、无遥测、无后台服务，设备状态不出这台机器。
- **诚实**：读不到就显示未知，不把「没读到」写成「未充电」；代码支持也不写成实测可用。

## 这是什么

BatteryHarbor 读取 2.4 GHz USB 接收器外设（Logitech HID++ 2.0、Compx/ATK、Evision、
Keychron、MCHOSE/QHW、Razer、ASUS、Glorious 等）的电量，并计划支持 BLE 外设与
DDC/CI 外接显示器。Linux 版用 Rust 重写核心逻辑，硬件后端换成 hidraw / BlueZ / i2c-dev。

## 当前状态

| 阶段 | 内容 | 状态 |
|---|---|---|
| M0 | 仓库重初始化、Cargo workspace、设备表生成器迁移到 Rust | 完成 |
| M1 | 核心协议、HID（hidraw）、扫描引擎、CLI | 进行中 |
| M2 | BLE（BlueZ）、显示器（DDC/CI）、通知、守护进程 | 计划中 |
| M3 | GTK4 + libadwaita 托盘与窗口 | 计划中 |
| M4 | AppImage + AUR 打包 | 计划中 |

## 构建

```bash
cargo build --workspace
cargo test --workspace
```

设备表是数据，修改 `data/devices/*.devices` 后重新生成并检查漂移：

```bash
./scripts/device_registry.py
./scripts/device_registry.py --check
```

## 目录

- `crates/` — Rust workspace（`batteryharbor-core` 为平台无关核心）
- `data/devices/` — 设备匹配表（hwdb 子集语法）
- `scripts/` — 设备表生成器与兼容性文档校验
- `docs/` — 协议参考、兼容性矩阵、设备表设计
- `macos/` — 上游 macOS 实现，只读参考，不参与构建

## 许可与致谢

MIT。上游项目 [caigg188/batteryharbor](https://github.com/caigg188/batteryharbor)
（Copyright © 2026 caigg188）的协议研究、设备表与文档是这次移植的基础。
