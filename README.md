<h1 align="center">BatteryHarbor</h1>

<p align="center"><strong>Every battery, one harbor.</strong><br>
Linux 上的 2.4G 与蓝牙外设电量工具。</p>

<p align="center"><sub><a href="README.en.md">English</a> · 简体中文</sub></p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20aarch64-black?logo=linux" alt="Linux">
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT">
</p>

> **移植进行中。** 本仓库已从上游的 macOS 原生应用（Swift + SwiftUI）迁移为 Linux 版
> （Rust + GTK4）：核心、CLI、提醒守护进程、GTK4 窗口/托盘，以及 AppImage 与 AUR 包都已
> 可用。上游的 macOS 源码保留在 [`macos/`](macos/) 作为移植对照。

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
| M1 | 核心协议、HID（hidraw）、扫描引擎、CLI | 完成 |
| M2 | BLE（BlueZ）、显示器（DDC/CI）、通知、守护进程 | 完成 |
| M3 | GTK4 + libadwaita 托盘与窗口 | 完成 |
| M4 | AppImage + AUR 打包 | 完成 |

## 用法

```bash
batteryharbor devices            # 接收器与槽位电量
batteryharbor ble scan           # BlueZ 已知设备及其电量
batteryharbor display list       # 外接显示器的亮度与音量
batteryharbor display set --bus 3 --brightness 60
batteryharbor notify test        # 确认桌面会显示低电量提醒
batteryharbor doctor             # 权限、BlueZ、通知、udev 诊断
```

AirPods / Beats 是**实验性**的：macOS 靠 `system_profiler` 解析 Apple 私有广播，Linux 没有
等价物，所以 `batteryharbor apple probe` 只打印 BlueZ 看到的原始广播字节（`--json` 可保存为
夹具），不解析电量，也不把这些设备写成有读数。

## 图形界面

`batteryharbor-gui` 是窗口与托盘：

```bash
batteryharbor-gui                       # 打开窗口，同时挂一个 StatusNotifierItem 托盘
batteryharbor-gui --screenshot out.png  # 渲染一张 PNG 后退出，用于检查布局
```

窗口顶部是最低电量卡片（电量环、设备名、设备数），下面按 2.4 GHz 接收器、蓝牙、外接显示器
分区。设备行的进度条按电量着色，读不到就留空并写「尚无读数」，不画成 0%。显示器行展开后可
调亮度与音量，滑块 400 ms 合并后写入，并等待显示器回读确认。

关闭窗口只是隐藏，托盘仍在；没有托盘宿主时关闭窗口即退出。GNOME 需要安装 AppIndicator
扩展才能看到托盘图标。界面只用系统配色与字体，深色/浅色主题跟随桌面。

低电量提醒由 `batteryharbord` 负责，不依赖 GUI：

```bash
batteryharbord --once            # 看现在会不会提醒，不发送、不写状态
batteryharbord -v                # 常驻运行并打印每次轮询
```

`packaging/systemd/batteryharbord.service` 是用户级 unit（随 `graphical-session.target`
启停）；没有 systemd 用户管理器的桌面用 `packaging/autostart/batteryharbord.desktop`。

## 构建

```bash
cargo build --workspace
cargo test --workspace
```

Arch / CachyOS 可以直接用仓库里的 PKGBUILD，从 release 标签构建并安装：

```bash
cd packaging
makepkg -si
```

包里包含三个可执行文件，以及 udev 规则、systemd 用户单元、XDG autostart 入口、桌面入口和图标。

也可以只打一个 AppImage。它自带 GTK4、libadwaita 与 GLib，但**不带 glibc**：AppImage 跑在
哪个发行版上，取决于它在哪个发行版上构建。

```bash
./packaging/appimage/build.sh            # 当机构建
./packaging/appimage/build-portable.sh   # 在 Ubuntu 24.04 容器里构建，要求 docker/podman
# 产物：target/appimage/BatteryHarbor-0.1.1-x86_64.AppImage
```

Ubuntu 24.04 里构建的产物需要 glibc ≥ 2.39（Ubuntu 24.04、Fedora 40、Arch 等）；当机构建
则以本机的 glibc 为准。AppImage 里带了 GTK4、libadwaita、Adwaita 图标主题和 librsvg。

AppImage 没法自己把 udev 规则写进 `/etc`，所以第一次运行时先装规则再重新插拔接收器：

```bash
sudo ./BatteryHarbor-0.1.1-x86_64.AppImage batteryharbor setup udev
./BatteryHarbor-0.1.1-x86_64.AppImage                                 # 打开窗口
./BatteryHarbor-0.1.1-x86_64.AppImage batteryharbor doctor            # CLI 也从同一个文件进入
./BatteryHarbor-0.1.1-x86_64.AppImage batteryharbord                  # 提醒守护进程
```

AppImage 不会安装 autostart 入口；需要开机提醒的话，把 `batteryharbord` 那条写进
`~/.config/autostart/` 的 `.desktop`。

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
