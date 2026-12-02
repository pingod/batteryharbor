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

func hex(_ value: UInt32) -> NSColor {
    NSColor(calibratedRed: CGFloat((value >> 16) & 0xFF) / 255,
            green: CGFloat((value >> 8) & 0xFF) / 255,
            blue: CGFloat(value & 0xFF) / 255, alpha: 1)
}

let page = NSColor(calibratedRed: 0.965, green: 0.965, blue: 0.975, alpha: 1)
let ink = NSColor(calibratedWhite: 0.10, alpha: 1)
let secondary = NSColor(calibratedWhite: 0.44, alpha: 1)
let border = NSColor(calibratedWhite: 0.89, alpha: 1)

struct Scheme {
    let key: String
    let name: String
    let tagline: String
    let primary: NSColor
    let low: NSColor
    let critical: NSColor
}

let lowColor = hex(0xFFB020)
let criticalColor = hex(0xFF453A)

let schemes = [
    Scheme(key: "blue", name: "Harbor Blue", tagline: "冷静、像系统自带工具；主色只做识别，不抢状态色",
           primary: hex(0x6E9BFF), low: lowColor, critical: criticalColor),
    Scheme(key: "silver", name: "Graphite", tagline: "几乎无彩色，最克制；只有电量状态带颜色",
           primary: hex(0x8C97A8), low: lowColor, critical: criticalColor),
    Scheme(key: "lilac", name: "Lilac", tagline: "品牌感强、偏年轻；深色下最通透",
           primary: hex(0xA79BFF), low: lowColor, critical: criticalColor),
    Scheme(key: "teal", name: "Harbor Teal", tagline: "保留原来的青绿方向，去掉珊瑚色，只留一种主色",
           primary: hex(0x45D6C4), low: lowColor, critical: criticalColor),
]

let devices = ["mouse", "keyboard", "gamepad", "headset", "display", "dongle", "speaker", "camera", "trackpad"]

let width: CGFloat = 1300, height: CGFloat = 900
let image = canvas(NSSize(width: width, height: height)) {
    page.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()

    text("图标配色方案", NSPoint(x: 40, y: 856), 26, .bold, ink, kern: -0.4)
    text("设备图标统一使用主色；电量状态单独用色（满电 = 主色，低电琥珀，严重红）",
         NSPoint(x: 41, y: 832), 11.5, .regular, secondary)

    for (index, scheme) in schemes.enumerated() {
        let top = 800 - CGFloat(index) * 180

        text(scheme.name, NSPoint(x: 40, y: top - 24), 14, .semibold, ink)
        text(scheme.tagline, NSPoint(x: 40, y: top - 42), 8.5, .regular, secondary)

        let chips: [(String, NSColor, String)] = [
            ("主色", scheme.primary, "\(scheme.primary.hexString)"),
            ("低电", scheme.low, "\(scheme.low.hexString)"),
            ("严重", scheme.critical, "\(scheme.critical.hexString)"),
        ]
        for (i, chip) in chips.enumerated() {
            let x = 40 + CGFloat(i) * 110
            let dot = NSRect(x: x, y: top - 74, width: 10, height: 10)
            chip.1.setFill()
            NSBezierPath(ovalIn: dot).fill()
            text(chip.0, NSPoint(x: x + 16, y: top - 74), 8.5, .medium, ink)
            text(chip.2, NSPoint(x: x + 46, y: top - 74), 8.5, .regular, secondary)
        }

        load("scheme-\(scheme.key)-app.png").draw(in: NSRect(x: 380, y: top - 150, width: 100, height: 100))
        text("App 图标", NSPoint(x: 380, y: top - 164), 8, .regular, secondary)

        for (i, device) in devices.enumerated() {
            let x = 520 + CGFloat(i) * 50
            drawGlyph(tinted(load("glyph-\(device).png"), scheme.primary, NSSize(width: 42, height: 42)),
                      NSRect(x: x, y: top - 140, width: 42, height: 42))
        }
        text("9 个设备字形统一主色", NSPoint(x: 520, y: top - 156), 8, .regular, secondary)

        let template = load("qwen-mb72.png")
        roundRect(NSRect(x: 980, y: top - 60, width: 250, height: 22), 6,
                  NSColor(calibratedRed: 0.91, green: 0.91, blue: 0.93, alpha: 1))
        roundRect(NSRect(x: 980, y: top - 86, width: 250, height: 22), 6,
                  NSColor(calibratedWhite: 0.11, alpha: 1))
        tinted(template, ink, NSSize(width: 15, height: 15))
            .draw(in: NSRect(x: 990, y: top - 56, width: 15, height: 15))
        tinted(template, .white, NSSize(width: 15, height: 15))
            .draw(in: NSRect(x: 990, y: top - 82, width: 15, height: 15))
        text("菜单栏 template", NSPoint(x: 1010, y: top - 54), 8, .regular, secondary)
        text("浅色 / 深色自动着色", NSPoint(x: 1010, y: top - 80), 8, .regular,
             NSColor(calibratedWhite: 0.55, alpha: 1))

        let states: [(String, NSColor, CGFloat)] = [
            ("满电 100%", scheme.primary, 1.0),
            ("低电 20%", scheme.low, 0.2),
            ("严重 5%", scheme.critical, 0.05),
        ]
        for (i, state) in states.enumerated() {
            let y = top - 112 - CGFloat(i) * 18
            text(state.0, NSPoint(x: 980, y: y), 8, .regular, secondary)
            roundRect(NSRect(x: 1060, y: y + 1, width: 80, height: 5), 2.5,
                      NSColor(calibratedWhite: 0.9, alpha: 1))
            roundRect(NSRect(x: 1060, y: y + 1, width: max(4, 80 * state.2), height: 5), 2.5, state.1)
        }

        border.setStroke()
        let line = NSBezierPath()
        line.move(to: NSPoint(x: 40, y: top - 172))
        line.line(to: NSPoint(x: 1260, y: top - 172))
        line.lineWidth = 1
        line.stroke()
    }

    text("绿色不再出现在图标里；满电使用主色，低电与严重才切换到琥珀 / 红。",
         NSPoint(x: 40, y: 40), 9, .regular, secondary)
}

save(image, output)
print("wrote \(output)")

extension NSColor {
    var hexString: String {
        let r = Int(round(redComponent * 255))
        let g = Int(round(greenComponent * 255))
        let b = Int(round(blueComponent * 255))
        return String(format: "#%02X%02X%02X", r, g, b)
    }
}