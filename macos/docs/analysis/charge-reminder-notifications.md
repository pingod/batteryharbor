# 低电量系统通知可行性分析报告

- 报告对象：BatteryHarbor 0.9.1（build 29）
- 分析环境：macOS 27.2.1（26B131），Apple M4，Xcode 26 / Swift 6.4.2
- 结论：**可以做，建议做**；技术上没有架构性阻碍，P0 预估 2–3 人日
- 实现状态：P0 已实现并合并到 `main`；设置页渲染图见 [settings-notifications.png](../assets/settings-notifications.png)
- 验证方式：源码路径核对 + 本机最小 `.app` 探针实测通知注册与投递链路

## 1. 结论摘要

### 1.1 可行性判断

可以接入 macOS 右上角的系统通知。实现路径是系统自带的 **UserNotifications** 框架，使用 `UNUserNotificationCenter` 投递**本地通知**（local notification）：

- 不需要 Apple Push Notification service（APNs），不需要服务器、账号、遥测或后台常驻进程；
- 不引入任何第三方依赖，符合项目「只读、本地、诚实」三条硬约束；
- 通知只负责把用户叫回来，真正的电量数据仍然只来自本机的 HID / BLE / `system_profiler` 读取；
- 应用已经是标准 `.app` bundle，有稳定的 `CFBundleIdentifier`、AppIcon、`LSUIElement` 和可用的代码签名，这些都是通知注册的前提，当前工程全部满足。

真正的难点不在「能不能发通知」，而在**提醒策略**：现有「需要充电」只是一个统计数字，而系统通知需要一个能去重、能跨启动保持状态、能处理充电状态未知和 AirPods 多电量的设备级状态机。如果直接把「低电量数量 > 0」接到通知上，会出现每次刷新都弹、插着电还让人充电、离线旧读数误报等问题。

### 1.2 推荐的最小可用方案（P0）

1. 复用现有「充电提醒阈值」（10 / 15 / 20 / 25 / 30，默认 20%），不新增第二套阈值。
2. 在「通用设置」增加「系统通知」开关和「发送测试通知」按钮。
3. 用户首次开启开关时请求通知权限；不在启动时弹权限框。
4. 只对满足以下条件的设备提醒：
   - 设备在线；
   - 有当前读数（缓存/离线读数不算）；
   - `percent < threshold`；
   - `charging != true`（明确知道正在充电的设备不提醒；未知充电状态按「未知」处理，不武断当成未充电）；
   - `full != true`。
5. 同一台设备默认每 24 小时最多提醒一次；充满或回到 `threshold + 5` 以上后重新武装。
6. 点击通知打开 BatteryHarbor 主界面（总览页）。
7. 通知内容使用事实描述（「电量 15%，低于 20% 提醒阈值」），不使用「请立即充电」这类在充电状态未知时可能说错的指令。

### 1.3 不建议的做法

| 方案 | 不推荐原因 |
| --- | --- |
| `NSUserNotification` | macOS 11 起已废弃，新工程不应使用 |
| `osascript -e 'display notification'` / `terminal-notifier` | 通知归属变成 Script Editor / 第三方工具，而不是 BatteryHarbor；无法复用 App 图标、权限和点击回到应用；还引入外部依赖 |
| APNs 远程推送 | 需要服务器、证书、账号和网络，完全违反本地优先约束，且低电量事件本来就在本机产生 |
| 每次刷新都发通知 | 1 Hz 的 `DeviceStore.reload()` 会变成通知轰炸；必须做状态机去重 |
| Critical Alerts | 需要 Apple 特批的 `com.apple.developer.usernotifications.critical-alerts` entitlement，低电量提醒不属于该使用场景，也不应试图绕过系统勿扰模式 |

## 2. 平台能力与边界

### 2.1 macOS 的通知模型

macOS 的通知分三层：

1. **App 申请授权**：`UNUserNotificationCenter.requestAuthorization(options: [.alert, .sound])`。首次调用时系统弹出「BatteryHarbor 想给你发送通知」的授权框。
2. **系统决定呈现方式**：用户可以在「系统设置 → 通知 → BatteryHarbor」里选择横幅/提醒/无、是否声音、是否在通知中心显示、是否在锁定屏幕显示。应用不能强制横幅样式，也不能绕过「专注模式」（Focus / 勿扰）。
3. **App 投递本地通知**：通过 `UNMutableNotificationContent` + `UNNotificationRequest` 交给系统；即使 App 当前没有窗口，系统也会在右上角显示（受上面设置约束）。

对本项目来说：

- 最低支持 macOS 14，而 `UNUserNotificationCenter` 从 macOS 10.14 就有，版本不是问题；
- 应用是 `LSUIElement`（菜单栏应用、无 Dock 图标），通知仍然正常显示；App 被通知点击唤起后再按需切回 `.regular` 显示主窗口；
- 通知由系统按 App 的 bundle 身份登记，所以必须从**打包后的 `.app`** 运行。直接 `swift run` 出来的裸二进制不在 App bundle 里，`UNUserNotificationCenter.current()` 可能直接抛异常或注册失败。这一点必须在实现时用 `Bundle.main.bundleURL.pathExtension == "app"` 或只在 `AppDelegate` 路径创建通知服务来规避，不能把通知服务塞进 `DeviceStore` 的 init（现有 `--dump-json`、`--snapshot-*` 等无窗口命令都会创建 `DeviceStore`）。

### 2.2 能做什么、不能做什么

| 能力 | 结论 | 说明 |
| --- | --- | --- |
| 右上角横幅/通知中心 | ✅ 可做 | 用户授权后由系统投递 |
| 通知标题、正文、声音 | ✅ 可做 | `UNMutableNotificationContent` |
| 点击通知打开主窗口 | ✅ 可做 | `UNUserNotificationCenterDelegate.didReceive` 中调用现有 `showWindow(section:)` |
| App 在前台时也显示横幅 | ✅ 可做 | 实现 `willPresent` 并返回 `[.banner, .sound]`；否则前台时系统可能静默 |
| 通知按钮（打开/稍后提醒） | ✅ 可做 | `UNNotificationCategory` + `UNNotificationAction`，P1 |
| 绕过勿扰/专注模式 | ❌ 不可做（也不该做） | 只有 Critical Alerts 可突破，需 Apple 特批 |
| 自定义右上角样式/位置 | ❌ 不可做 | 完全由系统通知设置控制 |
| App 退出后继续监测 | ❌ 不可做 | 本地通知不能替 App 轮询设备；App 必须保持运行 |
| 定时在特定时间提醒 | ⚠️ 可做但不适用 | 低电量是事件驱动，不是日历事件；`UNCalendarNotificationTrigger` 只在已知未来时刻时才有意义 |

### 2.3 延迟由刷新周期决定

这是评估中最容易被忽略的产品事实：

- 2.4G 外设的电量由 `BatteryEngine` 按「自动更新周期」查询，可选 **30 分钟 / 1 小时 / 2 小时 / 3 小时**（默认 1 小时，见 [`ReportPolicy.defaultInterval`](../../Sources/BatteryHarborCore/Policy.swift#L4-L13)）。
- 蓝牙 BLE 电量每 **60 秒**读取一次（[`BluetoothBattery.readInterval`](../../Sources/BatteryHarborCore/BluetoothBattery.swift#L75)），AirPods 的 `system_profiler` 每 **120 秒**读取一次（[`AppleBattery.swift`](../../Sources/BatteryHarbor/AppleBattery.swift#L14-L24)）。
- `DeviceStore.reload()` 每秒执行一次，但它只是把引擎缓存重新排版，不会每秒重新查询硬件（[`DeviceStore.swift:244-267`](../../Sources/BatteryHarbor/DeviceStore.swift#L244-L267)）。

因此「低于阈值后多久收到通知」对 2.4G 设备最多等于用户选择的刷新周期。默认 1 小时对「充电提醒」可以接受；如果用户选 3 小时，提醒可能来得偏晚。建议：

- P0 在设置页帮助文字里明确「提醒不会早于下一次电量刷新」；
- P1 可做「低电快检」：当某设备已低于阈值且未充电时，只对该设备每 5–10 分钟补查一次，充满或回到安全线后停止。这只是少量 HID 查询，不会改变全局刷新周期。

## 3. 本机验证

### 3.1 当前构建的签名与身份

对现有 `build.noindex/BatteryHarbor.app` 执行 `codesign -dv --verbose=4`，关键字段：

```text
Identifier=io.github.caigg188.batteryharbor
Format=app bundle with Mach-O thin (arm64)
Authority=Apple Development: ...
Sealed Resources version=2 rules=13 files=19
```

- `Identifier` 与 `Preferences.bundleIdentifier` 一致；
- `Sealed Resources version=2` 说明 Info.plist 和资源已被签名封装，不是 linker 留下的裸签名；
- 当前构建使用 Apple Development 证书签名，满足通知注册所需的「真实 bundle 签名」前提。

发布链路中，[`package-swift.sh:135-148`](../../package-swift.sh#L135-L148) 写入完整 Info.plist（含 `CFBundleIdentifier`、`CFBundleExecutable`、`LSUIElement`），[`package-swift.sh:156-174`](../../package-swift.sh#L156-L174) 用 `codesign --force --sign ... --identifier io.github.caigg188.batteryharbor` 对整包签名。因此无论是本机 Apple Development 构建、自签名发布候选，还是将来的 Developer ID 正式包，只要保持这两步，通知链路就有合法身份。

### 3.2 最小 `.app` 探针实测

为了验证「菜单栏应用 + 本地通知」这条链路，本次分析构建了两个最小 `.app` 探针（不进入仓库）：

- **signed**：`codesign --force --sign - --identifier io.github.caigg188.bhnotifyprobe.signed`（ad-hoc 深度签名）；
- **unsigned**：只经过编译器 linker signature，没有对 bundle 做 `codesign`。

两个探针都设置 `LSUIElement = true`，在 `applicationDidFinishLaunching` 中调用 `UNUserNotificationCenter.current()`、读取 `getNotificationSettings`，并提交一条 `UNNotificationRequest`。

结果：

| 构建 | `getNotificationSettings` | `add` 请求 | `usernoted` / `usernotificationsd` 日志 |
| --- | --- | --- | --- |
| ad-hoc 深度签名 | 返回 `status=0`（`.notDetermined`），回调正常 | `add=accepted` | `Adding new request ... req:"bh.probe"` → `successfully processed by pipeline, scheduled for delivery.` |
| 未签名（linker-signed） | 回调不返回，进程挂起 | 永远不会执行 | `Entitlement 'com.apple.private.usernotifications.bundle-identifiers' required to request user notifications`；`getNotificationSettings not allowed` |

签名探针的 `usernoted` 日志（节选）：

```text
Df usernoted [com.apple.unc:UserNotifications] Adding new request, remove notifications similar to:
   <NotificationRecord app:"io.github.caigg188.bhnotifyprobe.signed" ident:... req:"bh.probe" ...>
Df usernoted [com.apple.unc:application] ... successfully processed by pipeline, scheduled for delivery.
Df usernoted [com.apple.unc:application] Delivering <NotificationRecord ...> to [ .alert .lockScreen .notificationCenter ]
```

这个实验说明：

1. **ad-hoc 深度签名足够让系统登记并接受本地通知请求**，不一定需要 Developer ID 或公证；
2. **linker-signed / 未签名 bundle 不行**，usernotificationsd 会明确拒绝；
3. 当前 BatteryHarbor 的签名规格高于探针（Apple Development），因此通知注册链路没有问题；
4. 由于探针没有请求授权（`status=0` 是 `.notDetermined`），系统日志里的 `effectiveStyle: none` 是预期行为——**这只证明投递管道可用，不证明横幅已经出现**。授权弹窗、右上角横幅和点击跳转仍需要在实现后由人工点一次「允许」验收。

### 3.3 尚未验证的内容

以下都需要真实实现后的人工验收，不能从探针结果推断：

- 首次授权弹窗在 `LSUIElement` 应用中的实际表现（是否出现在正确的前台上下文）；
- 用户选择「允许」后横幅是否按系统设置显示；
- 点击通知能否把已运行的菜单栏应用带到前台，以及应用未运行时能否冷启动并打开主界面；
- 开启「专注模式」时的实际抑制行为；
- 系统「配件电量」与 App 自己的通知是否重复（见 §5.6）。

## 4. 现有工程接入点

### 4.1 数据源与状态

| 位置 | 作用 | 对本功能的意义 |
| --- | --- | --- |
| [`DeviceStore.swift:49-53`](../../Sources/BatteryHarbor/DeviceStore.swift#L49-L53) `UIDevice.currentBatteryPercent` | 过滤掉离线、无读数、越界和过期读数 | 通知策略应直接复用它，而不是自己判断 `percent` |
| [`DeviceStore.swift:73-84`](../../Sources/BatteryHarbor/DeviceStore.swift#L73-L84) `UIDevice.isLive` | 设备是否真的在线 | 通知只对在线设备发 |
| [`DeviceStore.swift:484-487`](../../Sources/BatteryHarbor/DeviceStore.swift#L484-L487) `batteryCoverage` | 菜单栏面板的「需要充电」统计 | 现有统计不含设备身份/充电状态，不能直接拿来做通知去重 |
| [`FeatureAvailability.swift:20-38`](../../Sources/BatteryHarborCore/FeatureAvailability.swift#L20-L38) `BatteryCoverage` | `lowCount = values.filter { $0 < threshold }.count` | 只提供计数；通知需要逐设备状态 |
| [`StatusPanel.swift:227-250`](../../Sources/BatteryHarbor/StatusPanel.swift#L227-L250) `batteryStatus` | 面板右上角的「N 台需充电」 | 将来可加一个「开启通知」的轻量入口 |
| [`Preferences.swift:19`](../../Sources/BatteryHarborCore/Preferences.swift#L19)、[`68-74`](../../Sources/BatteryHarborCore/Preferences.swift#L68-L74) | 阈值持久化，默认 20，0 视为未设置 | 通知复用同一个 key，不新增阈值 |
| [`SettingsViews.swift:687-693`](../../Sources/BatteryHarbor/SettingsViews.swift#L687-L693) | 现有「充电提醒阈值」设置行 | 通知开关/测试按钮放在同一节或紧邻的新节 |

### 4.2 刷新生命周期

[`DeviceStore.init`](../../Sources/BatteryHarbor/DeviceStore.swift#L244-L267) 创建 1 秒 `Timer`，每次 `reload()` 从引擎快照重建 `displays / wireless / bluetooth` 三个数组；[`reload()`](../../Sources/BatteryHarbor/DeviceStore.swift#L269-L325) 同时刷新权限、间隔、阈值等设置。

接入通知最自然的位置有两种：

1. **在 `DeviceStore` 内持有可选的 `ChargeReminderService`**，在 `reload()` 末尾调用 `evaluate(devices: all, threshold: chargeReminderThreshold)`；
2. **在 `AppDelegate` 里用 Combine 订阅 `store.$wireless` / `store.$bluetooth`**，把设备数组和阈值交给独立的通知服务。

两种都能做。更推荐第 2 种：`DeviceStore` 目前被 `--dump-json`、`--snapshot-*` 等无窗口命令复用，把 `UserNotifications` 依赖塞进 `DeviceStore` 会让这些命令在非 App bundle 环境下崩溃。独立服务只在 `AppDelegate` 创建，可以严格保证「只在 `.app` 内初始化」。

### 4.3 应用生命周期与窗口

- [`main.swift:217-233`](../../Sources/BatteryHarbor/main.swift#L217-L233) `applicationDidFinishLaunching` 设置激活策略、启动引擎、创建菜单栏图标；
- [`main.swift:383-430`](../../Sources/BatteryHarbor/main.swift#L383-L430) `showWindow(section:)` 负责切回 `.regular` 并显示主窗口；
- [`main.swift:440-442`](../../Sources/BatteryHarbor/main.swift#L440-L442) `applicationDidBecomeActive` 已经在刷新设备与媒体键授权，可在这里顺带刷新通知授权状态（用户从系统设置返回时）。

通知服务应在 `applicationDidFinishLaunching` 最早阶段设置 `UNUserNotificationCenter.current().delegate`，早于任何可能触发通知的操作。这样即使用户点击通知冷启动 App，`didReceive` 也能收到回调。

## 5. 提醒规则设计

### 5.1 为什么不能直接复用 `batteryCoverage.lowCount`

`BatteryCoverage` 是一个纯统计结构：

```swift
lowCount = values.filter { $0 < threshold }.count
```

它没有设备 ID、没有充电状态、没有「上次是否已提醒」，所以无法回答以下问题：

- 这台设备刚才是不是已经提醒过了？
- 这台设备是插着电还是没插电？
- 用户是不是已经把电充上了？
- 是同一台设备换了名字，还是新设备？

通知需要的是一个**设备级、可持久化的低电状态机**，`BatteryCoverage` 可以继续服务菜单栏，但通知策略应单独实现。

### 5.2 判定条件

建议定义纯逻辑的 `ChargeReminderDevice`：

```swift
public struct ChargeReminderDevice: Equatable, Sendable {
    public let id: String
    public let name: String
    public let percent: Int
    public let approximate: Bool
    public let charging: Bool?       // nil = 协议没给，不能当成 false
    public let full: Bool?
    public let detail: String?        // AirPods 的 L/R/盒
}
```

判定表：

| 条件 | 处理 |
| --- | --- |
| 设备离线 / 无当前读数 | 不提醒；保留旧状态但不更新 |
| `percent >= threshold` | 不提醒；若已达到 `threshold + 5`，清除该设备的低电记录（重新武装） |
| `percent < threshold` 且 `charging == true` | 不提醒（用户已经在充电） |
| `percent < threshold` 且 `full == true` | 不提醒（状态矛盾时按「已充满」优先） |
| `percent < threshold` 且 `charging == nil` | **提醒**，但文案只陈述「电量低」，不说「请充电」；因为部分协议（Razer、Endgame、VAXEE、Nordic、标准 HID、BLE、AirPods）根本不报充电状态 |
| `percent < threshold` 且 `charging == false` | 提醒 |
| `percent == threshold` | 不提醒（与现有 `<` 口径一致） |
| 近似值（`approximate == true`） | 文案加 `≈`，如 `≈15%`；不要写精确到 1% |
| AirPods `batteryDetail` 非空 | 正文展示 `L 80% · R 75% · 盒 15%`；是否把充电盒计入低电可在 P1 做选项 |

关于「充电未知」的取舍：如果严格要求 `charging == false` 才提醒，那么大多数不报充电状态的设备永远不会收到提醒，功能对它们等于不存在。如果把所有未知都当未充电，又会出现「插着电还让充电」的误报。推荐折中：**未知也提醒，但使用事实性文案，并配合 24 小时去重**。这符合项目「不撒谎」的原则：不声称设备没在充电，只陈述读到的电量。

### 5.3 状态机与防骚扰

每台设备维护一条持久化记录：

```swift
struct ChargeReminderRecord: Codable {
    var lastNotifiedAt: Date
    var lastNotifiedPercent: Int
    var lastNotifiedTitle: String?   // 设备当时的显示名，便于更新
}
```

状态转移：

```text
无记录 ──首次低电且未充电──▶ 发通知，写记录
   ▲                              │
   │                              ├─ 仍低电、未充电：24 小时内不重复
   │                              ├─ 明确充电中：不发；充满/到安全线后清除记录
   │                              └─ 低电超过 24 小时：允许再发一次（可配置）
   │
   └──── percent ≥ threshold + 5 或 full == true ──── 清除记录，等待下一次低电
```

具体规则：

1. **首次低电**：没有记录 → 立刻发。
2. **持续低电**：同一设备 24 小时内不重复；超过 24 小时且仍未充电，允许再提醒一次（默认行为，后续可做成设置）。
3. **回血/充满**：`percent >= threshold + 5`（默认 5 个百分点迟滞）或 `full == true` 后清除记录。迟滞是为了避免 20%±1% 抖动导致反复提醒。
4. **充电中**：`charging == true` 时不发，但记录不清除；如果之后拔掉仍低电，24 小时内不重复，超过 24 小时可再提醒。这样不会因为插拔一次就重置而反复轰炸。
5. **设备离线**：不发，记录保留；重新上线仍低电时按 24 小时规则判断。
6. **删除设备**：从 `UserDefaults` 中清除该设备记录；设备 ID 是稳定身份，重命名不影响。
7. **阈值变化**：阈值调高时，新低于阈值的设备按首次低电处理；阈值调低时，已高于新阈值的记录在下次评估时清除。
8. **持久化**：记录放在 `UserDefaults`（如 `ChargeReminderRecords`），跟现有 `Preferences` 风格一致；只在状态变化时写入，不能每秒写。

### 5.4 通知内容与交互

P0 建议每台设备一条通知，使用 `threadIdentifier` 让系统把同一 App 的低电通知归组：

```text
标题：MX Master 3 电量偏低
正文：电量 15%，低于 20% 提醒阈值
声音：系统默认
threadIdentifier：batteryharbor.charge-reminder
identifier：batteryharbor.charge-reminder.<device-id>
```

- `approximate == true` → `≈15%`；
- AirPods → 正文追加 `L 80% · R 75% · 盒 15%`；
- 点击通知 → 默认 action → `showWindow(section: .overview)`；
- P1 可加「稍后提醒」按钮：点击后 1 小时再发一次，并更新记录；
- P1 可选「合并摘要」：当一次评估中多台设备同时低电时，发一条 `"3 台设备电量偏低"`，正文列出前三台，避免一次弹出多条。

为什么 P0 不直接做摘要：摘要需要处理「新设备加入/旧设备恢复」时通知内容的更新，状态机更复杂；先把单设备链路跑通并验证权限，再在 P1 做摘要更稳。

### 5.5 通知与菜单栏的关系

菜单栏面板现有的「N 台需充电」可以保留原口径（`BatteryCoverage`），也可以与通知策略统一。建议：

- 面板顶部继续显示 `BatteryCoverage.lowCount`（用户已经熟悉的统计）；
- 通知使用更严格的 `ChargeReminderPolicy`（排除充电中、设备级去重）；
- 两者数值可能偶尔不同（例如设备正在充电时，面板算「需充电」但通知不发），这是合理的：**面板是状态展示，通知是行动提醒**。如果希望完全一致，后续可以把 `BatteryCoverage` 改为基于同一策略生成，但那是另一个改动。

### 5.6 与 macOS 自带「配件电量」提醒的去重

这是一个需要实测的边界，不是可行性阻塞：

- 项目通过 `PowerSourcePublisher` 把 2.4G 设备发布到 macOS 配件电源列表（[`Preferences.swift:180-237`](../../Sources/BatteryHarborCore/Preferences.swift#L180-L237) 中的 `IOPSCreatePowerSource` / `IOPSSetPowerSourceDetails`），并设置了 `"Low Warn Level": 15`。
- 如果 macOS 会针对这些 accessory power source 自己发低电通知，那么**已经映射到系统电量列表的设备**可能在 15% 时收到「系统一条 + BatteryHarbor 一条」。
- 建议实现后用一个映射设备把电量降到 15% 以下验证：
  - 若不重复：不用处理；
  - 若重复：P1 增加「已映射到系统电量列表的设备由 macOS 提醒」开关，或通知策略跳过 `systemPublished == true` 的设备。后者会失去 20% 阈值的灵活性，因此不建议默认开启。

## 6. 设置与权限体验

### 6.1 默认值

推荐「系统通知」**默认关闭**，原因：

1. 通知权限弹窗只能在首次请求时出现一次；如果在 App 启动时弹，用户还没理解功能就可能点「不允许」，之后只能去系统设置手动打开；
2. 项目一贯克制（本地优先、无账号、无遥测），默认关闭符合「不打扰」的定位；
3. 用户主动开启时请求权限，转化率和授权率更高。

可以在菜单栏面板显示低电时附一个轻量「开启通知」入口（P1），但不要用系统弹窗做启动拦截。

### 6.2 设置页结构

建议在「通用设置」的「菜单栏面板」之后新增「充电提醒」小节：

```text
充电提醒
  充电提醒阈值        20%  [下拉]
  系统通知            [开关]
  通知权限            已允许 · 横幅  [打开系统设置]（仅 denied 时显示）
  发送测试通知        [发送]（仅在已允许时可用）
```

`HarborGeneralPage` 现在已经有 `HarborSettingsRow` / `HarborSettingsGroup` / `HarborSwitch` 等组件（[`SettingsViews.swift:680-730`](../../Sources/BatteryHarbor/SettingsViews.swift#L680-L730)），新增行的视觉成本很低，不需要新组件。

### 6.3 授权状态展示

在设置页显示四种状态，文案要诚实：

| 状态 | 显示 | 操作 |
| --- | --- | --- |
| `.notDetermined` | 尚未请求 | 打开开关时请求；或显示「开启系统通知」按钮 |
| `.denied` | 已在系统设置中被拒绝 | 显示「打开系统设置」按钮，调用 `x-apple.systempreferences:com.apple.Notifications-Settings.extension` |
| `.authorized` | 已允许 | 显示「发送测试通知」 |
| `.provisional`（如使用） | 已临时允许，仅通知中心 | 说明不弹横幅，引导去系统设置提升 |

注意：用户拒绝后，再次调用 `requestAuthorization` 不会弹窗，必须引导到系统设置。因此设置页必须有 `denied` 分支，不能只把开关弹回关闭状态。

### 6.4 点击通知后的行为

`UNUserNotificationCenterDelegate.didReceive` 中区分：

- `UNNotificationDefaultActionIdentifier`（用户点击通知本体）→ 打开主窗口总览；
- 自定义 `open` action（如果配置了「打开 BatteryHarbor」按钮）→ 同样打开；
- `UNNotificationDismissActionIdentifier` → 什么都不做。

处理时调用现有 `showWindow(section: .overview)` 即可，该函数已经会 `NSApp.setActivationPolicy(.regular)` 并 `NSApp.activate(ignoringOtherApps: true)`（[`main.swift:383-430`](../../Sources/BatteryHarbor/main.swift#L383-L430)）。如果 App 已被用户退出，点击通知会触发冷启动，`applicationDidFinishLaunching` 必须先设置好 delegate，否则响应可能丢失。

### 6.5 前台与专注模式

- 用户正在看 BatteryHarbor 主窗口时，如果不实现 `willPresent`，系统可能不会显示横幅；实现并返回 `[.banner, .sound]` 即可。
- 专注模式（勿扰）会按系统规则抑制横幅和声音，App 无法也不应绕过。设置页帮助文字应写清楚「受系统专注模式影响」。
- 锁屏时通知预览是否显示设备名，由 macOS「显示预览」设置控制；如果担心隐私，P1 可增加「通知中隐藏设备名称」选项（只显示「一台设备电量偏低」）。

## 7. 实施方案与工作量

### 7.1 文件级改动

| 文件 | 改动 | 预估 |
| --- | --- | --- |
| `Sources/BatteryHarborCore/ChargeReminder.swift`（新增） | 纯策略：设备模型、判定、状态机、阈值迟滞、24h 去重 | 120–180 行 |
| `tests/BatteryHarborTests/ChargeReminderPolicyTests.swift`（新增） | 边界/充电未知/离线/迟滞/跨启动状态/多设备测试 | 200–300 行 |
| `Sources/BatteryHarbor/ChargeReminderService.swift`（新增） | `UNUserNotificationCenter` 封装、授权、投递、delegate、测试通知、系统设置深链 | 180–260 行 |
| `Sources/BatteryHarbor/DeviceStore.swift` | 发布通知开关/权限状态；在 `reload()` 后把设备快照交给服务（或由 AppDelegate 订阅） | 30–60 行 |
| `Sources/BatteryHarborCore/Preferences.swift` | 新增 `SystemNotificationsEnabled`、`ChargeReminderRecords` 等 key | 10–20 行 |
| `Sources/BatteryHarbor/SettingsViews.swift` | 新增「充电提醒」小节、权限状态、测试按钮 | 80–120 行 |
| `Sources/BatteryHarbor/main.swift` | AppDelegate 创建服务、设置 delegate、处理点击回窗口 | 20–40 行 |
| `README.md` / `docs/` | 权限表加「通知」一行、功能说明、已知限制 | 30–60 行 |

不需要修改 `package-swift.sh` 的 Info.plist：基础本地通知不需要额外 entitlement 或 usage description。若将来使用 Time Sensitive 等能力才需要增加 entitlement，本功能不建议使用。

### 7.2 核心 API 草稿

```swift
import UserNotifications

@MainActor
final class ChargeReminderService: NSObject, UNUserNotificationCenterDelegate {
    private let center = UNUserNotificationCenter.current()
    private var lastAuthorization: UNAuthorizationStatus = .notDetermined

    func configure() {
        center.delegate = self
        center.setNotificationCategories([
            UNNotificationCategory(
                identifier: "batteryharbor.charge-reminder",
                actions: [
                    UNNotificationAction(identifier: "open", title: "打开 BatteryHarbor",
                                         options: [.foreground])
                ],
                intentIdentifiers: [],
                options: []
            )
        ])
    }

    func requestAuthorization() async -> Bool {
        do {
            return try await center.requestAuthorization(options: [.alert, .sound])
        } catch {
            return false
        }
    }

    func evaluate(devices: [ChargeReminderDevice], threshold: Int) {
        // 1. 读取并更新 ChargeReminderState
        // 2. 找出本次需要提醒的设备
        // 3. 每条设备构造 UNNotificationRequest，identifier = "batteryharbor.charge-reminder.<id>"
        // 4. center.add(request)
    }

    func sendTestNotification() {
        let content = UNMutableNotificationContent()
        content.title = "BatteryHarbor 通知测试"
        content.body = "如果你看到这条消息，说明系统通知已开启。"
        content.sound = .default
        let request = UNNotificationRequest(identifier: "batteryharbor.test",
                                            content: content, trigger: nil)
        center.add(request)
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .sound])
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        Task { @MainActor in
            if response.actionIdentifier == UNNotificationDefaultActionIdentifier
                || response.actionIdentifier == "open" {
                (NSApp.delegate as? AppDelegate)?.showWindow(section: .overview)
                NSApp.activate(ignoringOtherApps: true)
            }
            completionHandler()
        }
    }
}
```

两个 Swift 6 细节：

1. `UNUserNotificationCenterDelegate` 的方法在 Swift 6 下不要标成 `@MainActor` 的同步实现；用 `nonisolated` 方法 + `Task { @MainActor in ... }` 最稳，避免 actor 隔离编译错误。
2. `center.add(request)` 是异步的；不要在 `DeviceStore.reload()` 的 1 Hz 路径里同步等待。P0 用 completion handler 或 `Task` 投递即可。

### 7.3 测试计划

**单元测试（纯策略，不依赖 UserNotifications）**

| 用例 | 期望 |
| --- | --- |
| 19% / 阈值 20% | 提醒 |
| 20% / 阈值 20% | 不提醒（严格小于） |
| 15% 且 `charging == true` | 不提醒 |
| 15% 且 `charging == nil` | 提醒，文案不出现「请充电」 |
| 离线缓存 10% | 不提醒 |
| 同一设备连续两次 15% | 只提醒一次 |
| 15% → 24% → 15% | 第二次提醒（超过阈值+5 后重新武装） |
| 15% → `full == true` → 15% | 第二次提醒 |
| 多台设备同时低电 | 每台独立记录；P0 逐条发 |
| 设备改名 | 用新名字，不重复提醒 |
| 设备删除 | 记录被清理 |
| 近似值 15% | 文案 `≈15%` |

**人工验收（打包后的 `.app`）**

1. `./build.sh` 后用 `open build.noindex/BatteryHarbor.app` 启动，进入「通用设置」开启「系统通知」。
2. 首次应出现系统授权框；点「允许」后设置页显示「已允许」。
3. 点「发送测试通知」，右上角出现横幅/通知中心条目，包含 App 图标与名称。
4. 点击通知，主窗口打开并停在总览页。
5. 在「系统设置 → 通知 → BatteryHarbor」把样式改为「无」或关闭允许，回到 App，设置页在 `applicationDidBecomeActive` 后显示「已拒绝」并提供「打开系统设置」。
6. 打开专注模式，确认横幅被系统抑制（通知中心仍可出现，取决于系统设置）；App 不报错。
7. 用真实低电设备或临时调高阈值到 30% 验证首次提醒、24 小时不重复、充电后不再提醒。
8. 用固定证书连续构建两版，确认通知权限不丢、系统设置里没有出现 `BatteryHarbor (1)` 之类的重复条目。
9. 在 macOS 14 真机/虚拟机上重复 1–4（CI 当前只覆盖 macOS 26，最低系统仍需人工确认）。

### 7.4 工作量估算

| 范围 | 内容 | 预估 |
| --- | --- | --- |
| P0 MVP | 服务 + 策略 + 设置开关 + 测试通知 + 点击回窗口 + 单元测试 | **2–3 人日** |
| P1 体验完善 | 合并摘要、稍后提醒、24h 重复设置、低电快检、权限状态细化 | +1–1.5 人日 |
| P2 增强 | 通知中隐藏设备名、AirPods 充电盒开关、映射设备去重策略 | +1–2 人日 |
| 发版验证 | 多系统人工验收、签名/升级验证、README 更新 | +0.5–1 人日 |

P0 不包含「后台常驻服务」或「远程推送」，因此没有额外的运维成本。

## 8. 风险与开放问题

| 风险 | 概率 | 影响 | 说明与缓解 |
| --- | --- | --- | --- |
| 签名身份变化导致通知权限丢失或系统设置出现重复 App 条目 | 中 | 高 | 发布必须用固定证书（自签名或 Developer ID）；ad-hoc 仅用于开发。项目已在 [`docs/SIGNING.md`](../SIGNING.md) 记录过「签名变、授权丢」的问题，通知应沿用同一原则 |
| 刷新周期导致提醒延迟（2.4G 最长 3 小时） | 高 | 中 | 设置页说明「提醒不早于下一次刷新」；默认 1 小时；P1 做低电快检 |
| 用户拒绝通知或开启专注模式 | 中 | 中 | 设置页显示权限状态 + 深链；不能绕过 Focus，文案提前说明 |
| 与 macOS 自带配件电量提醒重复 | 中 | 低 | 用映射设备实测；必要时 P1 增加跳过 `systemPublished` 设备的开关 |
| App 未运行（用户退出或未登录启动） | 中 | 中 | 登录项默认开启；设置页提示「需保持 BatteryHarbor 运行」；不增加后台 helper |
| 充电状态未知导致「插着电也提醒」 | 高 | 低 | 只在 `charging == true` 时排除；文案用事实陈述；24h 去重；后续可补 BLE `0x2B18` |
| AirPods 充电盒最低值触发提醒 | 中 | 低 | 正文显示 L/R/盒详情；P1 可加「充电盒不参与」选项 |
| Swift 6 并发/代理回调编译问题 | 低 | 低 | `nonisolated` delegate + `Task { @MainActor }`；实现前用最小测试目标验证 |
| 通知预览泄露设备名 | 低 | 中 | 受系统「显示预览」设置控制；P2 可加隐藏设备名选项 |
| macOS 14 上 API 行为差异 | 低 | 中 | `UNUserNotificationCenter` 自 10.14 可用；仍需在 macOS 14 真机验收 |

### 开放问题（建议产品确认）

1. **默认开关**：建议默认关闭；是否接受？
2. **重复提醒**：同一设备持续低电时，24 小时重复一次是否合适？还是只提醒一次、充满前不再提醒？
3. **多设备**：P0 逐条通知可接受吗？还是第一版就要合并摘要？
4. **AirPods 充电盒**：充电盒低于阈值是否算「设备低电」？
5. **映射设备**：已经发布到系统电量列表的设备，是否允许 macOS 自己提醒、App 跳过？

以上问题都不影响技术可行性，只影响默认体验；可以在实现前定，也可以先按本报告推荐值上线再迭代。

## 9. 建议与验收标准

### 9.1 结论

**建议做，且建议作为独立的小版本功能（0.9.x / 0.10）排期。** 理由：

- 技术链路已验证：ad-hoc 深度签名的菜单栏 `.app` 能被 `usernoted` 接受并投递本地通知；当前构建的签名规格更高，满足前提。
- 没有服务器、账号、第三方依赖；完全符合本地优先约束。
- 现有代码已经有阈值设置、设备状态、刷新生命周期和主窗口唤起逻辑，接入面很小。
- 用户价值直接：设备电量低于阈值时，用户即使没看菜单栏也能收到提醒。

### 9.2 P0 验收标准（Definition of Done）

- [ ] 「通用设置 → 充电提醒」有「系统通知」开关，默认关闭。
- [ ] 首次开启时出现系统授权框；允许后开关保持开启，拒绝后显示「打开系统设置」。
- [ ] 点击「发送测试通知」能在右上角看到 Banner（或按系统设置落到通知中心），通知显示 BatteryHarbor 名称与图标。
- [ ] 真实/模拟设备低于阈值时，最多在一个刷新周期 + 5 秒内收到通知。
- [ ] 同一设备 24 小时内不重复；充电中不提醒；充满或回到阈值 + 5 以上后重新武装。
- [ ] 点击通知打开主窗口总览页；App 未运行时点击能冷启动。
- [ ] `swift test` 全部通过；新增策略测试覆盖 §7.3 的边界用例。
- [ ] 固定证书构建两次，通知权限不丢失，系统设置中没有重复条目。
- [ ] README 权限表增加「通知」一行；设置页帮助文字说明「受系统通知设置和专注模式影响」。

### 9.3 后续增强（P1/P2）

- 多设备合并摘要与「稍后提醒」按钮；
- 低电时对单设备 5–10 分钟快检；
- 通知中隐藏设备名 / 充电盒是否参与提醒；
- 与 macOS 配件电量提醒的智能去重；
- 通知历史与「最近提醒」列表（如果用户需要）。

## 10. 参考资料

### 项目内代码

- [`Sources/BatteryHarbor/DeviceStore.swift`](../../Sources/BatteryHarbor/DeviceStore.swift)
- [`Sources/BatteryHarborCore/FeatureAvailability.swift`](../../Sources/BatteryHarborCore/FeatureAvailability.swift)
- [`Sources/BatteryHarborCore/Preferences.swift`](../../Sources/BatteryHarborCore/Preferences.swift)
- [`Sources/BatteryHarbor/SettingsViews.swift`](../../Sources/BatteryHarbor/SettingsViews.swift)
- [`Sources/BatteryHarbor/main.swift`](../../Sources/BatteryHarbor/main.swift)
- [`package-swift.sh`](../../package-swift.sh)
- [`docs/SIGNING.md`](../SIGNING.md)

### Apple 文档

- [UNUserNotificationCenter](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter)
- [requestAuthorization(options:completionHandler:)](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/requestauthorization(options:completionhandler:))
- [UNNotificationSettings](https://developer.apple.com/documentation/usernotifications/unnotificationsettings)
- [Asking permission to use notifications](https://developer.apple.com/documentation/usernotifications/asking-permission-to-use-notifications)
- [Scheduling a notification locally from your app](https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app)
- [UNNotificationContent](https://developer.apple.com/documentation/usernotifications/unnotificationcontent)
- [UNNotificationCategory](https://developer.apple.com/documentation/usernotifications/unnotificationcategory)
- [在 Mac 上更改「通知」设置](https://support.apple.com/zh-cn/guide/mac-help/mh40583/mac)

### 本次验证说明

本报告中的签名与投递结论来自本机最小 `.app` 探针（ad-hoc 深度签名 vs. linker-signed 对照），探针不进入仓库；授权弹窗、横幅显示和点击跳转未在探针阶段验证，需在正式实现后按 §7.3 的人工验收清单确认。探针日志中的 `effectiveStyle: none` 是未授权状态下的预期结果，不代表实际通知会以「无样式」呈现。
