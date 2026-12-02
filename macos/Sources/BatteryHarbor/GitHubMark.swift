import SwiftUI

/// The official GitHub mark ("Invertocat"), drawn from the Octicons 24 × 24 outline.
///
/// GitHub's brand rules ask for the mark in a single flat colour — black or white,
/// never tinted, shadowed or stretched — so this shape is only ever filled with
/// `HarborColor.ink` (or white on the dark card).
struct GitHubMark: Shape {
    /// Octicons `mark-github-24`, MIT licensed.
    private static let outline = """
    M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 \
    0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7\
    c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 \
    3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 \
    1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 \
    1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 \
    1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 \
    2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12
    """

    func path(in rect: CGRect) -> Path {
        let side = min(rect.width, rect.height)
        let scale = side / 24
        let origin = CGPoint(x: rect.midX - side / 2, y: rect.midY - side / 2)
        return SVGOutline.path(from: Self.outline, scale: scale, origin: origin)
    }
}

// MARK: - Minimal SVG path reader

/// Parses the subset of SVG path data that icon outlines use: absolute and relative
/// `M L H V C S Q T Z`. Arcs are not supported (no shipped icon needs them yet).
enum SVGOutline {
    private enum Token {
        case command(Character)
        case number(CGFloat)
    }

    static func path(from data: String, scale: CGFloat, origin: CGPoint) -> Path {
        let tokens = tokenize(data)
        var path = Path()
        var index = 0
        var command: Character = "M"
        var current = CGPoint.zero          // user space (the 24 × 24 grid)
        var start = CGPoint.zero
        var lastCubic: CGPoint?
        var lastQuad: CGPoint?

        func screen(_ p: CGPoint) -> CGPoint {
            CGPoint(x: origin.x + p.x * scale, y: origin.y + p.y * scale)
        }

        func resolve(_ x: CGFloat, _ y: CGFloat, _ relative: Bool) -> CGPoint {
            relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        }

        func take(_ count: Int) -> [CGFloat]? {
            guard index + count <= tokens.count else { return nil }
            var values: [CGFloat] = []
            for offset in 0..<count {
                guard case .number(let value) = tokens[index + offset] else { return nil }
                values.append(value)
            }
            index += count
            return values
        }

        while index < tokens.count {
            if case .command(let next) = tokens[index] {
                command = next
                index += 1
                if next == "Z" || next == "z" {
                    path.closeSubpath()
                    current = start
                    lastCubic = nil
                    lastQuad = nil
                    continue
                }
            }
            let relative = command.isLowercase
            switch Character(command.uppercased()) {
            case "M":
                guard let v = take(2) else { return path }
                let p = resolve(v[0], v[1], relative)
                path.move(to: screen(p))
                current = p
                start = p
                lastCubic = nil
                lastQuad = nil
                command = relative ? "l" : "L"
            case "L":
                guard let v = take(2) else { return path }
                let p = resolve(v[0], v[1], relative)
                path.addLine(to: screen(p))
                current = p
                lastCubic = nil
                lastQuad = nil
            case "H":
                guard let v = take(1) else { return path }
                let p = CGPoint(x: relative ? current.x + v[0] : v[0], y: current.y)
                path.addLine(to: screen(p))
                current = p
                lastCubic = nil
                lastQuad = nil
            case "V":
                guard let v = take(1) else { return path }
                let p = CGPoint(x: current.x, y: relative ? current.y + v[0] : v[0])
                path.addLine(to: screen(p))
                current = p
                lastCubic = nil
                lastQuad = nil
            case "C":
                guard let v = take(6) else { return path }
                let c1 = resolve(v[0], v[1], relative)
                let c2 = resolve(v[2], v[3], relative)
                let end = resolve(v[4], v[5], relative)
                path.addCurve(to: screen(end), control1: screen(c1), control2: screen(c2))
                current = end
                lastCubic = c2
                lastQuad = nil
            case "S":
                guard let v = take(4) else { return path }
                let reflected = lastCubic.map {
                    CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y)
                } ?? current
                let c2 = resolve(v[0], v[1], relative)
                let end = resolve(v[2], v[3], relative)
                path.addCurve(to: screen(end), control1: screen(reflected), control2: screen(c2))
                current = end
                lastCubic = c2
                lastQuad = nil
            case "Q":
                guard let v = take(4) else { return path }
                let c = resolve(v[0], v[1], relative)
                let end = resolve(v[2], v[3], relative)
                path.addQuadCurve(to: screen(end), control: screen(c))
                current = end
                lastQuad = c
                lastCubic = nil
            case "T":
                guard let v = take(2) else { return path }
                let reflected = lastQuad.map {
                    CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y)
                } ?? current
                let end = resolve(v[0], v[1], relative)
                path.addQuadCurve(to: screen(end), control: screen(reflected))
                current = end
                lastQuad = reflected
                lastCubic = nil
            default:
                return path
            }
        }
        return path
    }

    private static func tokenize(_ data: String) -> [Token] {
        var tokens: [Token] = []
        var index = data.startIndex
        while index < data.endIndex {
            let char = data[index]
            if char.isLetter && char != "e" && char != "E" {
                tokens.append(.command(char))
                index = data.index(after: index)
            } else if char.isNumber || char == "-" || char == "+" || char == "." {
                var text = String(char)
                index = data.index(after: index)
                while index < data.endIndex {
                    let next = data[index]
                    if next.isNumber {
                        text.append(next)
                        index = data.index(after: index)
                    } else if next == "." && !text.contains(".") {
                        // A second dot starts the next number: `.6.113` is two values.
                        text.append(next)
                        index = data.index(after: index)
                    } else if (next == "e" || next == "E") && !text.contains("e") && !text.contains("E") {
                        text.append(next)
                        index = data.index(after: index)
                        if index < data.endIndex, data[index] == "-" || data[index] == "+" {
                            text.append(data[index])
                            index = data.index(after: index)
                        }
                    } else {
                        break
                    }
                }
                tokens.append(.number(CGFloat(Double(text) ?? 0)))
            } else {
                index = data.index(after: index)
            }
        }
        return tokens
    }
}
