# 设备状态显示的现状分析与优化方案

> 范围：设备「状态」这一组信息的**采集 → 建模 → 展示**全链路。
> 覆盖：在线/离线、最近更新时间、充电中/已充满、电量，以及不同协议对这些字段的兼容性差异。
> 结论先行：**需要优化**。根因不在 UI 画得不好，而在数据模型把「协议能给什么」和「UI 要显示什么」混在一起了。

---

## 一、现状：状态信息今天是怎么来的

### 1.1 三层数据模型

| 层 | 类型 | 关键字段 | 位置 |
| --- | --- | --- | --- |
| 协议解码 | `BatteryReading` | `percent: Int?`、`charging: Bool`、`full: Bool`、`approximate: Bool`、`online: Bool?` | `Sources/BatteryHarborCore/Protocols.swift:4` |
| 引擎采样 | `DeviceSample` / `WirelessRow` | 上面的字段 + `updated: Date`、`connected`、`fresh` | `BatteryEngine.swift:4`、`:20` |
| 界面渲染 | `UIDevice` | `status:String`、`percent`、`charging`、`full`、`fresh`、`connected`、`updated` | `DeviceStore.swift:7` |

### 1.2 状态文案是「字符串拼接」出来的

UI 里设备副标题**不是结构化字段**，而是由好几处各自拼字符串，再在视图里按优先级挑一个显示：

- 引擎侧：`status = "已映射到系统电量" / "上次读取 HH:mm（N 小时）" / "接收器未连接" …`，失败时还会 `status += "；" + error`（`BatteryEngine.swift:976-996`）。
- 视图侧：`DeviceOrder.offlineState()` 再看 `connected / fresh / kind` 重新算一套离线文案（`DeviceStore.swift:90`）。
- 视图侧还要靠**字符串包含判断**来决定显示什么：

  ```swift
  // DeviceViews.swift:277
  } else if !device.status.contains("上次读取") && !device.status.contains("更新于") {
      Text(device.caption)
  }
  // DeviceStore.swift:218
  assign(\.needsReadAuthorization, wireless.contains { $0.status.contains("访问被拒绝") })
  // DeviceStore.swift:276
  all.filter { $0.connected && !$0.status.contains("请检查") && !$0.status.contains("未收到") }
  ```

这是本次优化最主要的债：**任何改文案、加协议、加本地化，都会碰到一串 `contains("…")` 的隐性耦合**。

### 1.3 充电状态几乎看不见

`chargeText`（"正在充电 / 已充满 / 未充电"）完整实现于 `DeviceStore.swift:54`，但：

- **行式列表**（`HarborDeviceRow`，主窗口默认布局）**从不显示**充电状态，只有电量百分比 + 状态行。
- **卡片布局**（`HarborDeviceCard:378`）只在 `batteryDetail == nil && offline == nil` 时才把 `chargeText` 当兜底显示。
- **菜单栏面板**（`StatusPanel.updateLine`）只显示"更新时间 / 离线文案"，**没有充电状态**。
- **蓝牙设备永不显示充电**：BLE 只读 `0x2A19`（电量百分比），没有读 `0x2B18`（Battery Level Status，含 charging 位）；蓝牙行构造里 `charging` 默认 false（`BluetoothBattery.swift`），`chargeText` 又用 `percent == 100` 猜"已充满"。

### 1.4 "最近更新时间"有三套口径

| 位置 | 文案 | 依据 |
| --- | --- | --- |
| `UIDevice.caption` | "更新于 HH:mm" / "上次读取 HH:mm" | `fresh || isBluetooth` 二选一 |
| `DeviceOrder.signalAge` | "刚刚 / N 分钟 / N 小时 / N 天" | 与 `now` 的差 |
| `StatusPanel.updateLine` | "HH:mm 更新" | 仅时钟 |
| `BatteryEngine` status | "上次读取 HH:mm（N 小时）" | 又是另一套 |

同一时刻同一设备，主窗口和菜单栏能给出三种不同措辞；而且"更新于 / 上次读取 / HH:mm 更新"在中文里语义并不完全等同（当前用 `fresh` 区分，但 `fresh` 一旦因刷新周期变 false，"上次读取"会突然跳出来）。

---

## 二、根因：协议能力参差不齐，但模型假设大家都一样

`BatteryReading` 用**非可选**的 `charging: Bool = false`、`full: Bool = false` 表达充电状态，等于**默认所有协议都能给出充电信息**。实际并非如此。逐协议核对（`Protocols.swift`）：

| 协议族 | percent | charging | full | online | 备注 |
| --- | --- | --- | --- | --- | --- |
| AULA F75 | ✅（线缆模式为 nil） | ✅（线缆固定 true） | — | — | 只有"线缆中=充电"，无放电态 |
| AULA SC580 | ✅ | ✅ | ✅ | — | |
| YJX / 迅声 | ✅ | ✅ | ✅ | — | |
| QHW (MCHOSE K87) | ✅ | ✅ | ✅ | — | |
| Logitech HID++ | ✅ | ✅（1/2/4） | ✅（3） | — | 5–7 是故障态 |
| Keychron Ultra-Link | ✅ | ✅（bit7） | ✅ | — | |
| Keychron Link (QMK) | ✅ | ✅ | ✅ | — | |
| Glorious | ✅ | ✅ | ✅ | — | |
| SteelSeries | ✅ | ✅（bit7） | — | — | 5% 步长 |
| Razer | ✅ | **❌** | **❌** | — | 只解出 percent |
| Compx (ATK/Pulsar) | ✅ | ✅ | — | ✅ | 唯一带 online 的设备态查询 |
| MCHOSE | ✅ | ✅ | — | — | |
| ATK V75X | ✅ | ✅ | — | — | |
| ASUS ROG | ✅ | ✅ | — | — | |
| **Endgame Gear** | ✅ | **❌** | **❌** | — | 有状态码但没映射成 charging |
| **VAXEE** | ✅ | **❌** | **❌** | — | 5% 步长 |
| **Nordic 0x1915** | ✅ | **❌** | **❌** | — | |
| **标准 HID 电量字段** | ✅ | **❌** | **❌** | — | 只解 Battery Strength，不含状态位 |
| **蓝牙 (0x2A19)** | ✅ | **❌** | **❌** | — | 没读 0x2B18 |
| **AirPods (system_profiler)** | ✅（左右+仓） | **❌** | **❌** | — | 文本 detail |

**三条硬伤：**

1. **7 个来源完全不报充电**（Razer、Endgame、VAXEE、Nordic、标准 HID、蓝牙、AirPods）。对它们，UI 只能把 `charging=false` 当成"未充电"，这是**错误的断言而不是未知**。用户看到"未充电"会以为鼠标确实没在充，但其实只是我们没读到。
2. **`full` 的语义各家不一**：有的来自协议显式状态位（Logitech=3、QHW=2），有的是**推断**（`percent==100 && !charging`，分布在 10 处）。推断出来的 "已充满" 和协议直报的 "已充满" 被混为一谈。
3. **`online` 只有一个协议有**（Compx），其它协议"设备没开机"只能靠查询超时/错误帧间接表达，落到 UI 全靠 `status` 字符串，比如 `BatteryEngine.swift:634` 硬编码 `"设备未开机或未切到 2.4G"`。

### 2.1 由此导致的具体显示缺陷

- **"未知"被显示成"未充电/0%"**：无充电能力的协议，充电状态永远显示未充电。
- **离线设备仍按旧电量参与"需要充电"统计**：`StatusPanel.chargeCount` 用 `(percent ?? 100) < 阈值`，**不判断是否在线**。一只离线一周、缓存 15% 的鼠标，会被算进"需要充电"，提醒用户给一只可能已经没插的鼠标充电。
- **同一设备三套更新时间措辞**（见 1.4）。
- **"状态"和"最近更新"和"充电"挤在同一行**，信息优先级不清；行式布局根本没有充电这一项。
- **健康数/权限判断靠 `contains("访问被拒绝")` 等魔数**，加一条新文案就可能漏判。

---

## 三、优化目标

1. **不撒谎**：协议没给的字段，UI 显示"未知"，而不是默认成"未充电/已充满"。
2. **口径统一**：在线/离线、更新时间、充电状态在「主窗口行/卡片」「菜单栏面板」三处**用同一份结构化数据渲染**。
3. **可扩展**：以后接新协议/新状态位，只改解码器填字段，不动 UI 文案。
4. **不改变现有已实测行为**：Logitech、Compx(ATK)、Keychron 的现有正确显示保持不变。

---

## 四、方案设计

### 4.1 核心：把 `charging/full` 从 `Bool` 改成三态 `Optional`

问题本质是"能不能读到"和"读到的值"被合成一个 Bool。改成可选即为"未知= nil"：

```swift
// Protocols.swift
public struct BatteryReading {
    public var percent: Int?
    /// 充电状态：nil = 该协议/本次报文没有提供，UI 应显示"未知"，不要当未充电。
    public var charging: Bool?
    /// 已充满：nil = 未知；true 必须来自协议显式状态位，不再用 percent==100 推断。
    public var full: Bool?
    public var approximate: Bool = false
    public var online: Bool?          // 已有，推广使用：nil = 未知
    /// 本次读数是否含可展示的充电信息（派生，便于 UI 判断是否画充电图标）。
    public var hasChargeInfo: Bool { charging != nil }
}
```

- `BatteryReading.percent(level:charging:)` 这个便利构造器里的 `full: level == 100 && !charging` 推断**删掉**——`full` 只由协议显式状态位给出；`percent==100` 归 UI 自己判断"满格"。
- 各解码器改动量极小：能读状态的照旧填值（`charging: x`、`full: y`）；读不到的**什么都不填**（默认 nil），例如 Razer / Endgame / VAXEE / Nordic / 标准 HID 的返回语句直接不传这两个参数即可。

效果：7 个"无充电能力"的来源自动变成"充电未知"，不再说谎。

### 4.2 用「状态枚举」取代散落的字符串

新增一个纯函数/枚举把 (kind, connected, fresh, sample, error) 归一成结构化状态，UI 只读枚举：

```swift
// BatteryHarborCore/DeviceStatus.swift（新增）
public enum LinkState: Equatable, Sendable {
    case online            // 链路在 + 有新鲜读数
    case stale             // 链路在 + 有旧读数（超期）
    case linkOnly          // 链路在 + 从没读到过电量
    case deviceAsleep      // 接收器在，但设备没开机/没切 2.4G（协议能判定时）
    case linkDown          // 接收器/蓝牙根本没连
    case unsupported       // 识别不了协议
    case permissionDenied  // 权限缺失
}

public struct DeviceStatus: Equatable, Sendable {
    public var link: LinkState
    public var percent: Int?
    public var charge: ChargeState          // 见下
    public var lastSeen: Date?
    public var ageText: String?             // "3 分钟前" 统一口径
    public var approximate: Bool
}

public enum ChargeState: Equatable, Sendable {
    case charging, full, discharging, unknown
    static func from(charging: Bool?, full: Bool?, percent: Int?) -> ChargeState
}
```

`ChargeState.from` 规则（纯函数，好测）：

| charging | full | percent | → ChargeState |
| --- | --- | --- | --- |
| true | 任意 | 任意 | `.charging` |
| false | true | 任意 | `.full` |
| false | false | 任意 | `.discharging` |
| **nil** | **nil** | 任意 | **`.unknown`** |

引擎的 `WirelessRow.status`、`BluetoothRow.status`、`offlineState`、`caption`、`healthyCount`、`needsReadAuthorization` 全部改成**从 `DeviceStatus` 派生**，删掉所有 `status.contains(...)`。

### 4.3 「最近更新时间」统一为一个 `ageText`

保留 `updated: Date?` 作为唯一事实来源，展示统一走一个函数（已有的 `DeviceOrder.signalAge` 是好基础，挪进 Core 并补充"从未读到"）：

```
从未读到 → "尚未读取"
< 90s     → "刚刚"
< 60min   → "N 分钟前"
< 48h     → "N 小时前"
else      → "N 天前"
```

三处 UI 一律显示 "更新于 {ageText}"（在线）或 "{ageText}没有收到信号"（离线）。删掉 `StatusPanel.updateLine` 里的 "HH:mm 更新" 分支和 `caption` 的另一套措辞。

### 4.4 让「需要充电」只统计在线设备

```swift
// StatusPanel.chargeCount
store.all.filter { $0.connected && $0.fresh && ($0.percent ?? 100) < threshold }.count
```

离线设备的旧电量不再触发充电提醒。（如果想提醒"设备已经很久没出现了"，那是另一种状态——放到离线分组里用颜色表达，不混进充电统计。）

### 4.5 补齐蓝牙充电状态（可选但推荐）

BLE 外设大多数支持 `0x2B18` Battery Level Status（bit0 = Battery Present，bit1 = Wired，bit2 = Charging…）。在 `BluetoothBattery` 里，除了 `0x2A19` 再尝试读 `0x2B18`：

- 读到 → `charging`/`full` 有值；
- 没这个 characteristic → 保持 nil → UI "充电未知"。

这能一次性让蓝牙设备（大量主流键盘鼠标耳机）也能显示充电状态，且**不伪造**：不支持就诚实显示未知。

### 4.6 展示层：状态信息分级，三处一致

统一成三段式（图标色点 + 主状态 + 次要信息）：

| 槽位 | 在线 | 离线 | 位置 |
| --- | --- | --- | --- |
| 主状态（含色点） | `🔋 87% · 充电中` | `⏸ 接收器在线 · 设备已离线` | 行/卡片副标题、面板 updateLine |
| 次要信息 | `更新于 3 分钟前` | `2 小时没有收到信号 · 上次 14:05` | 第二行 / help |
| 充电（右/图标） | 充电中/已充满/未充电/**未知**（未知不画图标） | — | 行式布局新增；卡片右下 |

关键变化：**行式布局补上充电状态**（今天完全没有）；**充电未知时不显示"未充电"**，改为不显示或显示灰色"充电状态未知"。

### 4.7 分层落地顺序（每步都能单独测试、单独提交）

1. **Core 先行**：`BatteryReading` 三态化 + 删推断 `full` + 新增 `ChargeState.from` / `DeviceStatus` / `ageText`，**纯函数 + 单测**。此步不改 UI，`charging: Bool?` 用默认值让旧调用点编译通过。
2. **引擎/蓝牙归一**：`WirelessRow`、`BluetoothRow` 暴露 `DeviceStatus`，去掉 `status` 字符串拼接里对"值"的判断（只保留文案），`needsReadAuthorization`/`healthyCount` 改读枚举。
3. **UI 统一渲染**：`DeviceViews` / `StatusPanel` / `MainWindow` 三处都只读 `DeviceStatus`；行式布局补充电。
4. **充电统计修 bug**：`chargeCount` 只算在线。
5. **BLE 读 0x2B18**（独立开关，可后置）。
6. **文档/README** 同步"未知 ≠ 未充电"的口径。

---

## 五、兼容性差异如何"抹平"（这是问题的核心）

不追求"所有协议都报充电"——那不可能，Razer 的低端 dongle 确实没有状态位。方案是**把差异显式化**，而不是假装没有：

1. **能力清单进代码**：每个协议族声明自己提供哪些字段（percent/charging/full/online），生成一张能力表。测试断言"解码器返回的字段 ⊆ 声明的能力"，防止以后有人误以为某协议能报充电。
2. **UI 依能力降级**：缺 charging → 显示"充电未知"；缺 online → 用链接态+错误帧推断（现状已能区分"接收器没连/设备没开机/未识别"，保留并结构化）。
3. **标准 HID 字段扩展**：`StandardBattery` 目前只解析 Battery Strength(percent)。可进一步解析 `0x0006/0x0021`(Battery Present Status) 里的充电位、以及 Windows 常用的 `0x0085` 电池页状态字段，让"符合规范的外设"尽量都能报充电——这是覆盖面最大的一步。
4. **文档如实标注**：README 兼容表增加一列"充电状态"，把"会报/不会报/未验证"写清楚，避免用户以为所有设备都显示充电。

---

## 六、验收标准

- 单元测试：`ChargeState.from` 覆盖 nil/true/false 全组合；每个解码器"不传 charging"时 `DeviceStatus.charge == .unknown`。
- 行为不回退：Logitech（1/2/4 充电、3 满）、Compx(ATK)、Keychron 的显示与今天一致（用现有测试 + 本机实测）。
- 统计正确：离线设备不进入"需要充电"。
- 文案统一：主窗口行、主窗口卡片、菜单栏面板对同一设备给出相同的主状态与更新时间口径。
- 无 `status.contains("…")` 残留（grep 为 0）。

## 七、工作量与风险

- 改动集中在 `Protocols.swift`（每协议 1 行改动）、新增 `DeviceStatus.swift`、`DeviceStore.swift` 与三个视图文件。**引擎调度/协议字节不变，风险低**。
- 最大的行为变更点：把"未充电"改成"未知"。这是**有意的正确性修复**，但对习惯了旧显示的用户是可见变化，建议在 release note 说明。
- `Optional<Bool>` 从 Core 漏到 UI 的迁移需要一次性理干净，否则会留下 `charging ?? false` 的临时补丁——必须在第 3 步收口。

## 八、落地状态（本轮已实现）

按「充电状态是锦上添花，且只在值得说的时候显示」的决策落地了状态显示的展示层改造：

- **`BatteryReading.charging / full` 改为 `Bool?`**，新增 `ChargeState`（`charging/full/discharging/unknown`）。
- **只有「充电中 / 已充满」才显示图标**：`UIDevice.chargeIndicator` 把 `未充电` 和 `未知` 都折叠成 `nil`——未充电是常态、未知是协议没给，两者都不打扰用户。协议不报充电的设备（Razer / Endgame / VAXEE / Nordic / 标准 HID / 蓝牙 / AirPods）自然什么都不显示。
- **图标形态：绿色闪电，不用徽标、不带文字**。充电中 → 呼吸闪动（opacity 0.55→1、外发光 0.15→0.85、缩放 0.94→1.12，1.1s easeInOut 往复）；已充满 → 常亮闪电，不闪，避免一屏闪烁。
  - 主窗口：闪电在**电量进度条左边**。
  - 菜单栏面板：闪电在**电量数字左边**。
- **删掉 `full` 的 `percent==100` 推断**：`已充满` 只来自协议显式状态位。
- **修掉"离线设备误报充电"**：`chargeCount` 只统计在线设备；离线行不画闪电。
- 新增 7 项 `ChargeState` 单测，`swift test` 共 **64 项全绿**。

### 效果对比（真实渲染，非示意图）

主窗口列表（左：优化前；右：优化后）：

![列表前后对比](assets/status-compare-list.png)

菜单栏面板（左：优化前；右：优化后）：

![面板前后对比](assets/status-compare-panel.png)

逐条对照：

| 设备 | 优化前 | 优化后 |
| --- | --- | --- |
| G304（正在充电） | 无任何充电提示 | **电量条左侧绿色闪电，呼吸闪动** |
| Razer Viper（协议不报充电） | 无信息 | **不显示**（未知不打扰） |
| MCHOSE K87（已充满） | 无信息 | **绿色闪电，常亮** |
| Pulsar（未充电） | 无信息 | **不显示**（未充电是常态） |
| MX Master 3S（离线） | 仍按 42% 参与"需要充电" | 灰显、不画闪电、不计入充电统计 |

### 动态效果

闪电呼吸闪动的实际动画（充电中 · 1.1s 往复）：

![呼吸闪动](../docs/assets/bolt-breathing.gif)

放到真实面板里的效果（G304 电量数字左边）：

![面板内呼吸](../docs/assets/bolt-insitu.gif)

## 九、一句话总结

> 设备状态显示**需要优化**，但真正的病灶是「数据模型把协议能力差异压平成了 `charging=false`」，导致 7 个来源明明读不到充电状态却被显示成"未充电"，还连带出离线设备误报充电、三套更新时间、行式布局无充电等问题。修法是**把 `charging/full` 三态化 + 用结构化 `DeviceStatus` 取代字符串拼接**，让"未知"诚实地显示为未知，同时统 一三处展示口径。
