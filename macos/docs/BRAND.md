# 品牌规范

BatteryHarbor 的视觉语言：**电池是一座港湾，每个设备都有自己的泊位。**

品牌图标自 2026-11 起改为**单色（纯黑 + 纸白）**，不再使用蓝色位图：App 图标是一块**描边电池**，电池内部下方是**实心海面**，一艘**双帆小船**停在浪里；菜单栏用同一构图，18pt 下省略小船，只留电池与海面。所有转角圆润，线帽全圆。

- 1024 母版：`design/brand/final/harbor-monochrome-1024.png`（squircle 半径 22.37%，纸白 `#FFFFFF → #FBFBFB`，近黑 `#050505`）
- 内置图标：`Assets/AppIcon.icns`
- 菜单栏：`Assets/MenuBarIcon.png`（template，只有 alpha）

## 配色

色板以 [BoardUI 颜色变量](https://www.boardui.com/zh-hans/components/color) 的 neutral 层级与语义反馈色为底，强调色换成 BoardUI 的四个 accent。所有颜色都通过 `HarborColor` / `ThemePalette` 取用，视图里不写硬编码色值。

| 角色 | 色值 | 用途 |
| --- | --- | --- |
| Canvas | `#F4F5F7` / 深色 `#121214` | 页面底色 |
| Surface | `#FFFFFF` / 深色 `#202024` | 内容卡、设置组 |
| Surface subtle | `#F7F8FA` / 深色 `#26262B` | 内嵌控件底 |
| Ink | `#121212` / 深色 `#F5F5F5` | 标题与关键数字 |
| Secondary | `#5C5C5C` / 深色 `#A8A8A8` | 说明文字 |
| Tertiary | `#8A8A8E` / `#8A8A8E` | 弱提示、计数 |
| Hairline | 黑 8% / 白 14% | 1px 分隔与描边 |
| Harbor Blue | `#437EF7`（深色 `#8DB2FF`） | 默认主题、选中态、交互强调 |
| Lagoon | `#1BB4CE` | 潟湖青主题 |
| Coral | `#E34798` | 珊瑚粉主题（不是警告橙） |
| Iris | `#8554F6` | 暮光紫主题 |
| Battery Low（橙） | `#B26800` / 深色 `#F0A93B` | 20–60%，不随主题 |
| Battery Critical（红） | `#CF0100` / 深色 `#FF6B6B` | < 20%，不随主题 |
| Battery Healthy（绿） | `#009040` / 深色 `#55BA82` | > 60%；也用于充电、授权正常、健康状态点 |

规则：

- **电量三档固定为红 / 橙 / 绿**：`< 20%` 红、`20–60%` 橙、`> 60%` 绿。数字、进度条、hero 圆环与「平均 / 最低电量」统一走这套语义色；主题强调色不再表示电量。
- 主题色只负责选中态、交互强调与设备图标；低电、严重低电、充电、权限失败等语义色固定，避免主题把警告吞掉。
- 珊瑚粉与严重低电红同属暖色，实施时用更深的 critical 红，并保留文案与图形提示，不只靠色相区分。
- 图标是单色线性语言：设备 PNG 以 template 渲染，由 `ThemePalette` 着色；不再内置 Harbor Blue 位图色。
- 深色模式 accent 自动提亮（`Color.adaptive`），内容卡与 Canvas 至少保留一档明度差。

## 液态玻璃与内容卡

材质分两层，不再一律用玻璃：

- **功能层（玻璃）**：侧栏、菜单栏面板、概览 hero、浮动按钮与布局切换器。它们需要“浮在背景上”，
  所以保留材质 + 渐变描边 + 顶部高光。
- **内容层（纸感）**：设备行、设备卡、显示器卡、设置分组卡。用 `harborCard` →
  material + 强覆盖（浅色 0.72 / 深色 0.56，壁纸下 0.66 / 0.52）+ hairline 描边 + 轻阴影，
  不再叠渐变描边与高光。理由：HIG 明确不要在内容层用 Liquid Glass；系统设置实测正文区也是纯色卡片。
  深色页因此不再退化成灰塑料。

玻璃分三层：背景 → 材质（模糊 + tint）→ 高光 / 描边 / 阴影。只用在需要“浮起来”的层：

- 主窗口：概览 hero、浮动按钮与侧栏走玻璃（`harborGlass`）；内容卡走纸感（`harborCard`），见上一节。顶部的「重新扫描 / 刷新全部」与布局切换器用接近实色的 surface + 阴影，任何壁纸下都保持可读。
- 菜单栏面板：整个面板是一块玻璃；macOS 26 直接使用 `NSGlassEffectView(.regular)`，SwiftUI 内容保持透明，让桌面颜色真正透上来；14/15 回退 `NSVisualEffectView`（`.hudWindow` + behind-window）。面板 26pt 连续圆角、无箭头、无边框窗口，贴菜单栏下方 8pt。**不要再在 SwiftUI 内容里叠一层 material + 表面色**，那会把玻璃压成不透明的浅灰卡片。
- 尊重“降低透明度 / 提高对比度 / 减少动态”，三条分支都要真的实现：
  - **减少动态**：页面切换退化为纯淡入（`.opacity`），设备行错峰入场、圆环扫描、数字滚动、开关/段控弹簧、充电闪电呼吸全部关掉。
  - **降低透明度**：`harborCard` 与 `harborGlass` 改实色 surface，侧栏从 `NSVisualEffectView` 换成实色。
  - **提高对比度**：卡片描边换 `hairlineStrong` 并加粗到 1.5pt，玻璃渐变描边同步提亮，设置行分隔线加粗。
- 离屏截图强制走材质分支（原生玻璃无法被 `cacheDisplay` 合成），并按实测覆盖度近似真机观感。
- **壁纸模式反色规则**：文字颜色跟着「背景的实际明度」走，而不是「有没有图」。`AppearanceStore`
  用 12×12 网格采样图片亮度，再乘上暗度得到有效亮度；> 0.40 判为浅色背景（深色文字），否则深色背景
  （白字）。页面标题、分组标题、分区标题、页脚统一读 `harborInk` 环境值（`standard` /
  `onLightBackdrop` / `onDarkBackdrop` 三套），浅色背景配白色描边光晕、深色背景配黑色阴影。
  卡片内部的文字仍跟随系统外观，与卡片底色一致。

### 菜单栏面板

- 宽度 368pt，高度按内容自适应（约 424pt 起，最多 560pt，超出滚动）；头部 → 在线/总数 + 需要充电 → 分组设备 → 底部主界面/设置/退出。
- 顶部不再显示平均电量 / 系统映射。左侧是 `在线数/总数`（含显示器），右侧是低于阈值的设备数；阈值默认 20%，可在「通用设置 → 菜单栏面板」改 10 / 15 / 20 / 25 / 30。
- 设备行第二行以时间开头：`17:34 更新`；接收器在线但设备没有信号时显示 `接收器在线 · 25 小时无信号`；接收器断开时显示 `接收器未连接`；均按离线排序。没有读数时只显示 `尚未读取`。
- AirPods / Beats 在第二行直接显示 `L 100% · R 100% · 盒 86%`，百分比取三者最低值；在线/离线都保留这行。离线设备在同组内排在线设备之后（主窗口与面板共用 `DeviceOrder`）。
- 面板显示范围可选「全部设备」（默认）或「仅在线」；只过滤列表，顶部计数与充电提醒仍按全部设备统计。
- **只显示电量**：2.4G / 蓝牙行没有系统映射开关；映射统一回主界面。显示器保留亮度 / 音量（紧凑的竖向小滑块）。
- 打开/关闭是**一块整体的动效**：窗口 alpha 与玻璃表面的缩放共用同一条曲线（0.24s 进 / 0.16s 出），内部内容没有独立的淡入或弹簧动画，不会出现“卡片先展开、内容后浮现”的两段感。点外部、Esc、失焦或点主界面都会收起。

## 设置页（外观与主题 / 通用设置）

两页共用一套度量，不再各写各的；设备页也从 9pt 说明升到同一套阶梯（设备行 13 / 11 / 10.5，行高 68）：

| 角色 | 字号 / 高度 | 说明 |
| --- | --- | --- |
| 页标题 | 26 bold | `HarborType.pageTitle`，副标题 11.5 |
| 节标题 | 13 semibold | 右侧可带一句 10.5 的说明 |
| 行标题 | 13 medium | `HarborSettingsRow` |
| 行说明 | 11 | 不再出现 9pt；说明文字下限 10pt |
| 胶囊 / 控件标签 | 10.5 | 段控、popup、状态胶囊统一 |
| 行高 | 58（设置行）/ 68（设备行） | 标题 + 说明两行 |
| 节间距 | 22 | 卡片圆角 14 |
| 控件高度 | 26 | 段控与 popup 同高；行内小按钮 24 |
| 页头控件 | 30 | 「恢复默认」「刷新全部」「重新扫描」与段控外框同高（`HarborType.headerControlHeight`） |

- **控件语言**：2–4 个选项用 `HarborSegmented`（自绘、带滑动选中），长列表用 `HarborPopup`（原生菜单、闭合态自绘），开关用 `HarborSwitch`。不再混用原生 popup 与原生分段。
- **外观页两种结构**：`预览优先`（默认，顶部一扇 `HarborMiniWindow` 实时预览 + 主题色/壁纸/布局三块）与 `精简`（一行一项，系统设置式）。页头右侧的分段开关切换，写入 `Preferences.appearancePageStyle`。
- **主题色**：四个预设圆点 + 8 个策展色 + 系统取色器，右侧整窗预览；低电琥珀与严重低电红不跟随主题，文案常驻。
- **壁纸**：无壁纸 / 晨雾 / 深海 / 沙丘 / 极夜 / 自己的图片 六格画廊；启用后同一张卡里出现模糊与暗度滑杆。内置壁纸写入 `Preferences.backgroundWash`，与图片互斥。
- **外观模式**：跟随系统 / 浅色 / 深色，写 `NSApp.appearance` 并持久化到 `Preferences.appearanceMode`。
- **权限**：三态（未确定 / 被拒绝 / 已授权）+ 行内动作 + 节标题右侧「n/2 已就绪」；不再用一行「重新请求权限」一次弹三个框。
- **关于**：单行（图标 + 名称 / 版本 + 本地徽章 + 更新日志 + 源码），不再两张卡撑页尾。
- **「登录时启动」默认开启**：`Preferences.autoStart` 在键不存在时返回 true，首次启动即登记登录项；
  开关绑定的是「用户意图」，点击立刻落盘并回读 `SMAppService` 真实状态，因此不会出现点了没反应。
  需要批准或当前副本不在「应用程序」文件夹时，说明文字转琥珀色并在行内出现「打开系统设置」。

离屏渲染：`cacheDisplay` 无法合成材质与原生玻璃，`harborMaterialOnly` 分支用实测填充（深色 0.60 / 浅色 0.82，壁纸模式下 0.88 / 0.92）近似真机观感；否则深色截图会退化成灰塑料。

## 设备状态与操作

- 两个独立状态：`connected` 是接收器 / 主机的连接，`fresh` 是设备最近是否上报。`DeviceOrder.isOnline` 要求两者同时成立（显示器只看 `connected`）。
- 离线文案由 `DeviceOrder.offlineState` 统一生成：接收器在线、设备离线时说明「25 小时没有收到信号 · 上次 22:58」；接收器断开时说明「接收器未连接」；避免把「接收器插着」误判成设备在线。
- 右键设备：重命名、重新读取、映射到系统电量（仅 2.4G 接收器设备）、删除。
- **系统映射放在哪**：映射是「这台设备要不要发布到系统电量」的偏好，不是一个读数。原先每行都摆一个
  开关，等于每行都多一个像设置项的控件，所以改成三选一的设计开关 `MappingAffordance`：
  `.menu`（当前默认）行尾只留一枚状态徽标 —— 已映射是绿色 `battery.100percent.bolt`，未映射是淡描边，
  切换放进右键菜单；`.icon` 同位置换成带底框的图标开关，一次点击切换；`.actions` 行尾收成一簇
  操作（映射胶囊 + 刷新 + 更多），悬停才提亮。蓝牙设备不参与映射，因此没有这一列。
- **分组刷新**：显示器 / 2.4G / 蓝牙 三个分组标题右侧各有一个刷新按钮（`HarborSectionActionButton`），
  对应三套完全不同的数据源（DDC、HID 接收器、CoreBluetooth），不必滚回页头去点「刷新全部」。重命名只改显示名，写入 `DeviceDisplayNames`；删除把稳定 ID 与“删除时是否在线”写入 `DeletedDevices`，列表立即隐藏，并关闭该设备的系统电量映射。
- 「重新扫描」只恢复“删除时在线、扫描时仍在线”的设备；删除时已离线的设备不会被扫描复活，而是在下一次真正连接时自动出现。重命名保留。删除确认框里按设备当前状态写明对应结果。
- AirPods 与 Beats 来自 `system_profiler SPBluetoothDataType -json`（左 / 右 / 盒字段），每 60 秒和手动刷新时更新；iPhone / Apple Watch 不提供电池字段，因此不显示。

## 应用内壁纸与动效

### 四款内置壁纸

四款是**成片**，不是画出来的渐变：晨雾（珍珠丝缎）、深海（青玻璃）、沙丘（雾中沙脊）、
极夜（极光雪原）。前两款与最后一款由生图模型出画面（Qwen Image 3.0 Pro / Gemini 3 Pro Image），
沙丘是水墨方向（GPT Image 2），四张来自三个模型，靠一条统一调色管线洗成一套。

**调色管线**（`design/wallpaper-directions/grade.swift`，可复现）：Lanczos 放大到 2560×1707 →
曝光 / 对比 / 饱和 → 通道级白平衡（浅色两款暖 +2%、深色两款冷 −1.4%）→ 胶片曲线（黑位抬到
0.020–0.028、白位滚到 0.970–0.986）→ 高光光晕（26px 模糊回叠 28%）→ 暗角 0.24–0.46 →
确定性胶片颗粒（soft-light 1.6–2.1%）→ 微对比（unsharp 2.2 / 0.42）。**黑位与高光滚降是四张能
成为一套的关键**：真实胶片不会到纯黑纯白，抬黑之后四张的「空气感」才一致。

**资产**：`Sources/BatteryHarbor/Resources/Wallpapers/wallpaper-<wash>.heic`（2560×1707，q0.85）与
`wallpaper-<wash>-thumb.heic`（640×400，1.4× 中心裁切，给 100×62 的画廊格用）。八张合计 1.3 MB。
`HarborWashAssets` 懒加载并缓存：只有当前选中的壁纸会读全尺寸图，画廊只读缩略图。

**回退**：`swift build` 出来的裸二进制没有 bundle 资源，`HarborWashArtwork` 会自动退回
程序化绘制（`baseGradient` + `blooms` + 构图 + 暗角 + 颗粒），保证开发态不空屏。

- **明度**：`BackgroundWash.nominalLuminance` 记录四张的实测均值（0.73 / 0.12 / 0.78 / 0.31），
  乘上用户设的暗度得到有效亮度，> 0.40 判浅色（深字 + 白色光晕），否则白字 + 黑阴影。
  所以把浅色壁纸的暗度拉到 0.7 时，界面会自动翻成白字。
- **模糊与暗度对内置壁纸同样生效**：`HarborWashBackground` 现在接受 blur / dim，带 overscan
  防止大模糊时窗口边缘发虚。默认暗度 `Preferences.backgroundDimDefault = 0.18`（成片已经压过，
  不需要再盖 30%）。

- 侧栏跟随壁纸：有壁纸时侧栏不再用 `NSVisualEffectView`（它采样的是窗口背后的桌面，会把壁纸压成灰），
  改成一层着色片 —— 浅色背景 `white 0.55`、深色背景 `black 0.42`，颜色随背景明度切换，所以沙丘的
  侧栏是暖奶油色、深海的是冷墨蓝。
- **卡片在有壁纸时加厚**：`harborOnBackdrop` 为真时 `harborCard` 的覆盖度提到 0.80 / 0.84
  （玻璃 0.32 / 0.36）。深色模式下浅色壁纸不再把卡片洗成灰汤。
- 自定义图片：外观页选图，复制到 `~/Library/Application Support/BatteryHarbor/Background.<ext>`，
  路径与模糊 / 暗度写入 `UserDefaults`；原图移动或删除不影响。`HarborCustomBackground` 负责
  `scaledToFill`、模糊、暗度和品牌色渐变。
- 页头可读性：有壁纸时在标题区叠一层 148pt 的柔光（浅色背景白色 0.42 / 深色背景黑色 0.42），
  保证任何图片下标题都有对比度。
- 动效统一在 `HarborMotion`，以 macOS 的 0.25s 为基准：`value` 0.25s（主题、壁纸、布局、分组等值变化）、`hover` 0.16s（悬停）、`selection` 0.26 spring（选中、开关、段控、列表重排）、`page` 0.30 spring（页面切换）。侧栏选中块用 `matchedGeometryEffect` 滑动，电量数字用 `contentTransition(.numericText())`，圆环有自己的弹簧。
- 颜色：`harborAmber = #FF9801`（数字 / 环 / 进度），`harborAmberText = #C46A00`（浅色面上的小号警告文字，深色模式 #FFB340）；红色 / 绿色不变。

## 布局

- 主窗口 1000×800（最小 920×640），侧栏 218pt，内容区 26pt 边距、17pt 模块间距。
- 概览：接入情况 hero（设备数 / 平均电量 / 系统映射 / 最低电量 / 圆环）→ 显示器 → 2.4G → 蓝牙。
- 侧栏「工作台」= 概览 + 动态分组。按连接方式：2.4G 设备 / 蓝牙设备 / 显示器；按设备类型：鼠标 / 键盘 / 耳机 / 手柄…，只显示非空分组，并按设备数量从多到少排列。「全部设备」页已移除，避免和概览重复；分组方式在「通用设置 → 侧栏分组」切换并持久化。
- 设备布局：列表（默认）或卡片；两种模式共用同一套 `UIDevice` 和操作，切换只为展示服务。
- 图标底 12% accent 的 squircle，设备行 64pt，卡片 15pt 圆角；数字用等宽数字字体。

## 图标

| 文件 | 用途 |
| --- | --- |
| `Assets/AppIcon.icns` | App 图标，含 16–1024 全尺寸 |
| `design/brand/final/harbor-monochrome-1024.png` | 1024 母版（icns 的再生成源） |
| `design/brand/final/reference-2026-11.png` | 定稿参考图（描边电池 + 实心海面 + 双帆小船） |
| `Assets/MenuBarIcon.png` | 菜单栏 template，72×72（18pt @4x） |
| `Assets/DeviceIcons/*.png` | 9 个设备类别字形，256×256，线性 Harbor Blue |
| `design/brand/device-icons/*.svg` | 设备图标矢量源（24 格） |

App 图标与主题色无关：它只使用纸白底与近黑字形，放到浅色/深色 Dock、Finder、面板头部都成立。主题里的 Harbor Blue / Lagoon / Coral / Iris 仍然只作用于应用内 UI。

### 菜单栏

- **15.5 × 8.5pt 的可见墨迹**（画布 18pt），template image：系统只取 alpha，浅色/深色自动着色，不需要两套资源。
- 结构：横向电池轮廓 + 右端端子 + 下半部实心海面带波浪顶边。线宽 1.4pt。18pt 下船会糊成一个点，因此菜单栏版本省略船，只保留电池与海面。
- 设计稿：`design/brand/icons/menubar/menu-plain-72.png`（上线稿）与 `menu-boat-72.png`（带船对照）；`menu-proof.png` 含浅色/深色 2× 实际尺寸。这些是本地设计源，不随仓库分发，可由 `menubar.swift` 重新生成。
- 类别图标在菜单栏里不使用彩色版本。

### 设备类别

设备图标采用**线性语言**：24 格坐标系、1.4 线宽（约为图标本体的 11%）、圆头圆角。源文件是单色线性 PNG；`DeviceGlyph` 用 `.renderingMode(.template)` 渲染，由当前主题着色，因此同一套资源能覆盖四套主题和深色模式。几何参考 [Lucide](https://lucide.dev)（ISC 许可）的设备图标，并按项目线宽重绘；每个图标只保留必要结构（鼠标的顶边连线与滚轮、键盘两行键位、手柄十字键加两点、耳机头梁加耳罩、显示器支架）。

`DeviceIcon` 把类别映射到资源，未知类别回退到 SF Symbol：

| 类别 | 资源 |
| --- | --- |
| Mouse | `mouse` |
| Keyboard | `keyboard` |
| Display | `display` |
| Gamepad | `gamepad` |
| Headset / Headphones / Audio | `headset` |
| Speaker | `speaker` |
| Camera | `camera` |
| Trackpad | `trackpad` |
| Receiver / System | `dongle` |

## 再生成

```sh
# 矢量母版（1024，含帆船）
swift design/brand/tools/appicon.swift master design/brand/final/harbor-monochrome-1024.png

# 逐尺寸渲染图标集（≥128px 带帆船，≤64px 只留潮线）→ icns
swift design/brand/tools/appicon.swift iconset design/brand/final/AppIcon.iconset
iconutil -c icns design/brand/final/AppIcon.iconset -o Assets/AppIcon.icns

# 菜单栏 template（72 / 36 px）与光学尺寸对比板
swift design/brand/tools/menubar.swift design/brand/icons/menubar
cp design/brand/icons/menubar/menu-plain-72.png Assets/MenuBarIcon.png

# README 截图（在图形会话中；加 --offscreen 可脱离窗口渲染，滑块与玻璃改用静态绘制）
# $APP --snapshot-demo /tmp/batteryharbor-main-window.png --scene full --size 1000x800
# $APP --snapshot-panel-demo docs/assets/status-panel.png
# $APP --theme lagoon --layout cards --snapshot-demo docs/assets/main-window-cards.png --section devices
# $APP --snapshot-demo docs/assets/appearance.png --section appearance --size 1000x820
#
# themes.png / wallpapers.png 是拼版：先用 --theme / --wash 出四张 920x690（或 1000x800）
# 的单图，再按 20px 外边距、20px 间隔拼成 2x2（带主题名）与横排（带标题与壁纸名）。

# README 横幅与展示板
cd design/brand
swiftc -module-cache-path /tmp/mc -O tools/render.swift -o tools/render
./tools/render hero hero/harborblue-mono.png final/harbor-monochrome-1024.png harborblue \
  "Every battery, one harbor." "2.4G · Bluetooth · DDC · macOS menu bar"
sips -z 520 1600 hero/harborblue-mono.png --out ../../docs/assets/hero.png
```

`design/brand/tools/appicon.swift` 负责母版、iconset 与对比板；`menubar.swift` 负责菜单栏字形和 2× 光学尺寸板。两者都输出精确像素尺寸，不依赖屏幕缩放。

## 设计过程

- 三个方向（Beacon / Berth / Tide）与取舍见 `design/brand/BRIEF.md`。
- 2026-11 的单色改版：先用 `codex/gpt-image-2` 出了四个方向（实心电池 + 港湾水面/帆船、舷窗帆船、灯塔电池、泊位口），再用 `qwen-image-3.0-pro` 与 `wan2.7-image-pro` 复刻「电池 + 水面 + 帆船」。
- 定稿以参考图 `design/brand/final/reference-2026-11.png` 为准：**描边电池 + 实心海面 + 双帆小船**（属于 qwen / wan 的线框家族，而不是 GPT 的实心剪影）。
- 定稿用矢量重画（`appicon.swift` 的 `vectorIcon`），每个尺寸独立渲染：64px 及以上保留小船，32 / 16px 省略；菜单栏 18pt 同样省略小船。生成稿只用于方向对比，留在本地 `design/brand/icons/`（不随仓库分发）。

## 参考

- [Apple：使用图标制作器创建 App 图标](https://developer.apple.com/cn/documentation/xcode/creating-your-app-icon-using-icon-composer)
- [Bjango：Designing macOS menu bar extras](https://bjango.com/articles/designingmenubarextras/)