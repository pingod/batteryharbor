# BatteryHarbor 品牌方案（探索稿）

日期：2026-11-18
范围：App 图标、菜单栏 template 图标、README 横幅；主题色提案。

## 调研要点

- macOS 26 的 App 图标是分层 Liquid Glass：背景层 + 前景字形层，系统负责圆角、材质与光影；交付时用 Icon Composer 或分层 PNG，不把阴影/玻璃效果画死在图里（Apple HIG / Icon Composer）。
- 菜单栏图标按 template image 处理：系统只取 alpha，自动适配明暗与「降低透明度」；工作区高度 22pt，圆形视觉尺寸约 16×16pt，2x 资源 32–36px，避免细线（[Bjango: Designing macOS menu bar extras](https://bjango.com/articles/designingmenubarextras/)）。
- 电池类工具普遍用绿/红表示状态，品牌色应避开「状态色」区，选能被 UI 复用的中性主色；开发者工具偏深色底 + 单一高饱和强调色。
- 图标要在 16px 仍可辨认：一个主体、一个动作，不叠加多个符号。

## 三个方向

### A. Beacon 灯塔

一句话：所有电量都在灯塔的守望里。
图形：灯塔塔身就是电池，塔顶灯室发出两道弧形信号波。
气质：夜航、可靠、被照看；暖色主品牌，和常见电量绿形成差异。
配色：Deep Harbor `#0B1B2B` / Beacon Amber `#F2A03D` / Ivory `#F2E8D5` / Sea Teal `#1FB6A6`。
菜单栏字形：灯塔 + 一道右侧信号短划。

### B. Berth 泊位

一句话：每个设备都有自己的泊位。
图形：横向电池轮廓右端开一个「港 mouth」缺口，一块小设备方块正驶入泊位，上方两道同心信号弧。
气质：几何、克制、像系统工具；最容易在 16px 成立。
配色：Ink `#101826` / Harbor Teal `#2FD3A8` / Coral `#FF7A59`。
菜单栏字形：带缺口的电池 + 上方单弧。

### C. Tide 潮汐

一句话：电流像潮水一样汇入港口。
图形：圆形港湾环里，两道浪尖交汇成一道闪电。
气质：动感、年轻、偏能源科技；适合做 UI 动效与渐变强调。
配色：Abyss `#07131F` / Electric Aqua `#37E0C8` / Deep Blue `#1D4ED8`。
菜单栏字形：浪 + 闪电的合并轮廓。

## 交付物

- 3 套 App 图标：每套分别用 `codex/gpt-image-2` 与 `bailian-token-plan/qwen-image-3.0-pro` 各出一版，用于横向对比。
- 3 套菜单栏字形：矢量绘制，导出 18/36px，明暗两条菜单栏预览。
- 3 套 README 横幅：1600×520，真实文字（SF Pro），图标 + 字标 + 一句 tagline。

## 待定

- 主品牌色最终选哪一套。
- 图标是否需要做成 Liquid Glass 分层素材（交付 Icon Composer 前再定）。
- README 横幅是「一夜海港」写实氛围，还是纯几何渐变。