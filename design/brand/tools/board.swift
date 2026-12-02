import AppKit

let base = CommandLine.arguments[1]
let output = CommandLine.arguments[2]

func load(_ name: String) -> NSImage {
    let path = base + "/" + name
    guard let image = NSImage(contentsOfFile: path) else {
        fputs("missing \(path)\n", stderr); exit(1)
    }
    return image
}

func canvas(_ size: NSSize, _ body: () -> Void) -> NSImage {
    let image = NSImage(size: size)
    image.lockFocus()
    NSGraphicsContext.current?.imageInterpolation = .high
    body()
    image.unlockFocus()
    return image
}

func save(_ image: NSImage, _ path: String) {
    guard let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
          let png = rep.representation(using: .png, properties: [:]) else { exit(1) }
    try! png.write(to: URL(fileURLWithPath: path))
}

func text(_ s: String, _ p: NSPoint, _ size: CGFloat, _ weight: NSFont.Weight,
          _ color: NSColor, kern: CGFloat = 0) {
    let attrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: size, weight: weight),
        .foregroundColor: color,
        .kern: kern,
    ]
    (s as NSString).draw(at: p, withAttributes: attrs)
}

func roundRect(_ rect: NSRect, _ radius: CGFloat, _ fill: NSColor, stroke: NSColor? = nil) {
    let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
    fill.setFill(); path.fill()
    if let stroke { stroke.setStroke(); path.lineWidth = 1; path.stroke() }
}

func tinted(_ image: NSImage, _ color: NSColor, _ size: NSSize) -> NSImage {
    let out = NSImage(size: size)
    out.lockFocus()
    image.draw(in: NSRect(origin: .zero, size: size))
    color.set()
    NSRect(origin: .zero, size: size).fill(using: .sourceIn)
    out.unlockFocus()
    return out
}

func drawGlyph(_ image: NSImage, _ rect: NSRect) {
    let side = min(rect.width, rect.height)
    let w = image.size.width, h = image.size.height
    let scale = min(side / w, side / h)
    let dw = w * scale, dh = h * scale
    image.draw(in: NSRect(x: rect.midX - dw / 2, y: rect.midY - dh / 2, width: dw, height: dh))
}

func tag(_ title: String, _ p: NSPoint, _ fg: NSColor, _ bg: NSColor) {
    let attrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: 9, weight: .semibold),
        .foregroundColor: fg,
    ]
    let size = (title as NSString).size(withAttributes: attrs)
    let rect = NSRect(x: p.x, y: p.y - 2, width: size.width + 14, height: 17)
    roundRect(rect, 8, bg)
    (title as NSString).draw(at: NSPoint(x: rect.minX + 7, y: rect.minY + 4), withAttributes: attrs)
}

let page = NSColor(calibratedRed: 0.965, green: 0.965, blue: 0.975, alpha: 1)
let ink = NSColor(calibratedWhite: 0.10, alpha: 1)
let secondary = NSColor(calibratedWhite: 0.44, alpha: 1)
let card = NSColor.white
let border = NSColor(calibratedWhite: 0.89, alpha: 1)
let teal = NSColor(calibratedRed: 0.184, green: 0.827, blue: 0.659, alpha: 1)

struct Version {
    let key: String
    let title: String
    let tagTitle: String
    let tagFg: NSColor
    let tagBg: NSColor
    let note: String
}

let versions = [
    Version(key: "gpt", title: "codex / gpt-image-2", tagTitle: "边缘略糙",
            tagFg: NSColor(calibratedRed: 0.55, green: 0.36, blue: 0.05, alpha: 1),
            tagBg: NSColor(calibratedRed: 0.99, green: 0.95, blue: 0.86, alpha: 1),
            note: "重新生成：轮廓接近，但原图底部有残影（已裁掉）；设备图标整排切分，边缘略糙"),
    Version(key: "qwen", title: "qwen-image-3.0-pro", tagTitle: "原图直出",
            tagFg: NSColor(calibratedRed: 0.05, green: 0.42, blue: 0.30, alpha: 1),
            tagBg: NSColor(calibratedRed: 0.89, green: 0.97, blue: 0.93, alpha: 1),
            note: "App 图标直接使用你选定的原图（零偏差）；设备图标逐张生成，线宽与配色统一"),
]

let deviceNames = ["鼠标", "键盘", "手柄", "耳机", "显示器"]
let deviceKeys = ["mouse", "keyboard", "gamepad", "headset", "display"]

func drawMock(_ x: CGFloat, _ y: CGFloat, _ dark: Bool, _ template: NSImage, _ glyph: NSImage) {
    let width: CGFloat = 560, height: CGFloat = 92
    let bg = dark ? NSColor(calibratedRed: 0.075, green: 0.098, blue: 0.145, alpha: 1) : card
    roundRect(NSRect(x: x, y: y, width: width, height: height), 16, bg,
              stroke: dark ? nil : border)

    let iconBg = dark ? NSColor(calibratedWhite: 1, alpha: 0.07)
                      : NSColor(calibratedRed: 0.93, green: 0.98, blue: 0.96, alpha: 1)
    roundRect(NSRect(x: x + 16, y: y + 24, width: 44, height: 44), 12, iconBg)
    drawGlyph(glyph, NSRect(x: x + 24, y: y + 32, width: 28, height: 28))

    let primary = dark ? NSColor(calibratedWhite: 0.95, alpha: 1) : ink
    let muted = dark ? NSColor(calibratedWhite: 0.62, alpha: 1) : secondary
    text("PRO X Wireless", NSPoint(x: x + 74, y: y + 48), 12, .semibold, primary)
    text("2.4G · 鼠标", NSPoint(x: x + 74, y: y + 30), 9, .regular, muted)

    text("86%", NSPoint(x: x + 468, y: y + 46), 12, .semibold, primary)
    roundRect(NSRect(x: x + 468, y: y + 30, width: 64, height: 7), 3.5,
              dark ? NSColor(calibratedWhite: 1, alpha: 0.16) : NSColor(calibratedWhite: 0.9, alpha: 1))
    roundRect(NSRect(x: x + 468, y: y + 30, width: 55, height: 7), 3.5, teal)

}

let width: CGFloat = 1300, height: CGFloat = 820
let image = canvas(NSSize(width: width, height: height)) {
    page.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()

    text("BatteryHarbor · 品牌资产对比", NSPoint(x: 40, y: 776), 26, .bold, ink, kern: -0.4)
    text("App 图标同一参考图与提示词；设备图标按同一风格描述生成 · 左：GPT · 右：qwen-3.0-pro",
         NSPoint(x: 41, y: 752), 11.5, .regular, secondary)

    for (index, version) in versions.enumerated() {
        let x = 40 + CGFloat(index) * 630

        text(version.title, NSPoint(x: x, y: 712), 14, .semibold, ink)
        tag(version.tagTitle, NSPoint(x: x + 190, y: 712), version.tagFg, version.tagBg)

        load("\(version.key)-app-squircle.png").draw(in: NSRect(x: x, y: 560, width: 150, height: 150))
        text("App 图标 · 1024", NSPoint(x: x, y: 540), 8.5, .regular, secondary)

        let mx = x + 180
        text("菜单栏 · template", NSPoint(x: mx, y: 700), 9, .medium, secondary)
        roundRect(NSRect(x: mx, y: 660, width: 370, height: 36), 8,
                  NSColor(calibratedRed: 0.91, green: 0.91, blue: 0.93, alpha: 1))
        roundRect(NSRect(x: mx, y: 612, width: 370, height: 36), 8,
                  NSColor(calibratedWhite: 0.11, alpha: 1))

        let template = load("\(version.key)-mb72.png")
        tinted(template, ink, NSSize(width: 18, height: 18))
            .draw(in: NSRect(x: mx + 16, y: 669, width: 18, height: 18))
        tinted(template, .white, NSSize(width: 18, height: 18))
            .draw(in: NSRect(x: mx + 16, y: 621, width: 18, height: 18))
        text("18 pt · 浅色 / 深色自动着色", NSPoint(x: mx + 44, y: 671), 9, .regular, secondary)
        text("18 pt · 同一个 template", NSPoint(x: mx + 44, y: 623), 9, .regular,
             NSColor(calibratedWhite: 0.55, alpha: 1))
        text("由 App 图标的字形直接推导，系统只取 alpha", NSPoint(x: mx, y: 592), 8.5, .regular, secondary)

        text("设备图标", NSPoint(x: x, y: 520), 11, .semibold, ink)
        text("5 件 · 与 App 图标同一套线宽与配色", NSPoint(x: x + 62, y: 521), 8.5, .regular, secondary)

        for (i, name) in deviceKeys.enumerated() {
            let cx = x + CGFloat(i) * 120
            roundRect(NSRect(x: cx, y: 392, width: 110, height: 110), 16, card, stroke: border)
            drawGlyph(load("glyph-\(version.key == "gpt" ? "gpt-" : "")\(name).png"),
                      NSRect(x: cx + 18, y: 410, width: 74, height: 74))
            let label = deviceNames[i]
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: 9, weight: .regular),
                .foregroundColor: secondary,
            ]
            let size = (label as NSString).size(withAttributes: attrs)
            (label as NSString).draw(at: NSPoint(x: cx + (110 - size.width) / 2, y: 374),
                                     withAttributes: attrs)
        }

        text(version.note, NSPoint(x: x, y: 348), 8.5, .regular, secondary)

        text("应用内效果", NSPoint(x: x, y: 320), 11, .semibold, ink)
        drawMock(x, 214, false, template, load("glyph-\(version.key == "gpt" ? "gpt-" : "")mouse.png"))
        drawMock(x, 112, true, template, load("glyph-\(version.key == "gpt" ? "gpt-" : "")mouse.png"))
    }

    text("菜单栏图标由同一张 App 图标推导为 template（系统只取 alpha，自动明暗着色）；设备图标为彩色字型，用于卡片内。",
         NSPoint(x: 40, y: 56), 9, .regular, secondary)
}

save(image, output)
print("wrote \(output)")