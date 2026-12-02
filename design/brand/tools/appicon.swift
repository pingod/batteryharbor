import AppKit

// Builds the monochrome BatteryHarbor app icon. The shipping mark is vector
// (`vectorIcon`), rendered separately for every iconset size; the generated-art helpers
// are kept for direction comparisons.
//
//   swift appicon.swift master        <out-1024.png>
//   swift appicon.swift iconset       <out.iconset>
//   swift appicon.swift raster-master <mark.png> <out.png> [fill]
//   swift appicon.swift sheet         <out.png> <mark.png>...
//
// `fill` is the fraction of the 1024 plate the mark's ink box may occupy (0.72 default).

// MARK: - render helpers

/// Exact-pixel canvas: `size` is in points, `scale` multiplies pixels. NSImage.lockFocus
/// would follow the screen's backing scale, which is wrong for icon masters.
func bitmapCanvas(_ size: NSSize, scale: CGFloat = 1, _ body: () -> Void) -> NSImage {
    let width = max(1, Int((size.width * scale).rounded()))
    let height = max(1, Int((size.height * scale).rounded()))
    guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
                                     bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                                     isPlanar: false, colorSpaceName: .calibratedRGB,
                                     bytesPerRow: 0, bitsPerPixel: 0) else {
        fatalError("cannot allocate \(width)x\(height) bitmap")
    }
    rep.size = size
    guard let context = NSGraphicsContext(bitmapImageRep: rep) else {
        fatalError("cannot create graphics context")
    }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = context
    context.imageInterpolation = .high
    context.shouldAntialias = true
    body()
    NSGraphicsContext.restoreGraphicsState()

    let image = NSImage(size: size)
    image.addRepresentation(rep)
    return image
}

func load(_ path: String) -> NSImage {
    guard let image = NSImage(contentsOfFile: path) else {
        fputs("cannot load \(path)\n", stderr)
        exit(1)
    }
    return image
}

func bitmap(_ image: NSImage) -> NSBitmapImageRep {
    guard let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) else {
        fputs("cannot read pixels\n", stderr)
        exit(1)
    }
    return rep
}

func save(_ image: NSImage, _ path: String) {
    guard let tiff = image.tiffRepresentation,
          let rep = NSBitmapImageRep(data: tiff),
          let png = rep.representation(using: .png, properties: [:]) else {
        fputs("cannot encode \(path)\n", stderr)
        exit(1)
    }
    try? png.write(to: URL(fileURLWithPath: path))
    print("wrote \(path) (\(rep.pixelsWide)x\(rep.pixelsHigh))")
}

func platePath(_ side: CGFloat) -> NSBezierPath {
    NSBezierPath(roundedRect: NSRect(x: 0, y: 0, width: side, height: side),
                 xRadius: side * 0.2237, yRadius: side * 0.2237)
}

/// Dark-ink bounding box in pixel space (AppKit's colorAt origin is top-left).
func inkBounds(_ rep: NSBitmapImageRep) -> NSRect {
    let w = rep.pixelsWide, h = rep.pixelsHigh
    var minX = w, minY = h, maxX = -1, maxY = -1
    for y in 0..<h {
        for x in 0..<w {
            guard let c = rep.colorAt(x: x, y: y) else { continue }
            let l = c.redComponent * 0.299 + c.greenComponent * 0.587 + c.blueComponent * 0.114
            if c.alphaComponent > 0.1 && l < 0.72 {
                minX = min(minX, x); maxX = max(maxX, x)
                minY = min(minY, y); maxY = max(maxY, y)
            }
        }
    }
    guard maxX >= 0 else { return NSRect(x: 0, y: 0, width: w, height: h) }
    return NSRect(x: minX, y: minY, width: maxX - minX + 1, height: maxY - minY + 1)
}

// MARK: - icon master

/// Turns the black-on-white generated art into an RGBA image: luminance becomes alpha,
/// so the plate's gradient shows through every negative space and no white box remains.
func alphaMark(from path: String, ink: NSColor) -> (image: NSImage, bounds: NSRect) {
    let rep = bitmap(load(path))
    let w = rep.pixelsWide, h = rep.pixelsHigh
    let bounds = inkBounds(rep)
    let out = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h,
                               bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                               isPlanar: false, colorSpaceName: .calibratedRGB,
                               bytesPerRow: w * 4, bitsPerPixel: 32)!
    // 0.86..0.46 luminance ramp: paper is transparent, ink is opaque, edges stay smooth.
    for y in 0..<h {
        for x in 0..<w {
            guard let c = rep.colorAt(x: x, y: y) else { continue }
            let l = c.redComponent * 0.299 + c.greenComponent * 0.587 + c.blueComponent * 0.114
            let alpha = max(0, min(1, (0.86 - l) / 0.40))
            out.setColor(NSColor(calibratedRed: ink.redComponent, green: ink.greenComponent,
                                 blue: ink.blueComponent, alpha: alpha), atX: x, y: y)
        }
    }
    let image = NSImage(size: NSSize(width: w, height: h))
    image.addRepresentation(out)
    return (image, bounds)
}

/// One icon: a white plate (optionally with the faint top-light gradient of the
/// reference icons) and the generated mark scaled to a fixed optical size.
func iconMaster(from path: String, fill: CGFloat, gradient: Bool, side: CGFloat = 1024) -> NSImage {
    let ink = NSColor(calibratedRed: 0.065, green: 0.071, blue: 0.086, alpha: 1)
    let (mark, bounds) = alphaMark(from: path, ink: ink)
    let content = side * fill
    let scale = min(content / bounds.width, content / bounds.height)

    // bbox is top-left pixel space; flip its centre into the plate's bottom-left space.
    let inkCentre = NSPoint(x: bounds.midX, y: CGFloat(bitmap(mark).pixelsHigh) - bounds.midY)
    let drawSize = NSSize(width: CGFloat(bitmap(mark).pixelsWide) * scale,
                          height: CGFloat(bitmap(mark).pixelsHigh) * scale)
    let origin = NSPoint(x: side / 2 - inkCentre.x * scale,
                         y: side / 2 - inkCentre.y * scale)

    return bitmapCanvas(NSSize(width: side, height: side)) {
        let plate = platePath(side)
        if gradient {
            NSGradient(colors: [NSColor(calibratedWhite: 1.0, alpha: 1),
                                NSColor(calibratedWhite: 0.952, alpha: 1)])!
                .draw(in: plate, angle: -90)
        } else {
            NSColor.white.setFill()
            plate.fill()
        }
        plate.addClip()
        mark.draw(in: NSRect(origin: origin, size: drawSize),
                  from: .zero, operation: .sourceOver, fraction: 1)
    }
}

// MARK: - vector mark

/// The shipping mark, matching the reference: an outlined battery with a filled sea in
/// its lower half and a two-sail boat in the dip. `boat` is omitted for 16/32 px, where
/// the sails would collapse into a smudge.
func vectorIcon(_ side: CGFloat, boat: Bool) -> NSImage {
    bitmapCanvas(NSSize(width: side, height: side)) {
        let s = side / 1024
        func p(_ x: CGFloat, _ y: CGFloat) -> NSPoint { NSPoint(x: x * s, y: y * s) }
        func r(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> NSRect {
            NSRect(x: x * s, y: y * s, width: w * s, height: h * s)
        }

        let plate = NSBezierPath(roundedRect: r(0, 0, 1024, 1024),
                                 xRadius: 229 * s, yRadius: 229 * s)
        NSGradient(colors: [NSColor(calibratedWhite: 1.0, alpha: 1),
                            NSColor(calibratedWhite: 0.985, alpha: 1)])!.draw(in: plate, angle: -90)
        plate.addClip()

        let ink = NSColor(calibratedWhite: 0.02, alpha: 1)
        ink.setStroke()
        ink.setFill()

        let body = NSBezierPath(roundedRect: r(206, 366, 552, 292),
                                xRadius: 56 * s, yRadius: 56 * s)
        body.lineWidth = 48 * s
        body.stroke()
        NSBezierPath(roundedRect: r(770, 452, 54, 120),
                     xRadius: 20 * s, yRadius: 20 * s).fill()

        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(roundedRect: r(224, 384, 516, 280),
                     xRadius: 38 * s, yRadius: 38 * s).addClip()

        let sea = NSBezierPath()
        sea.move(to: p(210, 470))
        sea.curve(to: p(500, 420), controlPoint1: p(320, 494), controlPoint2: p(400, 414))
        sea.curve(to: p(780, 470), controlPoint1: p(620, 426), controlPoint2: p(700, 494))
        sea.line(to: p(780, 350))
        sea.line(to: p(210, 350))
        sea.close()
        ink.setFill()
        sea.fill()

        if boat {
            let hull = NSBezierPath()
            hull.move(to: p(372, 500))
            hull.line(to: p(628, 500))
            hull.curve(to: p(372, 500), controlPoint1: p(556, 456), controlPoint2: p(444, 456))
            hull.close()
            hull.fill()

            let main = NSBezierPath()
            main.move(to: p(524, 510))
            main.line(to: p(524, 635))
            main.line(to: p(632, 510))
            main.close()
            main.fill()

            let jib = NSBezierPath()
            jib.move(to: p(502, 510))
            jib.line(to: p(502, 622))
            jib.line(to: p(432, 510))
            jib.close()
            jib.fill()
        }

        NSGraphicsContext.restoreGraphicsState()
    }
}

// MARK: - contact sheet// MARK: - contact sheet

func contactSheet(output: String, sources: [String], fill: CGFloat = 0.72) {
    let rowHeight: CGFloat = 300
    let width: CGFloat = 1480
    let height = 130 + CGFloat(sources.count) * rowHeight + 30

    let page = bitmapCanvas(NSSize(width: width, height: height), scale: 2) {
        NSColor(calibratedRed: 0.955, green: 0.955, blue: 0.965, alpha: 1).setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()

        func text(_ s: String, _ p: NSPoint, _ size: CGFloat, _ weight: NSFont.Weight, _ color: NSColor) {
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: size, weight: weight),
                .foregroundColor: color,
            ]
            (s as NSString).draw(at: p, withAttributes: attrs)
        }

        text("App icon · monochrome direction", NSPoint(x: 40, y: height - 56), 24, .bold,
             NSColor(calibratedWhite: 0.08, alpha: 1))
        text("One plate, one optical size. 256 px for the mark; 128/64/32/16 px as they appear in the Dock and lists.",
             NSPoint(x: 40, y: height - 82), 11.5, .regular, NSColor(calibratedWhite: 0.42, alpha: 1))

        for (row, path) in sources.enumerated() {
            let name = (path as NSString).lastPathComponent
            let top = height - 130 - CGFloat(row) * rowHeight
            text(name, NSPoint(x: 40, y: top - 4), 12, .medium,
                 NSColor(calibratedWhite: 0.15, alpha: 1))

            let art = iconMaster(from: path, fill: fill, gradient: true)

            func sized(_ px: CGFloat) -> NSImage {
                bitmapCanvas(NSSize(width: px, height: px)) {
                    art.draw(in: NSRect(x: 0, y: 0, width: px, height: px),
                             from: .zero, operation: .sourceOver, fraction: 1)
                }
            }

            sized(230).draw(in: NSRect(x: 40, y: top - 274, width: 230, height: 230))

            var x: CGFloat = 320
            for px in [128.0, 64.0, 32.0, 16.0] {
                let small = sized(px)
                small.draw(in: NSRect(x: x, y: top - 40 - px, width: px, height: px))
                text("\(Int(px))", NSPoint(x: x, y: top - 54 - px), 8.5, .regular,
                     NSColor(calibratedWhite: 0.5, alpha: 1))
                x += px + 26
            }

            // Zoomed inspection for the two hard sizes.
            var zoomX: CGFloat = 700
            for px in [16.0, 32.0] {
                let zoom = px * 7
                let up = bitmapCanvas(NSSize(width: zoom, height: zoom)) {
                    NSGraphicsContext.current?.imageInterpolation = .none
                    sized(px).draw(in: NSRect(x: 0, y: 0, width: zoom, height: zoom))
                }
                up.draw(in: NSRect(x: zoomX, y: top - 20 - zoom, width: zoom, height: zoom))
                text("\(Int(px)) ×7", NSPoint(x: zoomX, y: top - 34 - zoom), 8.5, .regular,
                     NSColor(calibratedWhite: 0.5, alpha: 1))
                zoomX += zoom + 22
            }
        }
    }
    save(page, output)
}

// MARK: - iconset

func writeIconset(directory: String) {
    let fm = FileManager.default
    try? fm.createDirectory(atPath: directory, withIntermediateDirectories: true)
    let pairs: [(Int, String, Bool)] = [
        (16, "icon_16x16", false), (32, "icon_16x16@2x", false),
        (32, "icon_32x32", false), (64, "icon_32x32@2x", true),
        (128, "icon_128x128", true), (256, "icon_128x128@2x", true),
        (256, "icon_256x256", true), (512, "icon_256x256@2x", true),
        (512, "icon_512x512", true), (1024, "icon_512x512@2x", true),
    ]
    for (px, name, boat) in pairs {
        save(vectorIcon(CGFloat(px), boat: boat), directory + "/" + name + ".png")
    }
}

// MARK: - main

let args = CommandLine.arguments
guard args.count >= 3 else {
    fputs("usage: appicon.swift master|sheet|iconset|context …\n", stderr)
    exit(2)
}
switch args[1] {
case "master":
    save(vectorIcon(1024, boat: true), args[2])
case "raster-master":
    let fill = args.count > 4 ? (Double(args[4]) ?? 0.72) : 0.72
    save(iconMaster(from: args[2], fill: CGFloat(fill), gradient: true), args[3])
case "flat":
    let fill = args.count > 4 ? (Double(args[4]) ?? 0.72) : 0.72
    save(iconMaster(from: args[2], fill: CGFloat(fill), gradient: false), args[3])
case "sheet":
    guard args.count >= 4 else { exit(2) }
    contactSheet(output: args[2], sources: Array(args[3...]))
case "iconset":
    guard args.count >= 3 else { exit(2) }
    writeIconset(directory: args[2])
default:
    exit(2)
}