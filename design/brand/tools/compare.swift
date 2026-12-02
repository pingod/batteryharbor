import AppKit

func load(_ path: String) -> NSImage {
    guard let image = NSImage(contentsOfFile: path) else {
        fputs("cannot load \(path)\n", stderr); exit(1)
    }
    return image
}

func text(_ string: String, at point: NSPoint, size: CGFloat, weight: NSFont.Weight, color: NSColor, kern: CGFloat = 0) {
    let attrs: [NSAttributedString.Key: Any] = [
        .font: NSFont.systemFont(ofSize: size, weight: weight),
        .foregroundColor: color,
        .kern: kern,
    ]
    (string as NSString).draw(at: point, withAttributes: attrs)
}

let iconsDir = CommandLine.arguments[1]
let output = CommandLine.arguments[2]

let rows: [(key: String, title: String)] = [
    ("beacon", "Beacon 灯塔"),
    ("berth", "Berth 泊位"),
    ("tide", "Tide 潮汐"),
]
let columns: [(key: String, title: String)] = [
    ("gpt", "codex / gpt-image-2"),
    ("qwen", "qwen-image-3.0-pro"),
]

let margin: CGFloat = 44
let cell: CGFloat = 300
let labelHeight: CGFloat = 44
let columnGap: CGFloat = 44
let header: CGFloat = 116
let rowHeight = cell + labelHeight
let width = margin * 2 + cell * 2 + columnGap
let height = header + rowHeight * CGFloat(rows.count) + 24

let image = NSImage(size: NSSize(width: width, height: height))
image.lockFocus()
NSGraphicsContext.current?.imageInterpolation = .high

NSColor(calibratedRed: 0.965, green: 0.965, blue: 0.973, alpha: 1).setFill()
NSRect(x: 0, y: 0, width: width, height: height).fill()

text("Icon concepts", at: NSPoint(x: margin, y: height - 58), size: 28, weight: .bold,
     color: NSColor(calibratedWhite: 0.08, alpha: 1), kern: -0.6)
text("same prompt, two image models · squircle mask",
     at: NSPoint(x: margin + 2, y: height - 86), size: 13, weight: .regular,
     color: NSColor(calibratedWhite: 0.45, alpha: 1))

for (columnIndex, column) in columns.enumerated() {
    let x = margin + CGFloat(columnIndex) * (cell + columnGap)
    text(column.title, at: NSPoint(x: x, y: height - 116), size: 15, weight: .semibold,
         color: NSColor(calibratedWhite: 0.3, alpha: 1))
}

for (rowIndex, row) in rows.enumerated() {
    let labelBaseline = height - header - CGFloat(rowIndex) * rowHeight - 22
    text(row.title, at: NSPoint(x: margin, y: labelBaseline), size: 15, weight: .medium,
         color: NSColor(calibratedWhite: 0.35, alpha: 1))

    let iconTop = height - header - CGFloat(rowIndex) * rowHeight - labelHeight
    for (columnIndex, column) in columns.enumerated() {
        let x = margin + CGFloat(columnIndex) * (cell + columnGap)
        let icon = load("\(iconsDir)/\(row.key)-\(column.key).png")
        icon.draw(in: NSRect(x: x, y: iconTop - cell, width: cell, height: cell))
    }
}

image.unlockFocus()
if let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
   let png = rep.representation(using: .png, properties: [:]) {
    try! png.write(to: URL(fileURLWithPath: output))
}
print("wrote \(output)")