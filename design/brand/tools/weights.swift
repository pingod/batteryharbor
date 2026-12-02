import AppKit

let base = CommandLine.arguments[1]
let output = CommandLine.arguments[2]

func load(_ name: String) -> NSImage {
    guard let image = NSImage(contentsOfFile: base + "/" + name) else {
        fputs("missing \(name)\n", stderr); exit(1)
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

let page = NSColor(calibratedRed: 0.965, green: 0.965, blue: 0.975, alpha: 1)
let ink = NSColor(calibratedWhite: 0.10, alpha: 1)
let secondary = NSColor(calibratedWhite: 0.44, alpha: 1)
let cardLight = NSColor(calibratedRed: 0.965, green: 0.972, blue: 0.984, alpha: 1)
let cardDark = NSColor(calibratedRed: 0.055, green: 0.078, blue: 0.118, alpha: 1)
let border = NSColor(calibratedWhite: 0.89, alpha: 1)

struct Weight {
    let stroke: Int
    let name: String
    let note: String
}

let weights = [
    Weight(stroke: 16, name: "线宽 16 · 约 8%", note: "轻，接近系统细线；28pt 以下偏弱"),
    Weight(stroke: 20, name: "线宽 20 · 约 10%", note: "均衡：26pt 清楚，放大也不显笨"),
    Weight(stroke: 24, name: "线宽 24 · 约 12%", note: "最稳，接近 SF Symbols 的 Medium"),
]

let width: CGFloat = 1400, height: CGFloat = 720
let image = canvas(NSSize(width: width, height: height)) {
    page.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()

    text("应用内图标 · 线性 · 三档线宽", NSPoint(x: 40, y: 664), 26, .bold, ink, kern: -0.4)
    text("同一套形状与单色，只变线宽；右侧是 26pt 的实际大小（浅色 / 深色卡片）。",
         NSPoint(x: 41, y: 640), 11.5, .regular, secondary)

    for (index, weight) in weights.enumerated() {
        let top = 580 - CGFloat(index) * 170

        text(weight.name, NSPoint(x: 40, y: top - 26), 15, .semibold, ink)
        text(weight.note, NSPoint(x: 40, y: top - 48), 9, .regular, secondary)

        load("L\(weight.stroke)-row.png").draw(in: NSRect(x: 300, y: top - 150, width: 600, height: 152))

        roundRect(NSRect(x: 960, y: top - 120, width: 400, height: 62), 14, cardLight, stroke: border)
        load("L\(weight.stroke)-row.png").draw(in: NSRect(x: 1070, y: top - 114, width: 180, height: 46))
        text("浅色 · 26 pt", NSPoint(x: 972, y: top - 98), 8, .regular, secondary)

        roundRect(NSRect(x: 960, y: top - 52, width: 400, height: 62), 14, cardDark)
        load("L\(weight.stroke)-row.png").draw(in: NSRect(x: 1070, y: top - 46, width: 180, height: 46))
        text("深色 · 26 pt", NSPoint(x: 972, y: top - 30), 8, .regular,
             NSColor(calibratedWhite: 0.55, alpha: 1))
    }

    text("选定线宽后按同一规则重画 9 个设备图标：单色 Harbor Blue、圆头圆角、每个图标最多 3 个部件。",
         NSPoint(x: 40, y: 40), 9, .regular, secondary)
}

save(image, output)
print("wrote \(output)")