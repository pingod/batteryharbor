# 设备表（`Devices/*.devices`）

> 状态：**已实施**。识别逻辑是数据，编译进二进制；解码仍是 Swift。

## 为什么是数据

历史提交显示改动主体在「登记」不在「解码」：加 VGN S99 支持时协议代码只改了 13 行、匹配表改了 50 行。所以把登记做成表，解码继续写代码。

数据形态单条**更长**（QHW 的 16 行 Swift ↔ 约 30 行配置），收益不在行数，而在：

- **单一登记点**：加型号 = 加一条记录，不用改引擎。
- **漏改不再是静默失败**：`ReceiverKind` 的两处 dispatch 已无 `default`，新增协议 case 直接编译失败；表里的键名、歧义、协议名拼错在生成期或编译期报错。
- **可解释**：`--probe decide` 能说清每台设备命中了哪条、被哪条拒了、缺哪个条件。

## 为什么不做解码 DSL

调研结论：19 个协议里 13 个的**帧布局**可纯数据描述，但端到端零代码 0/19——校验和、序号回显、多步会话、跨接口、特性协商都无法用数据表达。自研解释器的固定成本（schema ~60 行 + 解释器 120–180 行 + 校验 ~50 行 + 测试 ~100 行 ≈ 330–390 行）大于它替代的解码代码（~377 行），净增约 24%。**只在登记层用数据，解码层不动。**

同样的理由否决了外部 JSON 运行期加载：libinput 的文档自己写着「一个解析错误会**禁用全部** device quirks」——把编译期错误换成运行期静默，与我们要解决的问题方向相反。

## 流水线

```
Devices/*.devices  ──scripts/device_registry.py──▶  DeviceRegistry.generated.swift
                                                      （类型化常量，随仓库提交）
                                                              │
                                            运行期只读常量，零文件 I/O
```

生成物入库、CI 校验不漂移（`--check` + `git diff --exit-code`）。不用 SwiftPM build plugin：构建链零新增故障面，而「协议名拼错 = 编译错误」这个保证仍然成立（生成物引用 `ReceiverKind` 的 case）。

## 匹配语义

每条记录的 `Match*` 键之间是 **AND**，同一个键的逗号列表是 **OR**。

优先级由**特异度**决定，不写魔法数字：

```
特异度 = 声明的匹配键数 + 2×ReportShape 数 + 2×(MatchUsb 全部是精确 PID)
```

描述符证据权重更高（它才是「这台设备是这个协议」的硬证据）。同分按文件名、再按文件内顺序——这是 hwdb 用了很多年的模型。想强制某条优先，就用 `90-local.devices` 这种文件名，不要发明数字。

**歧义在生成期拒绝**：两条记录能同时命中、却给了不同 `Protocol`，生成器直接报错。因为这种歧义只能靠排序撞运气。

## 已表达的边界情况

| 情况 | 表达方式 |
|---|---|
| 同 VID/PID 多型号（`5253:1020`、`320f:5088`） | 拆成多条记录，用 `MatchProduct` / `ReportShape` 区分；无法区分则用族名并在 `Note` 说明 |
| 跨接口（ASUS OMNI 的电量在 interface 2） | `Peer = <record-id>`，生成期校验引用存在、且与父记录同协议 |
| 设备报的是空产品串 | `Name = {product\|兜底}` |
| 特定接口号（Razer 键盘 2／小键盘 3／鼠标 0） | `MatchInterface` |
| 只接受真实 USB 口 | `MatchLocationNonZero`（只匹配「存在」，不匹配具体值——换端口就变） |
| 设备直接声明标准电量 | 不进表：`StandardBattery` 兜底读 IOKit 元素树（见下） |
| 描述符字节签名（YJX） | `MatchDescriptor = 06 ab ff ...` |
| 需要厂商集合 | `MatchVendorCollection` |

**故意不支持** `MatchLocation`（具体 locationID）：换个 USB 口就失效，写进表等于埋雷。

## 两道流水线闸门

1. **生成期**：schema、键白名单（未知键报错并提示最接近的名字）、重复 id、歧义、`Verified` 必填、`Peer` 存在性、`{product|…}` 必须带兜底。
2. **测试期**：`RegistryDecisionTests` 里 41 台设备（含**必须不匹配**的反例：有线鼠标、蓝牙传输、错接口、错产品串）逐台固定 `(kind, name, category, transaction, reportID, payloadLength)`。任何匹配/命名/参数变化都会 diff。

## 标准 HID 兜底（不在表里）

当描述符本身声明了标准电量 usage（`0x0006/0x0020` 或 `0x0085/0x0064`）时，不需要任何记录——`standardHID` 兜底会读 macOS 已经解析好的**元素树**（`IOHIDDeviceCopyMatchingElements`，未打开设备即可调用），而不是自己再解析一遍报告描述符。

这条路径处理两个以前读不出来的情况：**宽于 8 位的字段**（16 位、`0…1000` 量程）和 **逻辑最小值不是 0 的字段**（如 `20…80`）。两者都按声明的量程线性映射；超出量程直接拒绝，不夹取。

## 诊断

只读，不打开设备、不发帧：

```sh
BatteryHarbor --probe decide            # 每台接口：命中哪条 / 首条缺失条件
BatteryHarbor --probe list [--json]     # 完整设备表
BatteryHarbor --probe explain --record <id>
```

`--probe decide` 的输出可以直接贴进 issue。

## 尚未完成

- **测试覆盖率**：记录数在涨，但引用具体测试的始终是少数（写这份文档时 62 条里 7 条）。其余引用 `code:` 或 `model:`。下一步是把这些补成可执行用例，让 `--check` 能要求每条记录都有测试。哪些真机跑过、哪些只有代码，见 [兼容性与真机实测](COMPATIBILITY.md)。
- **本地覆盖目录**（`~/Library/Application Support/BatteryHarbor/Devices.d/`）：默认关闭，只允许覆盖参数、不允许换 `Protocol`。用于「等不到发版」的场景。
