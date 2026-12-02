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

func drawRow(_ image: NSImage, _ rect: NSRect) {
    image.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1)
}

let page = NSColor(calibratedRed: 0.965, green: 0.965, blue: 0.975, alpha: 1)
let ink = NSColor(calibratedWhite: 0.10, alpha: 1)
let secondary = NSColor(calibratedWhite: 0.44, alpha: 1)
let cardLight = NSColor(calibratedRed: 0.965, green: 0.972, blue: 0.984, alpha: 1)
let cardDark = NSColor(calibratedRed: 0.055, green: 0.078, blue: 0.118, alpha: 1)
let border = NSColor(calibratedWhite: 0.89, alpha: 1)

struct Language {
    let key: String
    let name: String
    let tagline: String
}

let languages = [
    Language(key: "A", name: "A · 实心块", tagline: "整块填充，细节用负空间挖出来"),
    Language(key: "B", name: "B · 双色", tagline: "同一色相两档，细节只用浅色块"),
    Language(key: "C", name: "C · 单线", tagline: "只留一条粗轮廓，内部零细节"),
]

let labels = ["鼠标", "键盘", "手柄", "耳机", "显示器"]
let centers: [CGFloat] = [43, 129, 215, 301, 387]

let width: CGFloat = 1400, height: CGFloat = 700
let image = canvas(NSSize(width: width, height: height)) {
    page.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()

    text("应用内图标 · 三套语言", NSPoint(x: 40, y: 644), 26, .bold, ink, kern: -0.4)
    text("都是同一套设备与同一主色；差别只在「怎么画」。看大图，也看下面 26pt 的实际大小。",
         NSPoint(x: 41, y: 620), 11.5, .regular, secondary)

    for (index, language) in languages.enumerated() {
        let x = 40 + CGFloat(index) * 460

        text(language.name, NSPoint(x: x, y: 580), 15, .semibold, ink)
        text(language.tagline, NSPoint(x: x, y: 560), 9, .regular, secondary)

        let row = load("\(language.key)-row.png")
        drawRow(row, NSRect(x: x, y: 440, width: 440, height: 112))

        for (i, label) in labels.enumerated() {
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: 8.5, weight: .regular),
                .foregroundColor: secondary,
            ]
            let size = (label as NSString).size(withAttributes: attrs)
            (label as NSString).draw(at: NSPoint(x: x + centers[i] - size.width / 2, y: 420),
                                     withAttributes: attrs)
        }

        roundRect(NSRect(x: x, y: 342, width: 440, height: 64), 14, cardLight, stroke: border)
        drawRow(row, NSRect(x: x + 122, y: 350, width: 196, height: 50))
        text("浅色卡片 · 26 pt", NSPoint(x: x + 12, y: 364), 8, .regular, secondary)

        roundRect(NSRect(x: x, y: 268, width: 440, height: 64), 14, cardDark)
        drawRow(row, NSRect(x: x + 122, y: 276, width: 196, height: 50))
        text("深色卡片 · 26 pt", NSPoint(x: x + 12, y: 290), 8, .regular,
             NSColor(calibratedWhite: 0.55, alpha: 1))

        text("同一套形状在 88 pt 与 26 pt 的对比", NSPoint(x: x, y: 240), 8.5, .regular, secondary)

        // in-app mock row
        roundRect(NSRect(x: x, y: 138, width: 440, height: 76), 14, .white, stroke: border)
        let glyph = load("\(language.key)-row.png")
        // crop a single mouse icon out of the row for the mock
        let mouseRect = NSRect(x: x + 16, y: 158, width: 36, height: 36)
        glyph.draw(in: mouseRect, from: NSRect(x: 20, y: 40, width: 160, height: 160),
                   operation: .sourceOver, fraction: 1)
        text("PRO X Wireless", NSPoint(x: x + 64, y: 186), 12, .semibold, ink)
        text("2.4G · 鼠标", NSPoint(x: x + 64, y: 168), 9, .regular, secondary)
        text("86%", NSPoint(x: x + 372, y: 184), 12, .semibold, ink)
        roundRect(NSRect(x: x + 372, y: 168, width: 52, height: 6), 3,
                  NSColor(calibratedWhite: 0.9, alpha: 1))
        roundRect(NSRect(x: x + 372, y: 168, width: 45, height: 6), 3,
                  NSColor(calibratedRed: 0.184, green: 0.827, blue: 0.659, alpha: 1))
        text("真实设备行里的样子", NSPoint(x: x, y: 116), 8, .regular, secondary)
    }

    text("三套都只用 Harbor Blue；差别在填充、双色与轮廓。选定后按同一语言重画 9 个设备图标。",
         NSPoint(x: 40, y: 40), 9, .regular, secondary)
}

save(image, output)
print("wrote \(output)")