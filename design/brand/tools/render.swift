import AppKit

// MARK: - helpers

func load(_ path: String) -> NSImage {
    guard let image = NSImage(contentsOfFile: path) else {
        fputs("cannot load \(path)\n", stderr); exit(1)
    }
    return image
}

func save(_ image: NSImage, _ path: String) {
    guard let tiff = image.tiffRepresentation,
          let rep = NSBitmapImageRep(data: tiff),
          let png = rep.representation(using: .png, properties: [:]) else {
        fputs("cannot encode \(path)\n", stderr); exit(1)
    }
    try! png.write(to: URL(fileURLWithPath: path))
}

func canvas(_ size: NSSize, _ body: () -> Void) -> NSImage {
    let image = NSImage(size: size)
    image.lockFocus()
    NSGraphicsContext.current?.imageInterpolation = .high
    body()
    image.unlockFocus()
    return image
}

func path(_ rect: NSRect, radius: CGFloat) -> NSBezierPath {
    NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
}

/// Draws a black/alpha glyph tinted with `color` at the given rect.
func drawGlyph(_ image: NSImage, in rect: NSRect, color: NSColor) {
    guard let ctx = NSGraphicsContext.current?.cgContext else { return }
    ctx.saveGState()
    let group = NSImage(size: rect.size)
    group.lockFocus()
    image.draw(in: NSRect(origin: .zero, size: rect.size))
    color.set()
    NSRect(origin: .zero, size: rect.size).fill(using: .sourceIn)
    group.unlockFocus()
    group.draw(in: rect)
    ctx.restoreGState()
}

func text(_ string: String, at point: NSPoint, size: CGFloat, weight: NSFont.Weight,
          color: NSColor, kern: CGFloat = 0) {
    let attrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: size, weight: weight),
        .foregroundColor: color,
        .kern: kern,
    ]
    (string as NSString).draw(at: point, withAttributes: attrs)
}

// MARK: - icon normalisation

func normaliseIcon(input: String, output: String, pixels: Int = 1024) {
    let source = load(input)
    let side = CGFloat(pixels)
    let image = canvas(NSSize(width: side, height: side)) {
        let rect = NSRect(x: 0, y: 0, width: side, height: side)
        let mask = path(rect, radius: side * 0.2237)
        mask.addClip()
        source.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1)
    }
    save(image, output)
}

// MARK: - menu bar glyph sheet

struct Direction {
    let key: String
    let title: String
    let subtitle: String
}

let directions = [
    Direction(key: "beacon", title: "Beacon 灯塔", subtitle: "battery tower + signal beam"),
    Direction(key: "berth", title: "Berth 泊位", subtitle: "battery bay + docking block"),
    Direction(key: "tide", title: "Tide 潮汐", subtitle: "wave crest + bolt"),
]

func glyphSheet(output: String, glyphDir: String) {
    let width: CGFloat = 960, height: CGFloat = 440
    let image = canvas(NSSize(width: width, height: height)) {
        NSColor(calibratedRed: 0.96, green: 0.96, blue: 0.97, alpha: 1).setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()

        text("Menu bar glyphs", at: NSPoint(x: 32, y: height - 44), size: 22, weight: .semibold,
             color: NSColor(calibratedWhite: 0.12, alpha: 1))
        text("template image · 18 pt optical · 36 px @2x", at: NSPoint(x: 32, y: height - 70),
             size: 13, weight: .regular, color: NSColor(calibratedWhite: 0.45, alpha: 1))

        for (index, direction) in directions.enumerated() {
            let top = height - 108 - CGFloat(index) * 104

            text(direction.title, at: NSPoint(x: 32, y: top - 22), size: 17, weight: .semibold,
                 color: NSColor(calibratedWhite: 0.12, alpha: 1))
            text(direction.subtitle, at: NSPoint(x: 32, y: top - 42), size: 12, weight: .regular,
                 color: NSColor(calibratedWhite: 0.5, alpha: 1))

            let glyph = load(glyphDir + "/" + direction.key + "-36.png")

            // light bar
            NSColor(calibratedRed: 0.92, green: 0.92, blue: 0.93, alpha: 1).setFill()
            path(NSRect(x: 240, y: top - 56, width: 330, height: 64), radius: 12).fill()
            drawGlyph(glyph, in: NSRect(x: 290, y: top - 46, width: 36, height: 36),
                      color: NSColor(calibratedWhite: 0.1, alpha: 1))
            drawGlyph(glyph, in: NSRect(x: 350, y: top - 37, width: 18, height: 18),
                      color: NSColor(calibratedWhite: 0.1, alpha: 1))

            // dark bar
            NSColor(calibratedWhite: 0.11, alpha: 1).setFill()
            path(NSRect(x: 590, y: top - 56, width: 330, height: 64), radius: 12).fill()
            drawGlyph(glyph, in: NSRect(x: 640, y: top - 46, width: 36, height: 36),
                      color: .white)
            drawGlyph(glyph, in: NSRect(x: 700, y: top - 37, width: 18, height: 18),
                      color: .white)

            text("36 px", at: NSPoint(x: 336, y: top - 19), size: 10, weight: .regular,
                 color: NSColor(calibratedWhite: 0.55, alpha: 1))
            text("36 px", at: NSPoint(x: 686, y: top - 19), size: 10, weight: .regular,
                 color: NSColor(calibratedWhite: 0.55, alpha: 1))
        }
    }
    save(image, output)
}

// MARK: - hero banners

struct Palette {
    let top: NSColor
    let bottom: NSColor
    let accent: NSColor
    let secondary: NSColor
    let ink: NSColor
}

func hex(_ value: UInt32) -> NSColor {
    NSColor(calibratedRed: CGFloat((value >> 16) & 0xFF) / 255,
            green: CGFloat((value >> 8) & 0xFF) / 255,
            blue: CGFloat(value & 0xFF) / 255, alpha: 1)
}

let palettes: [String: Palette] = [
    "beacon": Palette(top: hex(0x0B1B2B), bottom: hex(0x14324A), accent: hex(0xF2A03D),
                      secondary: hex(0x1FB6A6), ink: hex(0xF5EEE2)),
    "berth": Palette(top: hex(0x0B1220), bottom: hex(0x172436), accent: hex(0x2FD3A8),
                     secondary: hex(0xFF7A59), ink: hex(0xEAF6F3)),
    "tide": Palette(top: hex(0x061019), bottom: hex(0x0B2440), accent: hex(0x37E0C8),
                    secondary: hex(0x1D4ED8), ink: hex(0xE6FFFB)),
    "harborblue": Palette(top: hex(0x0B1220), bottom: hex(0x17263E), accent: hex(0x6E9BFF),
                          secondary: hex(0x30D158), ink: hex(0xEEF2FF)),
]

func hero(output: String, iconPath: String, variant: String, tagline: String, meta: String) {
    let palette = palettes[variant]!
    let width: CGFloat = 1600, height: CGFloat = 520
    let image = canvas(NSSize(width: width, height: height)) {
        let rect = NSRect(x: 0, y: 0, width: width, height: height)
        NSGradient(starting: palette.top, ending: palette.bottom)!.draw(in: rect, angle: -90)

        // signal arcs from the right edge
        for (index, radius) in [190.0, 300.0, 410.0, 520.0].enumerated() {
            let arc = NSBezierPath()
            arc.appendArc(withCenter: NSPoint(x: width + 40, y: height / 2),
                          radius: CGFloat(radius), startAngle: 100, endAngle: 260)
            arc.lineWidth = index == 0 ? 2 : 1.2
            palette.accent.withAlphaComponent(index == 0 ? 0.35 : 0.16).setStroke()
            arc.stroke()
        }

        // horizon wave
        let wave = NSBezierPath()
        wave.move(to: NSPoint(x: 0, y: 64))
        wave.curve(to: NSPoint(x: width, y: 84),
                   controlPoint1: NSPoint(x: 420, y: 120),
                   controlPoint2: NSPoint(x: 1080, y: 24))
        wave.lineWidth = 2
        palette.accent.withAlphaComponent(0.45).setStroke()
        wave.stroke()

        // icon
        let icon = load(iconPath)
        icon.draw(in: NSRect(x: 96, y: 172, width: 176, height: 176))

        // vertical rule
        palette.accent.withAlphaComponent(0.5).setFill()
        NSRect(x: 316, y: 150, width: 3, height: 220).fill()

        text("BatteryHarbor", at: NSPoint(x: 352, y: 262), size: 88, weight: .bold,
             color: palette.ink, kern: -2.4)
        text(tagline, at: NSPoint(x: 356, y: 218), size: 30, weight: .semibold,
             color: palette.accent)
        text(meta, at: NSPoint(x: 356, y: 178), size: 19, weight: .regular,
             color: palette.ink.withAlphaComponent(0.62), kern: 0.6)
    }
    save(image, output)
}

// MARK: - set board

struct Swatch {
    let name: String
    let hex: String
    let color: NSColor
}

let swatches: [String: [Swatch]] = [
    "beacon": [
        Swatch(name: "Harbor Navy", hex: "#0B1B2B", color: hex(0x0B1B2B)),
        Swatch(name: "Beacon Amber", hex: "#F2A03D", color: hex(0xF2A03D)),
        Swatch(name: "Ivory", hex: "#F2E8D5", color: hex(0xF2E8D5)),
        Swatch(name: "Sea Teal", hex: "#1FB6A6", color: hex(0x1FB6A6)),
    ],
    "berth": [
        Swatch(name: "Ink", hex: "#101826", color: hex(0x101826)),
        Swatch(name: "Harbor Teal", hex: "#2FD3A8", color: hex(0x2FD3A8)),
        Swatch(name: "Coral", hex: "#FF7A59", color: hex(0xFF7A59)),
        Swatch(name: "Mist", hex: "#E8F6F2", color: hex(0xE8F6F2)),
    ],
    "tide": [
        Swatch(name: "Abyss", hex: "#07131F", color: hex(0x07131F)),
        Swatch(name: "Aqua", hex: "#37E0C8", color: hex(0x37E0C8)),
        Swatch(name: "Deep Blue", hex: "#1D4ED8", color: hex(0x1D4ED8)),
        Swatch(name: "Ice", hex: "#D6FFF9", color: hex(0xD6FFF9)),
    ],
]

func setBoard(output: String, heroPath: String, iconPath: String, glyphPath: String,
              variant: String, title: String, note: String) {
    let width: CGFloat = 1600, height: CGFloat = 900
    let image = canvas(NSSize(width: width, height: height)) {
        NSColor(calibratedRed: 0.976, green: 0.976, blue: 0.984, alpha: 1).setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()

        load(heroPath).draw(in: NSRect(x: 0, y: 380, width: width, height: 520))

        load(iconPath).draw(in: NSRect(x: 64, y: 142, width: 152, height: 152))
        text("App icon · 1024 px", at: NSPoint(x: 64, y: 112), size: 12, weight: .regular,
             color: NSColor(calibratedWhite: 0.45, alpha: 1))

        let glyph = load(glyphPath)
        let ink = NSColor(calibratedWhite: 0.1, alpha: 1)
        NSColor(calibratedRed: 0.91, green: 0.91, blue: 0.93, alpha: 1).setFill()
        path(NSRect(x: 280, y: 214, width: 330, height: 58), radius: 11).fill()
        drawGlyph(glyph, in: NSRect(x: 330, y: 225, width: 36, height: 36), color: ink)
        drawGlyph(glyph, in: NSRect(x: 392, y: 234, width: 18, height: 18), color: ink)

        NSColor(calibratedWhite: 0.11, alpha: 1).setFill()
        path(NSRect(x: 280, y: 140, width: 330, height: 58), radius: 11).fill()
        drawGlyph(glyph, in: NSRect(x: 330, y: 151, width: 36, height: 36), color: .white)
        drawGlyph(glyph, in: NSRect(x: 392, y: 160, width: 18, height: 18), color: .white)
        text("Menu bar · template · 36 / 18 px", at: NSPoint(x: 280, y: 112), size: 12,
             weight: .regular, color: NSColor(calibratedWhite: 0.45, alpha: 1))

        text(title, at: NSPoint(x: 700, y: 238), size: 40, weight: .bold,
             color: NSColor(calibratedWhite: 0.08, alpha: 1), kern: -1)
        text(note, at: NSPoint(x: 702, y: 206), size: 15, weight: .regular,
             color: NSColor(calibratedWhite: 0.4, alpha: 1), kern: 0.2)

        for (index, swatch) in (swatches[variant] ?? []).enumerated() {
            let x = 700 + CGFloat(index) * 190
            swatch.color.setFill()
            NSBezierPath(ovalIn: NSRect(x: x, y: 118, width: 40, height: 40)).fill()
            text(swatch.name, at: NSPoint(x: x, y: 94), size: 11, weight: .medium,
                 color: NSColor(calibratedWhite: 0.25, alpha: 1))
            text(swatch.hex, at: NSPoint(x: x, y: 76), size: 11, weight: .regular,
                 color: NSColor(calibratedWhite: 0.5, alpha: 1))
        }
    }
    save(image, output)
}

// MARK: - entry point

let args = CommandLine.arguments
guard args.count >= 2 else {
    fputs("usage: render <normalise|sheet|hero> ...\n", stderr); exit(2)
}
switch args[1] {
case "normalise":
    normaliseIcon(input: args[2], output: args[3])
case "sheet":
    glyphSheet(output: args[2], glyphDir: args[3])
case "hero":
    // hero <output> <icon> <variant> <tagline> <meta>
    hero(output: args[2], iconPath: args[3], variant: args[4], tagline: args[5], meta: args[6])
case "set":
    // set <output> <hero> <icon> <glyph> <variant> <title> <note>
    setBoard(output: args[2], heroPath: args[3], iconPath: args[4], glyphPath: args[5],
             variant: args[6], title: args[7], note: args[8])
default:
    fputs("unknown command\n", stderr); exit(2)
}