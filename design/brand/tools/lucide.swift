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

let labels = ["鼠标", "键盘", "手柄", "耳机", "显示器"]
let centers: [CGFloat] = [110, 310, 510, 710, 910]

let width: CGFloat = 1400, height: CGFloat = 860
let image = canvas(NSSize(width: width, height: height)) {
    page.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()

    text("应用内图标 · 线性 · 线宽 20", NSPoint(x: 40, y: 800), 26, .bold, ink, kern: -0.4)
    text("单色 Harbor Blue、圆头圆角；几何参考 Lucide 的 24 格线性体系，按 10% 线宽重画。",
         NSPoint(x: 41, y: 776), 11.5, .regular, secondary)

    load("R-row1.png").draw(in: NSRect(x: 200, y: 580, width: 800, height: 203))
    for (i, label) in labels.enumerated() {
        let x = 200 + centers[i] * (800.0 / 1024.0)
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 9, weight: .regular),
            .foregroundColor: secondary,
        ]
        let size = (label as NSString).size(withAttributes: attrs)
        (label as NSString).draw(at: NSPoint(x: x - size.width / 2, y: 560), withAttributes: attrs)
    }

    load("R-row2.png").draw(in: NSRect(x: 300, y: 350, width: 640, height: 162))
    let secondLabels = ["dongle", "音箱", "摄像头", "触控板"]
    let secondCenters: [CGFloat] = [212, 412, 612, 812]
    for (i, label) in secondLabels.enumerated() {
        let x = 300 + secondCenters[i] * (640.0 / 1024.0)
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 9, weight: .regular),
            .foregroundColor: secondary,
        ]
        let size = (label as NSString).size(withAttributes: attrs)
        (label as NSString).draw(at: NSPoint(x: x - size.width / 2, y: 330), withAttributes: attrs)
    }

    roundRect(NSRect(x: 100, y: 236, width: 1200, height: 68), 16, cardLight, stroke: border)
    load("R-row9.png").draw(in: NSRect(x: 490, y: 246, width: 420, height: 50))
    text("浅色卡片 · 26 pt", NSPoint(x: 116, y: 256), 8.5, .regular, secondary)

    roundRect(NSRect(x: 100, y: 150, width: 1200, height: 68), 16, cardDark)
    load("R-row9.png").draw(in: NSRect(x: 490, y: 160, width: 420, height: 50))
    text("深色卡片 · 26 pt", NSPoint(x: 116, y: 170), 8.5, .regular,
         NSColor(calibratedWhite: 0.55, alpha: 1))

    text("九个图标：鼠标、键盘、手柄、耳机、显示器、dongle、音箱、摄像头、触控板。",
         NSPoint(x: 100, y: 104), 9, .regular, secondary)
    text("几何来自 Lucide（ISC），按 Harbor Blue 与统一线宽重绘。",
         NSPoint(x: 40, y: 40), 8.5, .regular, secondary)
}

save(image, output)
print("wrote \(output)")