# Issue #4 分析报告：首次打开 CPU 占用偏高

- Issue: [caigg188/batteryharbor#4](https://github.com/caigg188/batteryharbor/issues/4)
- 报告版本：BatteryHarbor 0.9.1（build 29）
- 分析环境：macOS 27.2.1（26B131），Apple M4，本机正在运行的 0.9.1 进程
- 结论可信度：高（线上进程实采 + 源码基线复现 + 只改一处的 A/B 对照）

## 1. 结论摘要

这是主窗口侧栏「HARBOR WATCH」里的四个呼吸小条（`HarborWatchBars`）引起的，不是设备扫描、蓝牙、DDC 或壁纸解码。

完整的因果链是：

1. 首次启动时 `hasLaunched` 为假，应用自动打开主窗口（[main.swift:262-265](../../Sources/BatteryHarbor/main.swift#L262-L265)）。
2. 主窗口侧栏固定渲染 `HarborWatchBars`（[MainWindow.swift:344-355](../../Sources/BatteryHarbor/MainWindow.swift#L344-L355)），它用 SwiftUI 的 `.repeatForever(autoreverses:)` 对四个小 Capsule 做无限动画（[MainWindow.swift:456-481](../../Sources/BatteryHarbor/MainWindow.swift#L456-L481)）。
3. 该动画每一帧都会触发整个 `NSHostingView` 的 layout / ViewGraph render / DisplayList 重建，实测稳定占用约 **30%** 单核 CPU（用户报告的 20% 与机器、刷新率、窗口尺寸有关）。
4. 代码本来想用 `HarborWindowActivity` 在窗口不可见时停掉环境动画，但它只被当作一个普通 `Bool` 在构造时读取一次（[main.swift:405-407](../../Sources/BatteryHarbor/main.swift#L405-L407)、[StatusPanelWindow.swift:44-47](../../Sources/BatteryHarbor/StatusPanelWindow.swift#L44-L47)），既没有 `@ObservedObject`/`@EnvironmentObject`，也没有在 `windowWillClose` 里调用 `update()`。因此窗口关闭、最小化或完全被遮挡后，动画仍在跑，CPU 仍然高。
5. 退出应用再启动时，`hasLaunched` 已经是真，应用只创建菜单栏图标、不创建主窗口（`window == nil`），`HarborWatchBars` 根本不存在，所以 CPU 恢复正常。用户看到的是「只有第一次打开高」，本质是「只要主窗口被创建过并保留，就会一直高」。

临时规避：首次打开后从菜单栏「退出 BatteryHarbor」再启动；或在系统设置里打开「减少动态效果」（此时 `accessibilityReduceMotion` 会禁用该动画）。

## 2. 现场证据

### 2.1 本机正在运行的 0.9.1 进程

`/Applications/BatteryHarbor.app`，pid 34577，版本 0.9.1 (29)，启动时间 13:14:24。用 `ps -o time=` 的累计 CPU 时间差计算 6 秒平均占用（比 `ps %cpu` 的进程生命周期平均值更准确）：

| 场景 | 主窗口状态 | 6 秒平均 CPU |
|---|---|---:|
| 用户现场进程，主窗口可见（1183×743） | 可见 | **30.2%** |
| 同一进程，执行 Cmd-W 后（进程未退出） | 已关闭，窗口对象仍保留 | **25.5%** |
| 源码基线 debug 构建，`--show-window` | 可见 | **28.7%** |
| 源码基线 debug 构建，最小化主窗口 | 最小化 | **16.2%** |
| 源码基线 debug 构建，只留菜单栏（`-hasLaunched 1`） | 无主窗口 | **0.2%** |
| 实验构建：只把 `HarborWatchBars.animating` 改为 `false`，其余代码完全不变 | 可见 | **0.7%** |

最后一行的对照很关键：同一份代码、同一台机器、同一批设备，只禁用四个小条的动画，CPU 从 28.7% 降到 0.7%。因此 `HarborWatchBars` 的无限 SwiftUI 动画是主要原因，不是环境噪声。

### 2.2 进程采样

对 pid 34577 执行 `sample 34577 5 -file /tmp/batteryharbor-sample.txt`，主线程热点全部落在 SwiftUI 的显示列表重建路径：

```text
1795 Thread_315280: Main Thread
 1435 -[NSApplication run]
  268 __62+[CATransaction(NSCATransaction) NS_setFlushesWithDisplayLink]_block_invoke
  236 CA::Transaction::commit()
  231 NSDisplayCycleFlush
  206 __NSWindowGetDisplayCycleObserverForLayout_block_invoke
  205 -[NSWindow(NSConstraintBasedLayoutInternal) layoutIfNeeded]
  205 -[NSView layoutSubtreeIfNeeded]
  131 @objc NSHostingView.layout() (in SwiftUI)
  127 NSHostingView.layout()
  124 ViewGraphRootValueUpdater.render(interval:updateDisplayList:targetTimestamp:)
   89 ViewGraph.renderDisplayList(...)
   87 ViewGraphRenderDelegate.withMainThreadRender(wasAsync:_:)
   85 DisplayList.ViewUpdater.render(...)
   84 DisplayList.ViewUpdater.update(container:from:parentState:)
```

换句话说，应用在空转时持续按显示刷新率重建整个 SwiftUI 窗口的显示列表，而不是只重绘四个小条。窗口关闭后再次采样（sample2）主线程仍在同一条 `NSHostingView.layout` 路径上，证明关闭窗口并没有让动画停下。

### 2.3 打开/关闭主窗口的对照

- 在 pid 34577 上把主窗口恢复可见后测得 30.2%；执行 Cmd-W 关闭后测得 25.5%，说明关闭窗口不等于停止渲染。
- 用 `open -a BatteryHarbor` 重新打开窗口，CPU 立刻回到 30% 量级；说明这不是一次性的「首次启动初始化」，而是「主窗口存在」就会触发。
- 仅菜单栏模式的隔离实例（无主窗口）测得 0.2%，证明 `BatteryEngine` 的 HID 扫描、`BluetoothBattery`、`DisplayController` 的 0.5 秒/30 秒定时器以及后台的 1 Hz `DeviceStore.reload()` 都不是这个量级的来源。

## 3. 代码路径与根因

### 3.1 首次启动为什么会自动打开主窗口

[main.swift:262-265](../../Sources/BatteryHarbor/main.swift#L262-L265)：

```swift
if !UserDefaults.standard.bool(forKey: "hasLaunched") {
    UserDefaults.standard.set(true, forKey: "hasLaunched")
    showWindow(section: .overview)
}
```

- `hasLaunched` 是 UserDefaults 里的全局标记，首次启动为 false。
- 首次启动调用 `showWindow`，创建 `NSWindow` 和 `NSHostingView(rootView: RootView(...))`。
- 第二次启动时该标记为 true，不会调用 `showWindow`，因此没有主窗口。

这与用户描述完全吻合：第一次打开 CPU 高，退出重开正常。

### 3.2 主窗口里唯一一直在跑的动画

侧栏底部的「HARBOR WATCH」卡片固定包含 `HarborWatchBars`（[MainWindow.swift:344-355](../../Sources/BatteryHarbor/MainWindow.swift#L344-L355)）。它的实现（[MainWindow.swift:456-481](../../Sources/BatteryHarbor/MainWindow.swift#L456-L481)）：

```swift
private var animating: Bool { !reduceMotion && animationsEnabled }

Capsule()
    .fill(...)
    .frame(width: 2, height: heights[index])
    .scaleEffect(y: animating && active ? 1 : 0.55, anchor: .bottom)
    .animation(animating ?
                .easeInOut(duration: 0.9).repeatForever(autoreverses: true)
                .delay(Double(index) * 0.10) : nil, value: active)
```

四个小条各有一个 `.repeatForever(autoreverses: true)`，并且带 0/0.1/0.2/0.3 秒的错峰延迟。这个动画从 `onAppear { active = true }` 开始，永不停止。

在 macOS 26/27 的 SwiftUI 实现里，这种 view-level 的重复动画会让 `NSHostingView` 每个 display link 周期重新执行 `ViewGraphRootValueUpdater.render`，并遍历整棵视图树生成 DisplayList，而不仅是合成四个小图层。这就是 20%–30% CPU 的直接来源。

主窗口里没有其他无限动画：

- `HarborChargeBolt`（充电闪电）只在设备正在充电时呼吸，当前现场设备没有 `charging == true`，采样中也没有它的调用路径。
- `HarborLevelBar`、`HarborRing` 只做一次入场动画或数值变化动画。
- `TimelineView(.periodic(by: 60))` 只负责每分钟更新一次时间文本。

### 3.3 为什么「窗口不可见时停动画」没有生效

提交 `c72b303`（`perf(wallpaper): decode wallpapers downsampled, stop ambient animation off-screen`）新增了 `HarborWindowActivity`（[HarborWindowActivity.swift:11-50](../../Sources/BatteryHarbor/HarborWindowActivity.swift#L11-L50)），设计意图是：

- 监听 `NSWindow.didChangeOcclusionStateNotification`、`didMiniaturizeNotification`、`didDeminiaturizeNotification`；
- 窗口全部不可见时把 `@Published var animationsEnabled` 置为 false；
- 通过 SwiftUI Environment 的 `.harborAnimationsEnabled` 让 `HarborWatchBars` 和 `HarborChargeBolt` 停掉 `repeatForever`。

但实际接线只做了「读一次值」：

```swift
// main.swift:405-407
let root = RootView(store: store, appearance: appearance, router: router)
    .environmentObject(appearance)
    .environment(\.harborAnimationsEnabled, windowActivity.animationsEnabled)
```

```swift
// StatusPanelWindow.swift:44-48
let content = StatusPanel(...)
    .environmentObject(appearance)
    .environment(\.harborAnimationsEnabled, windowActivity.animationsEnabled)
let hosting = NSHostingView(rootView: content)
```

`windowActivity.animationsEnabled` 是普通 `Bool`，在 hosting view 构造那一刻就被求值并固定下来。整个工程里没有 `@ObservedObject`/`@EnvironmentObject` 订阅 `HarborWindowActivity`，也没有 `.environmentObject(windowActivity)`；因此 `@Published` 的值变化不会通知任何 View，Environment 不会重新求值。

而且 `HarborWindowActivity.update()` 只在三个通知回调里调用，`showWindow` 之后和 `windowWillClose` 里都没有显式调用。`windowWillClose` 只做两件事（[main.swift:479-485](../../Sources/BatteryHarbor/main.swift#L479-L485)）：

```swift
func windowWillClose(_ notification: Notification) {
    panelController?.hide()
    NSApp.setActivationPolicy(.accessory)
}
```

同时主窗口设置了 `window.isReleasedWhenClosed = false`（[main.swift:399](../../Sources/BatteryHarbor/main.swift#L399)），关闭后 `NSWindow` 和它的 `NSHostingView` 被保留，SwiftUI 视图树仍然活着，动画继续 tick。这就是为什么用户 Cmd-W 关闭窗口后 CPU 不降，只有退出进程才降。

### 3.4 为什么重启后恢复

重启后：
- `hasLaunched == true`，不执行 `showWindow`；
- `AppDelegate.window == nil`，没有主窗口，也没有 `HarborWatchBars`；
- 菜单栏 `NSStatusItem` 本身不承载 SwiftUI 动画。

只剩下后台 HID/蓝牙/显示器轮询，实测约 0.2% CPU。

### 3.5 同一根因的第二个隐患：状态面板的充电呼吸动画

`StatusPanelController` 在应用启动时就会构造一个隐藏的 `NSHostingView`（[StatusPanelWindow.swift:38-52](../../Sources/BatteryHarbor/StatusPanelWindow.swift#L38-L52)），它同样捕获了初始为 true 的 `animationsEnabled`。如果用户有正在充电的设备，`StatusPanel` 里的 `HarborChargeBolt`（[StatusPanel.swift:418-420](../../Sources/BatteryHarbor/StatusPanel.swift#L418-L420)）也会用 `.repeatForever` 呼吸（[HarborStyle.swift:780-795](../../Sources/BatteryHarbor/HarborStyle.swift#L780-L795)）。

因为面板的 SwiftUI 树在启动时就存在，而「不可见时停动画」的开关同样是死的，这种情况可以在**没有主窗口**的菜单栏模式下也持续烧 CPU；设备是否在充电会显著改变复现概率。这可以解释为什么不同用户看到的 CPU 数值不完全一样（20%、30% 等），也提示修复时不能只处理主窗口。

## 4. 修复建议

按优先级：

### P0：先让 `HarborWatchBars` 不再每帧重建整个窗口

建议直接改成低成本实现，而不是只依赖「不可见时停」：

1. **最省事的修复**：四个条是纯装饰，直接去掉 `repeatForever`，改成静态指示条；或在 `onAppear` 里做一次短促的入场动画后停住。按 A/B 实验，这会立刻把 CPU 从 28.7% 降到 0.7%。
2. **保留呼吸效果的做法**：用 `CALayer`/`CABasicAnimation` 在 `NSViewRepresentable` 里做 `transform.scale.y` 的无限动画。Core Animation 在 render server 合成，不会每帧触发 SwiftUI 的 `ViewGraph` 重建。
3. 如果一定要用 SwiftUI，至少改成低频离散更新（例如 `TimelineView(.periodic(by: 0.5))` 改变高度），不要用 `repeatForever` + 每帧插值。

### P1：把 `HarborWindowActivity` 真正接成可观察对象

如果保留任何环境动画，必须修正：

1. 将 `windowActivity` 以 `@EnvironmentObject`（或一个 `@ObservedObject` 包装层 `AnimationGate`）注入主窗口和状态面板的根视图；
2. `HarborWatchBars`、`HarborChargeBolt` 改为读取该环境对象，而不是构造时捕获的 `Bool`；
3. 在 `showWindow()` 末尾、`windowWillClose()`、`StatusPanelController.show/hide` 后调用 `windowActivity.update()`；
4. 初始值不要默认 true，建议在 `applicationDidFinishLaunching` 后主动 `update()` 一次。

示意（不代表最终实现）：

```swift
struct AnimationGate<Content: View>: View {
    @ObservedObject var activity: HarborWindowActivity
    @ViewBuilder var content: Content
    var body: some View {
        content.environment(\.harborAnimationsEnabled, activity.animationsEnabled)
    }
}
```

然后 `showWindow` 里用 `AnimationGate(activity: windowActivity) { RootView(...) }`；状态面板同理。

### P2：加防回归验证

建议加一个轻量性能脚本（可放在 `scripts/`，CI 不进 UI 也能跑本机验证）：

1. 启动 `BatteryHarbor --show-window`，等 5 秒，用 `ps -o time=` 差分算 6 秒 CPU，断言 < 2%；
2. 执行 Cmd-W 关闭窗口，再测 6 秒，断言 < 1%；
3. 最小化/恢复/重新打开窗口重复测；
4. 增加一个「有充电设备」的 demo/注入状态，检查 `HarborChargeBolt` 不产生持续高 CPU。

也可以加一个纯逻辑测试：`HarborWindowActivity.update()` 变化后，一个观察它的测试 view 能收到值变化；不过这只能验证环境接线，不能替代 CPU 实测。

## 5. 排除项

为避免误判，以下方向已排查：

| 方向 | 证据 |
|---|---|
| 2.4G HID 扫描/轮询 | 仅菜单栏的实例 0.2%；采样中没有 `BatteryEngine` 热路径 |
| 蓝牙扫描 | 无设备充电，`BluetoothBattery` 轮询频率 60s；基线 CPU 0.2% |
| DDC/显示器 0.5s 定时器 | 菜单栏实例同样运行该定时器，仍 0.2% |
| 壁纸解码/模糊 | 当前没有 `BackgroundImagePath`/`BackgroundWash`；`AppearanceStore` 走 `HarborAurora`；禁用 watch bars 后 0.7% |
| 首次安装的 Gatekeeper/索引/权限 | 这些是短时系统活动；本机进程持续 20+ 分钟仍高，且 A/B 只改动画就消失 |
| 内存/泄漏 | 物理内存约 77–83 MB，稳定；问题是 CPU 显示列表刷新，不是内存压力 |

## 6. 复现步骤（给维护者）

1. 安装 0.9.1，`defaults delete io.github.caigg188.batteryharbor hasLaunched`（或全新用户）；
2. 打开应用，主窗口自动出现；
3. `ps -p <pid> -o time=` 间隔 6 秒读两次，第二次减第一次再除以 6，得到约 20%–30%；
4. Cmd-W 关闭主窗口，进程不退出，再测仍约 16%–25%；
5. 菜单栏退出应用，重新打开（此时不再自动开窗），再测约 0.2%；
6. 从菜单栏手动打开主窗口，CPU 再次升高。

## 7. 结论

用户反馈不是「第一次启动的初始化开销」，而是首次启动自动创建的主窗口里 `HarborWatchBars` 的 `.repeatForever` SwiftUI 动画：

- 动画在窗口可见时就让主线程持续做整窗 DisplayList 重建（约 20%–30% CPU）；
- `HarborWindowActivity` 的「离屏停动画」因为只传了一个构造时固定的 `Bool` 而没有生效，关闭/最小化窗口后动画继续跑；
- 第二次启动不再自动创建主窗口，所以看起来「重启就好了」。

修复应同时做两件事：把四个小条的动画改成低成本实现（或直接静态化），以及把 `HarborWindowActivity` 正确接成可观察对象并在窗口生命周期事件里显式 `update()`。只修后者，窗口可见时的 20%–30% 仍然存在；只修前者，状态面板的充电呼吸动画仍是潜在隐患。

---

## 8. 后续实施记录

完整实现方案（CALayer 呼吸动画、`HarborWindowActivity` 接线、A/B 数据和 P1/P2 说明）见 [issue-4-ambient-animation-solution.md](issue-4-ambient-animation-solution.md)。
