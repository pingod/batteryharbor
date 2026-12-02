# Issue #4 完整方案：保留呼吸效果，改用 CALayer 并联动窗口可见性

- 目标：保持 `HARBOR WATCH` 四小条和充电闪电的呼吸效果不变，同时把常驻 CPU、后台无意义动画和内存抖动压到最低。
- 实现状态：已实现并合并到 `main`（原分支 `fix/ambient-animation-calayer`）
- 验证环境：macOS 27.2.1，Apple M4，BatteryHarbor 0.9.1（build 29）

## 1. 方案结论

这次不是简单地“把动画关掉”，而是把动画的驱动层从 SwiftUI 的 `repeatForever` 换成 Core Animation：

1. `HarborWatchBars` 仍然是 4 根 2pt 小条，仍然有 0.9s 呼吸和 0.1s 错峰；但每根条是一个 `CALayer`，由 `CABasicAnimation` 在 render server 合成。
2. `HarborChargeBolt` 仍然有 1.1s 的呼吸 glow；动画改成 `NSImageView` + `CAAnimationGroup`（`transform.scale` + `opacity`），固定阴影半径，避免每帧离屏绘制。
3. `HarborWindowActivity` 从“只传一个 Bool 的死开关”改成真正可观察的窗口活跃状态：显式跟踪主窗口和状态面板，窗口关闭 / 最小化 / 被遮挡 / 恢复时重新计算；`HarborAnimationGate` 用 `@ObservedObject` 把它送进 SwiftUI Environment。
4. P1 必须做；P2 建议做，但不建议一上来就作为 CI 硬门禁（原因见第 4 节）。

## 2. 实现细节

### 2.1 `HarborWatchBars`：四根 CALayer 条

新文件 [`AmbientAnimationViews.swift`](../../Sources/BatteryHarbor/AmbientAnimationViews.swift)：

- `HarborWatchBarsLayer`：`NSViewRepresentable`，只在 `animating` 变化时调用 host view 的 `setAnimating`。
- `HarborWatchBarsHostView`：创建四个 `CALayer`，`anchorPoint = (0.5, 0)`，让缩放从底部开始；高度、2pt 宽度、2pt 间距与原实现一致。
- 每根条：
  - `transform.scale.y`: `0.55 → 1.0`
  - `duration = 0.9`
  - `autoreverses = true`, `repeatCount = .infinity`
  - `timingFunction = easeInEaseOut`
  - `beginTime += index * 0.10`，保持原来的 0/0.1/0.2/0.3 秒错峰。
- 静态状态（`animating == false`）把 `transform.scale.y` 设为 `0.55`，与原 SwiftUI 的 `scaleEffect(y: 0.55)` 一致。
- `layout()` 在 `CATransaction.setDisableActions(true)` 中修改 frame/颜色，防止 SwiftUI 重算时产生隐式淡入淡出。
- 颜色仍用 `Color.harborGreen` 的自适应颜色；`viewDidChangeEffectiveAppearance()` 时重新应用。

`HarborWatchBars` 本身只剩：

```swift
private var animating: Bool { !reduceMotion && animationsEnabled }

var body: some View {
    HarborWatchBarsLayer(animating: animating)
        .frame(width: 14, height: 11)
        .accessibilityHidden(true)
}
```

原实现见 [`MainWindow.swift:458-485`](../../Sources/BatteryHarbor/MainWindow.swift#L458-L485)。

### 2.2 `HarborChargeBolt`：同样改为 CALayer

`HarborChargeBolt` 的视觉状态仍保持三档：

- `charging && !reduceMotion && animationsEnabled` → `HarborBoltPulse`（Core Animation 呼吸）
- `charging` 但关闭动画 → `BoltShape(progress: 0)`（静态，和原来 Reduce Motion 分支一致）
- `full` → `HarborBoltGlow(progress: 0)`（静态，和原来一样）

`HarborBoltPulse` 的实现要点（[`AmbientAnimationViews.swift:129-241`](../../Sources/BatteryHarbor/AmbientAnimationViews.swift#L129-L241)）：

- `NSImageView` 放 SF Symbol `bolt.fill`，`contentTintColor` 使用 `Color.harborGreen`；
- `layer.shadowColor`/`shadowRadius` 固定为 `size * 0.55`，不随动画改变；
- `CAAnimationGroup`：
  - `transform.scale`: `0.94 → 1.12`
  - `opacity`: `0.55 → 1.0`
  - `duration = 1.1`, `autoreverses = true`, `repeatCount = .infinity`
- 只在 `HarborChargeBolt.animating == true` 时创建，其他状态使用原本的 SwiftUI 静态视图。

原实现见 [`HarborStyle.swift:767-794`](../../Sources/BatteryHarbor/HarborStyle.swift#L767-L794)。

### 2.3 窗口可见性联动（P1 的实现）

`HarborWindowActivity`（[`HarborWindowActivity.swift:14-70`](../../Sources/BatteryHarbor/HarborWindowActivity.swift#L14-L70)）：

- 初始 `animationsEnabled = false`，避免 App 启动时任何隐藏窗口先开始动画。
- 用 `WeakWindow` 弱引用显式跟踪窗口；`track(_:)` 注册主窗口和状态面板，不扫描 `NSApp.windows`（那里还有菜单栏 helper 窗口，状态不可靠）。
- `update()` 只在 `window.isVisible && !isMiniaturized && occlusionState.contains(.visible)` 时返回 true。
- 监听 `didChangeOcclusionState` / `didMiniaturize` / `didDeminiaturize`；同时在以下时机显式调用 `update()`：
  - `AppDelegate.showWindow` 的 `makeKeyAndOrderFront` 之后（`main.swift`）
  - `AppDelegate.windowWillClose` 之后
  - `StatusPanelController.show` 和 `finishHiding` 之后

`HarborAnimationGate`（[`AmbientAnimationViews.swift:7-19`](../../Sources/BatteryHarbor/AmbientAnimationViews.swift#L7-L19)）用 `@ObservedObject` 观察 `HarborWindowActivity`，在 body 中把 `activity.animationsEnabled` 写入 Environment。这样 `@Published` 变化会真正触发 SwiftUI 子树刷新；旧的写法在窗口创建时把 Bool 捕获一次，永远不更新。

### 2.4 Reduce Motion、外观变化和离屏快照

- `HarborWatchBars` 和 `HarborChargeBolt` 仍保留 `@Environment(\.accessibilityReduceMotion)`；Reduce Motion 开启时不创建 CALayer 动画，直接静态显示。
- `HarborWatchBarsHostView.viewDidChangeEffectiveAppearance()` 重新计算颜色；`HarborBoltPulseHostView.viewDidChangeEffectiveAppearance()` 重新设置 tint，避免浅色/深色切换后颜色不更新。
- `ImageRenderer` 不能捕获 `NSViewRepresentable`，所以两个视图都增加了 `harborOffscreen` 分支：离屏快照继续用 SwiftUI 静态绘制，保证 README/CI 的 `--offscreen` 输出不会出现占位符。已在 `--snapshot-demo --offscreen` 下验证小条和闪电都正常。

## 3. A/B 实验结果

### 3.1 CPU

在同一台 M4、同一份源码、同一批设备下，用 `ps -o time=` 的累计 CPU 时间差测量（避免 `ps %cpu` 的生命周期平均值失真）：

| 构建 | 场景 | CPU |
|---|---|---:|
| 基线 0.9.1（SwiftUI `repeatForever`） | 主窗口可见、App 前台，6 秒 | **30.2%** |
| 基线 0.9.1 | Cmd-W 关闭窗口，进程未退出，6 秒 | **25.5%** |
| 基线 0.9.1 | 仅菜单栏，无主窗口 | **0.2%** |
| 基线 debug（同源码） | 主窗口前台，1 秒有效样本 | **11–16%** |
| CALayer 原型 | 主窗口前台，1 秒有效样本（6 次） | **0–6%，多数 0–1%** |
| CALayer 原型 | 主窗口可见，6 秒含启动/失焦阶段 | **2.3%** |
| CALayer 原型 | `--show-window` 空闲稳定后 | **< 1%** |

基线采样中主线程热点：

```text
NSDisplayCycleFlush
  → NSWindow layoutIfNeeded
  → NSHostingView.layout()
  → ViewGraphRootValueUpdater.render()
  → DisplayList.ViewUpdater.update()
```

CALayer 原型同样运行时采样：`NSHostingView.layout` 只剩 3 次偶发调用，主线程主要停在 `CFRunLoop` 等待；没有每帧 DisplayList 重建路径。

### 3.2 内存

- 基线 debug：RSS 约 126–137 MB（多次测量）。
- CALayer 原型：RSS 约 128–137 MB（多次测量）。
- 发布构建（release）：菜单栏常驻、无主窗口时 RSS 约 50–75 MB；主窗口打开或设备数量增加时会上升。
- 结论：动画方式改变不增加可感知内存；每个窗口只增加 4 个 2×11pt `CALayer`，每个充电设备只增加 1 个 `NSImageView` + `CALayer`。真正的内存大头仍是 SwiftUI 的窗口视图树，本次方案没有引入新的图片缓存或每帧临时对象。

### 3.3 视觉一致性

- 用 `--snapshot-demo`（DemoData 包含一台 charging、一台 full 设备）渲染基线/原型截图，肉眼看版式一致；像素差异集中在充电闪电的呼吸相位（截图时刻不同）和极少量抗锯齿差异，没有布局变化。
- 实时窗口连续两帧截图：基线在 0.35s 内整个 `HARBOR WATCH` 卡片区域有约 43k 像素差异（SwiftUI 重绘整卡）；原型只有小条所在区域约 80 像素差异，说明动画视觉保留，但重绘范围从整卡缩到小条本身。

## 4. P1 / P2 是什么，有多大必要

### P1：把窗口可见性真正接成可观察状态

**是什么**：让 `HarborWindowActivity` 的 `@Published animationsEnabled` 真正被 SwiftUI 观察，并在窗口 show/close/minimize/occlude 时调用 `update()`。也就是上面 2.3 的实现。

**为什么必要**：

- 不做 P1，即使换成 CALayer，窗口关闭/最小化/被遮挡后动画仍会继续运行。CALayer 的 CPU 比 SwiftUI 低很多，但仍会占用 render server、GPU 和唤醒次数；对笔记本是没必要的耗电。
- 状态面板的 `HarborChargeBolt` 在面板隐藏时也可能继续呼吸；P1 是让“隐藏窗口不工作”真正成立的开关。
- 改动很小，风险低，不改变可见行为。

**结论**：**建议必须做，和本次修复一起提交**。不做 P1 等于只解决了“可见时 CPU 高”，没解决“看不见还在跑”。

### P2：性能回归验证

**是什么**：把这次 A/B 测试固化成可重复的脚本/检查，例如：

1. 启动应用 `--show-window`；
2. 等 5 秒，用 `ps -o time=` 差分计算 6 秒 CPU（脚本默认阈值 8%，可用 `BH_PERF_CPU_THRESHOLD` 覆盖）；
3. 最小化窗口后再测 3 秒，断言 < 2%；
4. 可选：加一个含多台充电设备的 DemoData 场景，测 `HarborChargeBolt`。

**有多大必要**：

- 对本次修复不是必须项；没有 P2 也可以发版。
- **建议做，但先做轻量版**：因为这个问题完全可能在以后有人把 `HarborWatchBars` 改回 SwiftUI `repeatForever` 时复发，而且普通单元测试看不出来。
- 不建议直接作为 GitHub Actions 的硬门禁：macOS runner 的图形会话、窗口焦点和刷新率不稳定，CPU 阈值容易 flaky；可以先放 `scripts/` 作为本地/发版前检查，等稳定后再考虑 CI。
- 如果只能做一件事，优先做 P1；P2 是工程防护，不是用户可见修复。

本次已落地：

- [`scripts/perf_window_cpu.sh`](../../scripts/perf_window_cpu.sh)：启动打包后的 `BatteryHarbor.app`，测主窗口空闲 6 秒 CPU（默认阈值 8%），再最小化窗口测 3 秒（阈值 2%）；支持 `BH_PERF_CPU_THRESHOLD` / `BH_PERF_SAMPLE_SECONDS` 覆盖。脚本对旧 SwiftUI 实现会返回非零（实测基线 13.2% FAIL），对 CALayer 原型返回 PASS（实测 0.7%），合并后的 main 构建实测 0.3% / 最小化 1.3%。
- [`AmbientAnimationTests.swift`](../../tests/BatteryHarborTests/AmbientAnimationTests.swift)：确定性单元测试，断言四根小条在动画开启时正好有 4 个 layer animation、关闭时为 0；闪电同理（1 个/0 个）。不依赖窗口服务器，每次 `swift test` 都跑。

## 5. 变更文件

- 新增 [`AmbientAnimationViews.swift`](../../Sources/BatteryHarbor/AmbientAnimationViews.swift)：CALayer 小条、CALayer 闪电、`HarborAnimationGate`。
- [`MainWindow.swift`](../../Sources/BatteryHarbor/MainWindow.swift)：`HarborWatchBars` 改为图层驱动。
- [`HarborStyle.swift`](../../Sources/BatteryHarbor/HarborStyle.swift)：`HarborChargeBolt` 改为 CALayer 呼吸分支。
- [`HarborWindowActivity.swift`](../../Sources/BatteryHarbor/HarborWindowActivity.swift)：显式窗口跟踪、默认关闭、`track/update`。
- [`main.swift`](../../Sources/BatteryHarbor/main.swift)：主窗口包裹 `HarborAnimationGate`，`showWindow`/`windowWillClose` 调用 `track/update`。
- [`StatusPanelWindow.swift`](../../Sources/BatteryHarbor/StatusPanelWindow.swift)：状态面板同样包裹 gate，`show`/`finishHiding` 更新活动状态。
- [`scripts/perf_window_cpu.sh`](../../scripts/perf_window_cpu.sh)：本地/发版前 CPU 回归检查。
- [`tests/BatteryHarborTests/AmbientAnimationTests.swift`](../../tests/BatteryHarborTests/AmbientAnimationTests.swift)：Core Animation 图层状态回归测试。

## 6. 验证结果

- `swift build -c debug --product BatteryHarbor`：通过。
- `swift build -c release --product BatteryHarbor`：通过。
- `swift test`：**181 tests, 0 failures, 2 skipped**（包含本次新增的 2 个 AmbientAnimationTests）。
- 实际启动 `--show-window` 验证：主窗口出现、HARBOR WATCH 四小条持续呼吸、DemoData 中 charging/full 闪电显示正常。
- `--snapshot-demo --offscreen` 与 `--snapshot-panel-demo --offscreen`：小条和闪电均正常渲染，没有 `NSViewRepresentable` 的占位符。
- A/B 采样：基线 `NSHostingView.layout` 每帧路径消失；可见窗口前台样本从基线的 11–16%（1s）/ 20–30%（持续前台）降到原型的 0–6%（多数 0–1%，6s 平均 2.3%）。

## 7. 风险与后续

- Core Animation 动画由 WindowServer/render server 合成，实际 GPU 占用可能因 Mac/刷新率略变，但 app 进程 CPU 不再随每帧 SwiftUI DisplayList 增长。
- `NSImageView` 的 SF Symbol 在不同 macOS 版本上的 intrinsic size 可能有 1pt 内差异；已在本机 DemoData 截图检查，后续可在 README 截图流程中继续比对。
- 今后新增窗口时，必须调用 `windowActivity.track(window)`，否则该窗口不会参与“可见性停动画”；建议在 `HarborWindowActivity` 注释/PR checklist 中保留这一约束。
- P2 已提供本地脚本和单元测试；CI 硬门禁仍建议暂缓（runner 图形会话不稳定）。
