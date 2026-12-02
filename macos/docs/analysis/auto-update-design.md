# BatteryHarbor 应用内自动更新：需求分析与方案设计

> 状态：**方案 A「静谧更新」已实现**（更新检查、签名校验、下载与安装 helper、菜单栏/侧栏提醒、面板虚线升级圆环）；正式发布流水线仍需在发版时执行  
> 版本基线：0.9.1 (29) preview  
> 目标：应用运行期间自动检查更新；发现新版本时在应用内提示；用户点击后完成下载、校验、安装并自动重启，不再需要打开 GitHub 手动下载 DMG。  
> 配套渲染：`design/update-options/index.html`，三套 UI/UX 方案的真实 SwiftUI 离屏渲染图。

---

## 1. 需求解读

### 1.1 用户故事

| 编号 | 用户故事 | 优先级 |
| --- | --- | --- |
| U1 | 应用在后台自动检查更新，不需要我主动想起 GitHub | P0 |
| U2 | 有新版本时，应用内出现清楚的提示，告诉我版本号、大小和更新内容 | P0 |
| U3 | 我点一下「下载并安装」，应用自己下载、校验、安装并重新启动 | P0 |
| U4 | 我可以在设置里手动「检查更新」，并看到当前版本、上次检查时间 | P0 |
| U5 | 我不想更新时可以稍后提醒，或跳过这个版本 | P1 |
| U6 | 下载/安装失败时，应用告诉我失败原因和下一步，而不是静默失败 | P1 |
| U7 | 我可以选择稳定版/预览版通道 | P1 |
| U8 | 自动检查关闭后不产生任何网络请求；手动检查仍可用 | P0 |
| U9 | 更新后输入监控等系统授权不丢失 | P0 |
| U10 | 用 Homebrew 安装的用户也能正常升级，不被两套更新机制打架 | P1 |

### 1.2 隐性需求

- **安静**：BatteryHarbor 是常驻菜单栏的小工具，更新不应在用户查看设备电量时抢焦点。提示要「可见但不打断」。
- **可信**：更新包必须经过签名校验；不能因为更新通道被劫持而执行任意代码。
- **可恢复**：下载中断、校验失败、安装失败、权限不足都要有明确出口；最坏情况保留旧版本。
- **不丢权限**：当前发布包使用固定自签名证书，Input Monitoring 授权绑定证书身份。更新必须保持签名身份一致，否则用户每次更新都要重新授权。
- **不违反本地优先**：更新检查是应用新增的唯一外部请求。只请求更新清单，不携带设备信息、账号或遥测。
- **跨版本兼容**：最低 macOS 14，universal（arm64 + x86_64）；更新器不能只支持 Apple Silicon。
- **可回滚**：新版本启动失败或用户遇到问题时，能回到上一版本。

### 1.3 不在本轮范围

- 自动下载（不询问就下载）和增量更新（delta）先不做，作为 P2。
- App Store 分发不考虑；当前是自签名、非公证的 direct distribution。
- 不做账号体系、灰度发布、A/B 实验。

---

## 2. 现状与约束

| 项 | 现状 | 对自动更新的影响 |
| --- | --- | --- |
| 分发 | DMG + Homebrew cask | 需要同时维护 DMG（人）和 ZIP（更新器）两个产物 |
| 签名 | 自签名证书，固定身份，未公证 | 更新必须校验证书身份一致，保住 TCC 授权；Gatekeeper 需要单独处理 |
| 版本 | `package-swift.sh` 里硬编码 `0.9.1` / `29` | 需要抽出单一版本源，构建时注入 |
| 发布 | 只有手动 release-candidate workflow，正式发布需人工审批 | 需要新增「发布 + 更新清单签名」流程 |
| 界面 | SwiftUI，菜单栏应用（LSUIElement），主窗口可关闭 | 更新提示必须能在主窗口关闭时通过菜单栏面板出现 |
| 网络 | 原本无后台服务 | 更新检查是新增的外联请求，需要写入隐私说明 |
| 测试 | 有 release candidate 的 Python 测试与快照渲染 | 更新器需要独立的单元/集成测试与一次真实旧版→新版演练 |

### 2.1 关键约束：自签名 + 未公证

这是本方案最重要的工程约束。

1. 更新后的 `.app` 仍要用**同一个自签名证书**签名，否则：
   - Input Monitoring 授权失效，用户要重新授权；
   - Homebrew/系统记录的签名身份变化，信任链断裂。
2. 应用不能依赖 Apple 公证来做 Gatekeeper 放行。**更新器在完成签名校验后，需要清理下载产物的 `com.apple.quarantine` 扩展属性**，再启动新版。这和 README 里 `xattr -dr com.apple.quarantine` 的手动做法等价，但只对通过 Ed25519 + 代码签名校验的包执行。
3. 长期建议：申请 Developer ID（$99/年）并公证。公证后可以删除 quarantine 清理逻辑，也能进 Homebrew 上游。设计上保留这个升级路径，但不作为本轮前提。

### 2.2 与 Homebrew 的关系

Cask 安装的 App 仍在 `/Applications/BatteryHarbor.app`，应用内更新会直接替换它。需要：

- 在 `Casks/batteryharbor.rb` 增加 `auto_updates true`，告诉 Homebrew 这个 App 会自更新；
- 文档写明两条升级路径都可以：应用内更新，或 `brew upgrade --cask batteryharbor`；
- 不做「检测到 Homebrew 就禁用更新」的粗暴处理；Homebrew 的 Caskroom 元数据与 App 实际版本可能短暂不一致，这是可接受的。

---

## 3. 更新引擎选型

### 3.1 结论

**优先评估 Sparkle 2；若自签名场景的签名校验不通过，则使用自研 `BatteryHarborUpdater`，UI 与状态机保持不变。**

理由：

- Sparkle 是 macOS direct distribution 的事实标准，EdDSA appcast、下载、安装、重启、回滚都有成熟实现，安全风险最低。
- 但当前应用是**自签名、未公证**，Sparkle 对更新的代码签名校验可能要求证书链可信；需要先做一个 1 天的技术验证（spike）：
  1. 用当前自签名证书签两个版本；
  2. 通过 Sparkle 从一个版本更新到另一个版本；
  3. 验证 Input Monitoring 授权保留、Gatekeeper 不拦、Homebrew 安装路径正常。
- 如果 spike 通过：采用 Sparkle，自研部分只做 `SPUUserDriver`（自定义更新 UI）和发布流水线。
- 如果 spike 不通过：采用自研方案。自研方案的安装器设计见 4.5，复杂度可控，但必须配合完整测试。

### 3.2 对比

| | Sparkle 2 | 自研 BatteryHarborUpdater |
| --- | --- | --- |
| 成熟度 | 高，社区广泛使用 | 需要自己承担安全与边界情况 |
| 自签名兼容 | 需 spike 验证 | 可完全按证书字节比对，兼容自签名 |
| UI 定制 | 通过 `SPUUserDriver`，可做完全自定义 | 完全自由 |
| 包体积 | +约 1–2 MB framework/XPC | 小 |
| 集成成本 | SwiftPM binary target + 打包脚本嵌入 framework/XPC + Info.plist | 新增一个 helper target + 安装脚本 |
| 发布产物 | appcast.xml + ZIP（可用 generate_appcast） | 自有 JSON manifest + ZIP |
| 安全边界 | EdDSA + Apple 代码签名 | Ed25519 + SHA-256 + 证书字节比对 |
| 建议 | **首选（先 spike）** | **兜底**，或团队希望零第三方依赖时选 |

无论选哪个引擎，**UI/UX 三套方案都可以原样落地**，因为界面只依赖 `UpdateStore` 暴露的状态，不依赖引擎实现。

---

## 4. 总体架构

```
┌─────────────────────────────────────────────────────────────┐
│                         BatteryHarbor.app                    │
│                                                             │
│  AppDelegate ──► UpdateScheduler（启动后 30s / 每 24h / 唤醒）│
│                        │                                    │
│                        ▼                                    │
│  UpdateStore（ObservableObject）◄──── UpdateChecker          │
│   │  idle/checking/available/downloading/verifying/         │
│   │  ready/installing/upToDate/failed                       │
│   │                                                         │
│   ├──► 菜单栏面板 / 主窗口 / 设置页 / App 菜单（UI 订阅）      │
│   ├──► UpdateDownloader（URLSession，断点续传、进度）          │
│   ├──► UpdateVerifier（SHA-256 + Ed25519 + 代码签名 + 版本）   │
│   └──► UpdateInstaller（Sparkle 或自研 helper）               │
└─────────────────────────────────────────────────────────────┘
                         │ HTTPS
                         ▼
        updates/preview.json / updates/stable.json（仓库内静态清单）
                         │
                         ▼
        GitHub Release assets：BatteryHarbor-*.zip / *.dmg
```

### 4.1 模块划分

| 模块 | 位置 | 职责 |
| --- | --- | --- |
| `UpdateManifest` | BatteryHarborCore | Codable 模型、schema 校验、版本比较 |
| `UpdateChecker` | BatteryHarborCore | 请求清单、ETag/If-None-Match、超时、通道选择 |
| `UpdateDownloader` | BatteryHarborCore | URLSession download task、进度、取消、断点续传（P1） |
| `UpdateVerifier` | BatteryHarborCore | SHA-256、Ed25519、ZIP 解包后的 bundle 元数据与证书校验 |
| `UpdateStore` | BatteryHarbor | `ObservableObject`，把状态、错误、进度暴露给 UI |
| `UpdateInstaller` | BatteryHarborUpdater / Sparkle | 退出旧版、替换 bundle、清 quarantine、重启、失败回滚 |
| UI | BatteryHarbor | 菜单栏面板、设置页、更新中心/弹窗（三选一） |

### 4.2 更新清单（自研方案示例）

```json
{
  "schema": 1,
  "channel": "preview",
  "version": "0.9.2",
  "build": 31,
  "minMacOS": "14.0",
  "publishedAt": "2026-11-30T08:00:00Z",
  "download": {
    "url": "https://github.com/caigg188/batteryharbor/releases/download/v0.9.2-preview/BatteryHarbor-0.9.2-preview.zip",
    "size": 19312345,
    "sha256": "…"
  },
  "notes": {
    "title": "自动更新，终于不用去 GitHub 了",
    "highlights": [
      "应用内自动更新：下载完成后自动安装并重新启动",
      "低电量通知支持按设备分组单独设置",
      "修复 DDC 亮度滑块与鼠标指针短暂不同步"
    ],
    "url": "https://github.com/caigg188/batteryharbor/releases/tag/v0.9.2-preview"
  }
}
```

签名采用**分离签名**：`updates/preview.json` 旁边放 `updates/preview.json.sig`，内容是 Ed25519 对 JSON 文件原始字节的签名（base64）。这样签名不参与 JSON 解析，也不会因为格式化/字段顺序变化而漂移。

字段规则：

- `build` 是**比较更新的第一依据**；`version` 只用于展示和 Homebrew/Release 命名。这样 `0.9.2-preview` 与 `0.9.2` 不会因为字符串比较出错。
- `minMacOS` 高于当前系统时，显示「此版本需要 macOS X」，不提供安装按钮。
- `download.size` 与 `sha256` 必须和实际 ZIP 一致；manifest 由 Ed25519 分离签名保护。
- `notes` 是受控字段，避免远程 HTML 注入；完整更新日志通过系统浏览器打开 `notes.url`。
- 清单不包含任何用户/设备标识。

### 4.3 检查策略

- 启动后 **30 秒**检查一次（避开启动高峰）；之后每 **24 小时**一次；从睡眠唤醒后若距上次检查超过 24 小时再查。
- 首次启动、手动检查、切换通道时立即检查。
- `URLRequest`：
  - `User-Agent: BatteryHarbor/<version> (macOS <os>)`，不含其他信息；
  - `If-None-Match` 保存 ETag，304 视为「已是最新」；
  - 超时 15 秒，失败静默记录（自动检查）或明确显示（手动检查）。
- 自动检查关闭后，**不创建任何定时器、不发起请求**；手动检查仍可用。
- 同一天多次手动检查做 30 秒节流，防止连点。

### 4.4 下载与校验

```
点击下载
  → URLSessionDownloadTask 下载到 Caches/BatteryHarbor/Updates/<build>/BatteryHarbor.zip
  → SHA-256 == manifest.download.sha256
  → Ed25519 验签 manifest
  → ditto -x -k 解压到临时目录
  → 校验 BatteryHarbor.app：
      CFBundleIdentifier == io.github.caigg188.batteryharbor
      CFBundleShortVersionString == manifest.version
      CFBundleVersion == manifest.build
      LSMinimumSystemVersion <= 当前系统
      codesign --verify --strict（以及 arm64/x86_64 切片存在）
      证书 leaf 的 SHA-256 == 当前 App 证书 leaf 的 SHA-256
  → 进入 ready，倒计时 5 秒后自动重启安装
```

任何一步失败都进入 `failed`，删除已下载文件，保留旧版本；UI 显示具体原因和「重试」「手动下载」两个出口。

### 4.5 安装与重启（自研 helper 方案）

1. App 在退出前把 `BatteryHarborUpdater`（独立可执行文件）复制到 `~/Library/Caches/BatteryHarbor/Updates/runner/`。
2. 写入 job JSON：父进程 PID、当前 App 路径、新 App 临时路径、备份路径、日志路径。
3. 启动 helper（`Process`），App 收到 helper 的「ready」信号后退出。
4. helper：
   - 轮询父进程 PID 退出；
   - 将当前 App 移到同卷备份路径（`BatteryHarbor.app.bak`）；
   - 将新 App 复制到 `/Applications` 同卷临时目录，再 `rename` 到目标路径（原子替换）；
   - `xattr -dr com.apple.quarantine <app>`；
   - `open -n <app>` 启动新版；
   - 失败则把备份移回，重新启动旧版，并写日志。
5. 新版启动后写 `update.lastSuccessfulLaunch = build`；7 天后清理备份与下载缓存。
6. 如果当前 App 不在 `/Applications` 或目标目录不可写：
   - 不尝试提权（不做 `osascript ... with administrator privileges` 的静默密码框）；
   - 显示「请将 BatteryHarbor 拖到应用程序文件夹后再更新」并提供「在 Finder 中显示下载文件」。

说明：如果采用 Sparkle，上述 1–5 由 Sparkle 的 installer/XPC 完成；我们只需在更新完成后清理缓存与记录成功版本。

### 4.6 版本与通道

- 通道：`stable` / `preview`。当前是 preview 构建，默认 `preview`。
- 清单地址：
  - `https://raw.githubusercontent.com/caigg188/batteryharbor/main/updates/stable.json`
  - `https://raw.githubusercontent.com/caigg188/batteryharbor/main/updates/preview.json`
- 也可以把清单放在 GitHub Pages；关键是**静态 HTTPS + 可缓存 + 可审计**，避免 GitHub API 的 60 次/小时限流。
- 通道切换后立即检查；从 preview 切到 stable 时，如果当前 build 比 stable 新，显示「你已在更新的预览版上」而不是降级。

### 4.7 发布流水线

新增 `release-publish.yml`（手动触发 + 环境审批），步骤：

1. 从 tag 构建 universal App；
2. 用固定自签名证书签名；
3. 生成 `BatteryHarbor-<version>.dmg`（人用）和 `BatteryHarbor-<version>.zip`（更新器用）；
4. 计算 ZIP 的 SHA-256，生成 `updates/<channel>.json`；
5. 用 Ed25519 私钥签名 manifest（私钥只在 GitHub Environment secret / 1Password，绝不入库）；
6. 创建 GitHub Release，上传 DMG、ZIP、manifest；
7. 提交 `updates/<channel>.json` 到 `main`（或由 workflow 开 PR，人工 merge）；
8. 更新 `Casks/batteryharbor.rb` 的 `version` 与 `sha256`；
9. 用上一个正式版本做一次真实升级演练（旧版启动 → 检查 → 下载 → 安装 → 新版本启动 → 权限保留）。

版本号单一来源：把 `package-swift.sh` 里硬编码的 `0.9.1` / `29` 改为读取 `VERSION` / `BUILD` 环境变量（默认回退当前值），Release workflow 显式传入，避免清单、DMG 文件名和 Info.plist 不一致。

### 4.8 安全与隐私

- **完整性**：Ed25519 签名 manifest + ZIP SHA-256；代码签名证书身份比对；拒绝降级（build 必须大于当前 build）。
- **隐私**：只请求公开的静态清单；不带账号、设备 ID、序列号、电量数据。自动检查可在设置中关闭。README 的「本地优先」段落需要补一句：更新检查会访问 GitHub，仅用于获取版本信息。
- **密钥轮换**：Ed25519 私钥泄露时，通过一个已签名的过渡版本内置新公钥；旧版本无法自动获得新公钥，需一次手动下载。这个限制写进运维文档。
- **不信任远程 UI**：清单里的更新说明只允许纯文本/受控 bullets，不渲染远程 HTML。
- **日志**：更新日志写到 `~/Library/Logs/BatteryHarbor/updater.log`，不包含设备信息。

### 4.9 测试计划

| 层级 | 用例 |
| --- | --- |
| 单元 | 版本比较（含 preview、build 相同但 version 更高、降级拒绝）；manifest 缺字段/非法 URL；签名篡改；路径穿越 |
| 集成 | 本地 HTTP server + 测试 ZIP：正常下载、断网、超时、304、SHA 不匹配、证书不匹配、ZIP 损坏 |
| 安装 | 临时目录中替换 App；目标不可写；安装后备份存在；失败回滚 |
| 真机 | 0.9.1 → 0.9.2：Input Monitoring 授权保留；Homebrew 安装路径；Intel 机器；macOS 14 最小系统 |
| UI | 三套方案的关键状态快照；VoiceOver 顺序；减少动态效果；键盘焦点 |

---

## 5. UI/UX 设计

### 5.1 设计原则

1. **一个入口，三种表面**：菜单栏面板（默认）、主窗口（详情）、应用菜单（标准位置「检查更新…」）。
2. **只在有更新时出现**：无更新、检查中不打扰；自动检查失败静默。
3. **一个状态一个主按钮**：`下载并安装` → `取消下载` / `后台继续` → `立即重启`；不要在同一屏出现多个同等权重的按钮。
4. **诚实**：显示真实下载进度、真实验证结果、真实失败原因；不伪造「正在安装」。
5. **可退出**：任何阶段都可以稍后；安装倒计时可取消；已下载的包在下次启动仍可用。

### 5.2 菜单栏行为（三套方案共用）

- 发现新版本时，**菜单栏图标右上角出现一个绿色小圆点**（约 5pt，带 1pt 白色描边）；鼠标悬停 tooltip 变为「BatteryHarbor 0.9.2 可用」。
- **主窗口左侧导航「通用设置」出现同色小绿点**；它只表示「更新入口在设置里」，不改变当前页面。
- 主窗口关闭后，更新提示仍可通过菜单栏到达；不在系统通知中心弹横幅（避免打扰），除非用户勾选「用系统通知提醒我」。
- 打开菜单栏面板时，方案 A 使用**面板底部的虚线升级圆环**作为唯一更新提示：
  - 有更新：虚线圆环 + 向上箭头；右侧「升级」；点击圆环直接开始下载；
  - 下载中：同一圆环变为进度环（0–100%），右侧「取消」，中间显示「12.6 MB / 18.4 MB」；
  - 已就绪：圆环变为绿色对勾，右侧「重启」；点击圆环或「重启」立即重启安装。
  - 圆环固定放在面板底部、设备列表和「打开主界面 / 设置 / 退出」footer 之间，不占用设备行空间，也不会被长列表挤出屏幕。

| 提醒位置 | 出现条件 | 消失条件 |
| --- | --- | --- |
| 菜单栏图标绿点 | 检测到更高 build | 安装完成、跳过此版本或关闭更新提醒 |
| 侧栏「通用设置」绿点 | 检测到更高 build | 安装完成、跳过此版本，或用户进入更新设置后手动忽略 |
| 面板底部虚线圆环 | 检测到更高 build | 安装完成；下载中/就绪时一直保留，直到重启 |

### 5.3 三套方案

#### 方案 A · 静谧更新（Quiet）

- **主张**：更新是维护动作，不是产品内容。平时完全隐身；发现更新后用一个标准的 macOS 更新对话框完成全部流程。
- **入口**：通用设置 → 软件更新；应用菜单 → 检查更新…；菜单栏图标绿点 + 面板底部虚线升级圆环。
- **状态**：设置页显示当前版本、上次检查、自动检查开关、通道；发现更新后弹出 492pt 宽的对话框，包含三条更新亮点、大小、日期、下载按钮。下载中变为进度条；下载完成自动进入「5 秒后重启」。
- **三处提醒**：菜单栏图标绿点、侧栏「通用设置」绿点、面板底部虚线升级圆环（可点击下载 / 显示进度 / 就绪变绿色对勾）。
- **优点**：最像 macOS 原生应用；实现成本最低；不改变主窗口信息架构。
- **代价**：更新说明空间有限；主窗口关闭时只能靠菜单栏面板和菜单项；没有「更新历史」可浏览。
- **适合**：希望保持「安静的小工具」气质，更新频率不高（每月 1–2 次）。

#### 方案 B · 更新中心（Update Center）

- **主张**：把更新做成一个独立页面，版本亮点、版本历史、通道设置都在一处，适合愿意阅读更新内容的用户。
- **入口**：侧栏「软件更新」；有更新时侧栏出现小圆点；应用菜单 → 检查更新… 跳转到该页。
- **状态**：页面顶部是状态 hero（有新版本 / 正在下载 / 已准备好），下方是版本亮点与更新设置/版本历史。下载中 hero 变成四步进度（下载→验证→安装→重启）；就绪后显示倒计时与「立即重启」。
- **优点**：信息完整；更新设置和版本历史有归属；未来可以承载「更新通道」「镜像源」等高级选项。
- **代价**：新增一个侧栏页面，主窗口信息架构变重；用户可能只在更新时打开一次；实现和测试成本高于 A。
- **适合**：把「可解释的更新」当作产品价值，或以后要发较频繁的预览版。

#### 方案 C · 浮层更新条（Inline Banner）

- **主张**：更新提示以浮层形式出现在当前页面顶部，不离开正在做的事；展开后看详情，下载过程留在同一条浮层里。
- **入口**：所有主窗口页面顶部右侧的浮层；菜单栏面板同款胶囊；设置里保留「检查更新」行。
- **状态**：折叠条 520×64pt；点击「详情」展开为 430pt 的卡片；下载时变为带进度的窄条；就绪后底部居中 toast「更新已就绪 · 5 秒后自动重启」。
- **优点**：发现性最好；不打断当前页面；下载时仍可继续看设备。
- **代价**：浮层会遮挡页面右上角内容（尤其卡片布局）；不适合长期停留；需要仔细处理「关闭/展开/下载中/就绪」多种形态。
- **适合**：希望更新提示更主动、用户更新意愿高的产品阶段。

### 5.4 方案对比

| 维度 | A 静谧更新 | B 更新中心 | C 浮层更新条 |
| --- | --- | --- | --- |
| 打扰程度 | 低（仅弹窗一次） | 中（侧栏红点） | 中高（页面浮层） |
| 发现性 | 中 | 高 | 高 |
| 信息容量 | 小 | 大 | 中 |
| 主窗口信息架构改动 | 无 | 新增页面 | 无 |
| 实现/测试成本 | 低 | 高 | 中 |
| 与 BatteryHarbor 气质匹配 | **最高** | 高 | 中 |
| 采用 | **已采用** | 备选（内容运营型） | 备选（增长型） |

### 5.5 已采用方案 A「静谧更新」

**已确认采用方案 A**，并按反馈补充三处提醒：

- 与当前产品「菜单栏工具、安静、原生」的定位一致；
- 不改主窗口侧栏结构；
- 三套方案中实现与验证成本最低，能把精力留给更新器本身的安全与回滚；
- 菜单栏图标 + 侧栏「通用设置」双绿点负责「远处可见」，面板底部虚线升级圆环负责「伸手可点、可看进度」。

如果后续希望把更新说明作为产品的一部分长期运营，再评估方案 B。C 不建议作为默认，除非更新频率提高到每周级别。

### 5.6 文案与无障碍

| 状态 | 标题 | 主按钮 | 次要按钮 | 辅助说明 |
| --- | --- | --- | --- | --- |
| 有可用更新 | 有新版本可用 | 下载并安装 | 稍后提醒 | `0.9.2 · 18.4 MB · 2026-11-30` |
| 下载中 | 正在下载更新 | 后台继续 | 取消下载 | `12.6 MB / 18.4 MB · 6.2 MB/s` |
| 验证中 | 正在验证更新 | — | 取消 | 校验签名与版本信息 |
| 已就绪 | 更新已准备好 | 立即重启 | 稍后重启 | `将在 5 秒后重新启动` |
| 已是最新 | 已是最新版本 | 完成 | 检查更新 | `当前 0.9.1 (29) · 今天 09:41 检查` |
| 失败 | 更新失败 | 重试 | 手动下载 | 具体原因（网络/校验/权限） |

- 进度使用 `ProgressView` 语义，VoiceOver 朗读百分比；
- 倒计时可用 VoiceOver 停止；「减少动态效果」时取消脉冲动画，只保留静态进度；
- 所有按钮支持键盘 Tab 聚焦与 Escape 关闭（安装倒计时阶段 Escape = 稍后）。

---

## 6. 实施路线（后续轮次，不含本轮）

| 阶段 | 内容 | 产出 | 预估 |
| --- | --- | --- | --- |
| P0 | Sparkle 自签名 spike | 结论：Sparkle 或自研 | 1 天 |
| P1 | manifest / checker / 版本比较 / 发布清单生成 | Core 模块 + 单元测试 | 2–3 天 |
| P2 | 下载 / 校验 / 安装器 / 回滚 | 可升级 0.9.1 → 0.9.2 的测试包 | 3–4 天 |
| P3 | 选中 UI 方案 + 菜单栏面板 + 设置页 | 完整 UI + 快照 | 2–3 天 |
| P4 | 发布流水线 + 真机演练 + Homebrew 调整 | 一次可回滚的正式发布 | 2 天 |

### 6.1 需要用户确认的决策

1. **UI 方案**：A / B / C；
2. **更新通道默认值**：preview（当前默认）还是 stable；
3. **是否接受自签名更新临时清理 quarantine**：如果希望彻底避免，需要 Developer ID + 公证（$99/年）；
4. **更新源**：GitHub raw + Release（本方案默认）是否可接受；如果目标用户在中国大陆且 GitHub 不稳定，是否需要备用镜像（会增加信任面，建议只作为高级设置）。

---

## 7. 风险清单

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 自签名证书过期/更换 | 更新被拒或权限丢失 | 证书有效期 10 年；换证书需一次手动更新并重新授权 |
| Gatekeeper 拦截新版 | 用户以为更新失败 | 安装后清 quarantine，并保留「手动下载」出口 |
| 磁盘空间不足 | 下载/安装失败 | 提前检查可用空间（ZIP + 解压 ≈ 3 倍），失败提示清理 |
| 安装目录不可写 | 无法替换 | 不静默提权，提示移动到 /Applications |
| 更新源被墙/超时 | 自动检查静默失败 | 15s 超时、24h 重试、手动检查明确报错；预留镜像配置 |
| Homebrew 元数据不一致 | `brew upgrade` 行为困惑 | `auto_updates true` + 文档说明 |
| 新版本启动崩溃 | 用户无法使用 | 备份回滚；首次启动标记成功版本；保留上一版 7 天 |
| 签名密钥泄露 | 恶意更新 | 私钥不进仓库；GitHub Environment secret；轮换预案 |

---

## 8. 验收标准（Definition of Done）

- [ ] 启动后 30 秒内完成一次检查；每 24 小时重复；关闭自动检查后无请求。
- [ ] 发现新版本后 1 秒内出现更新提示；菜单栏图标出现小圆点。
- [ ] 点击「下载并安装」后无需离开应用；下载进度可见、可取消、可后台继续。
- [ ] 下载完成后自动校验并通过；校验失败时旧版本不受影响。
- [ ] 校验通过后 5 秒倒计时自动重启；重启后版本号为新版本。
- [ ] 更新后 Input Monitoring 授权仍在，无需重新授权。
- [ ] 安装失败或新版本崩溃时能回到旧版本，用户看到明确错误。
- [ ] 手动检查在联网/断网/已是最新/有更新四种情况下都有清晰结果。
- [ ] 三套 UI 方案的快照、深色模式、减少动态效果、VoiceOver 检查通过。
- [ ] 发布一次真实 DMG + ZIP + 签名清单，完成旧版→新版真机演练。

---

## 9. 相关文件

- UI 方案板：`design/update-options/index.html`
- 渲染原图：`design/update-options/render/`
- 现有发布流程：`.github/workflows/release-candidate.yml`、`package-swift.sh`
- 签名说明：`docs/SIGNING.md`
- Homebrew：`Casks/batteryharbor.rb`、`docs/HOMEBREW.md`
