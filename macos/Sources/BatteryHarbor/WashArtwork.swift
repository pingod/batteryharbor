import AppKit
import SwiftUI

// MARK: - Grain

/// A film-grain tile. Smooth 8-bit gradients band badly on a 1000 pt window; a few percent
/// of monochrome noise hides the steps and is what makes the four washes read as wallpaper
/// rather than as CSS. Generated once, deterministically, then tiled.
enum HarborGrain {
    static let image: NSImage? = makeTile(size: 128)

    private static func makeTile(size: Int) -> NSImage? {
        guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil,
                                         pixelsWide: size, pixelsHigh: size,
                                         bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                                         isPlanar: false, colorSpaceName: .deviceRGB,
                                         bytesPerRow: size * 4, bitsPerPixel: 32),
              let data = rep.bitmapData else { return nil }
        // A fixed seed keeps the texture identical between launches and between renders.
        var state: UInt64 = 0x9E37_79B9_7F4A_7C15
        func next() -> Double {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Double((state >> 33) & 0x7F_FFFF) / Double(0x7F_FFFF)
        }
        for index in 0..<(size * size) {
            // Centred on mid-grey: `.overlay` blending then adds texture without a haze.
            let value = UInt8(96 + next() * 64)
            let offset = index * 4
            data[offset] = value
            data[offset + 1] = value
            data[offset + 2] = value
            data[offset + 3] = 255
        }
        let image = NSImage(size: NSSize(width: size, height: size))
        image.addRepresentation(rep)
        return image
    }
}

// MARK: - Artwork

/// The painted part of a built-in wash.
///
/// Every wash is a landscape with a horizon, because a horizon is the one thing that still
/// reads at 100×62 in the wallpaper gallery and at 1000×800 behind the window. On top of the
/// base field each one adds light sources (`.plusLighter`, so they read as light), one
/// composition, a vignette and grain.
struct HarborWashArtwork: View {
    let wash: BackgroundWash
    /// Gallery tiles are too small for grain and vignette to read; they are skipped there.
    var detailed = true
    /// Gallery tiles use the 640×400 crop, composed for a 1.6:1 slot.
    var thumb = false

    var body: some View {
        if let artwork = HarborWashAssets.image(for: wash, thumb: thumb) {
            GeometryReader { geo in
                Image(nsImage: artwork)
                    .resizable()
                    .interpolation(.high)
                    .scaledToFill()
                    .frame(width: geo.size.width, height: geo.size.height)
                    .clipped()
            }
        } else {
            painted
        }
    }

    /// Fallback for a bare `swift build` binary without the .app resources, and the shape of
    /// the artwork before it was graded: base field, blooms, one composition, vignette, grain.
    private var painted: some View {
        GeometryReader { geo in
            let size = geo.size
            let unit = min(size.width, size.height)
            ZStack {
                wash.baseGradient
                blooms(size: size, unit: unit)
                detail(size: size, unit: unit)
                if detailed {
                    vignette(size: size)
                    grain
                }
            }
            .compositingGroup()
            .clipped()
        }
    }

    // MARK: blooms

    @ViewBuilder
    private func blooms(size: CGSize, unit: CGFloat) -> some View {
        ForEach(Array(wash.blooms.enumerated()), id: \.offset) { _, bloom in
            RadialGradient(colors: [bloom.color.opacity(bloom.opacity), bloom.color.opacity(0)],
                           center: bloom.center,
                           startRadius: 0,
                           endRadius: unit * bloom.radius)
        }
    }

    // MARK: per-wash detail

    @ViewBuilder
    private func detail(size: CGSize, unit: CGFloat) -> some View {
        switch wash {
        case .dawn:
            dawnHarbor(size: size, unit: unit)
        case .deepSea:
            deepSeaShaft(size: size, unit: unit)
        case .dune:
            duneRidges(size: size, unit: unit)
        case .polar:
            polarNight(size: size, unit: unit)
        }
    }

    // MARK: dawn

    /// A low sun over still water: the disc is never sharp, the horizon is a band of mist,
    /// and the light repeats as a soft vertical reflection on the water.
    @ViewBuilder
    private func dawnHarbor(size: CGSize, unit: CGFloat) -> some View {
        let horizon = size.height * 0.56
        // Sky glow around the sun.
        Ellipse()
            .fill(Color(hex: 0xFFD9AE).opacity(0.60))
            .frame(width: size.width * 0.95, height: size.height * 0.46)
            .position(x: size.width * 0.30, y: size.height * 0.34)
            .blur(radius: unit * 0.13)
            .blendMode(.plusLighter)
        // The sun: veiled, no edge.
        Circle()
            .fill(Color(hex: 0xFFF1DC).opacity(0.92))
            .frame(width: unit * 0.20)
            .position(x: size.width * 0.30, y: size.height * 0.35)
            .blur(radius: unit * 0.055)
            .blendMode(.plusLighter)
        // Water: cooler than the sky, and slightly darker towards the bottom edge.
        Rectangle()
            .fill(LinearGradient(colors: [Color(hex: 0xBFD0E0).opacity(0.45),
                                          Color(hex: 0x8FA6BC).opacity(0.72)],
                                 startPoint: .top, endPoint: .bottom))
            .frame(width: size.width, height: size.height - horizon)
            .position(x: size.width / 2, y: horizon + (size.height - horizon) / 2)
        // Reflection: a vertical smear of sun on the water.
        Ellipse()
            .fill(Color(hex: 0xFFE2C2).opacity(0.55))
            .frame(width: size.width * 0.10, height: size.height * 0.30)
            .position(x: size.width * 0.30, y: horizon + size.height * 0.13)
            .blur(radius: unit * 0.05)
            .blendMode(.plusLighter)
        // The horizon itself: a thin band of mist that hides the seam.
        Ellipse()
            .fill(Color.white.opacity(0.85))
            .frame(width: size.width * 1.3, height: size.height * 0.07)
            .position(x: size.width * 0.5, y: horizon)
            .blur(radius: unit * 0.028)
        Ellipse()
            .fill(Color.white.opacity(0.45))
            .frame(width: size.width * 1.4, height: size.height * 0.05)
            .position(x: size.width * 0.44, y: size.height * 0.47)
            .blur(radius: unit * 0.03)
    }

    // MARK: deep sea

    /// Sunlight falling into deep water: ripples at the surface, three narrow rays, and a
    /// dark mass rising from the bottom. Everything is low contrast — the depth is the point.
    @ViewBuilder
    private func deepSeaShaft(size: CGSize, unit: CGFloat) -> some View {
        // Surface ripple: three very wide, very soft bands of light along the top edge.
        ForEach(Array([0.02, 0.075, 0.13].enumerated()), id: \.offset) { index, y in
            Ellipse()
                .fill(Color(hex: 0x9BF0E0).opacity(0.18 - Double(index) * 0.04))
                .frame(width: size.width * (1.1 - Double(index) * 0.15),
                       height: size.height * 0.05)
                .position(x: size.width * (0.42 + Double(index) * 0.10), y: size.height * y)
                .blur(radius: unit * 0.045)
                .blendMode(.plusLighter)
        }
        // Three rays, each a soft wedge that dies out by the middle of the frame.
        ForEach(Array([(0.34, 0.13, 0.15), (0.46, 0.10, 0.12), (0.60, 0.07, 0.08)].enumerated()),
                id: \.offset) { index, ray in
            Rectangle()
                .fill(LinearGradient(colors: [Color(hex: 0xA8F5E6).opacity(ray.2),
                                              Color(hex: 0x2FA3B4).opacity(ray.2 * 0.35),
                                              .clear],
                                     startPoint: .top, endPoint: .bottom))
                .frame(width: size.width * ray.1, height: size.height * 0.85)
                .rotationEffect(.degrees(index == 0 ? 8 : (index == 1 ? 13 : 19)))
                .position(x: size.width * ray.0, y: size.height * 0.36)
                .blur(radius: unit * 0.11)
                .blendMode(.plusLighter)
        }
        // The deep: a big, soft, near-black mass rising from the bottom edge.
        Ellipse()
            .fill(Color(hex: 0x01070C).opacity(0.72))
            .frame(width: size.width * 1.8, height: size.height * 0.80)
            .position(x: size.width * 0.5, y: size.height * 1.18)
            .blur(radius: unit * 0.22)
    }

    // MARK: dune

    /// Three ridges for depth, each warmer and heavier than the one behind it, with a lit
    /// crest on the nearest. The crest is the only crisp line in the whole set of washes —
    /// that is what makes sand look like sand instead of like a gradient.
    @ViewBuilder
    private func duneRidges(size: CGSize, unit: CGFloat) -> some View {
        ZStack {
            // Sun haze washing the top-left corner.
            Ellipse()
                .fill(Color(hex: 0xFFEFD2).opacity(0.65))
                .frame(width: size.width * 0.80, height: size.height * 0.36)
                .position(x: size.width * 0.18, y: size.height * 0.14)
                .blur(radius: unit * 0.13)
                .blendMode(.plusLighter)
            // Far ridge: pale and hazy.
            ridgePath(size: size, start: 0.40, end: 0.33, c1: 0.24, c2: 0.52)
                .fill(LinearGradient(colors: [Color(hex: 0xF6E3C6), Color(hex: 0xE9D0AC)],
                                     startPoint: .top, endPoint: .bottom))
                .blur(radius: unit * 0.022)
            // Middle ridge.
            ridgePath(size: size, start: 0.54, end: 0.44, c1: 0.36, c2: 0.66)
                .fill(LinearGradient(colors: [Color(hex: 0xE2BE94), Color(hex: 0xCB9F71)],
                                     startPoint: .top, endPoint: .bottom))
                .blur(radius: unit * 0.016)
            // Near ridge.
            ridgePath(size: size, start: 0.70, end: 0.60, c1: 0.50, c2: 0.82)
                .fill(LinearGradient(colors: [Color(hex: 0xC08E5F), Color(hex: 0x8A6040)],
                                     startPoint: .top, endPoint: .bottom))
                .blur(radius: unit * 0.012)
            // Crest light along the near ridge.
            crestPath(size: size, start: 0.70, end: 0.60, c1: 0.50, c2: 0.82)
                .stroke(Color(hex: 0xFFF4E2).opacity(0.55), lineWidth: unit * 0.006)
                .blur(radius: unit * 0.010)
                .blendMode(.plusLighter)
            // Warm bounce off the sand, low and to the right.
            Ellipse()
                .fill(Color(hex: 0xF3C79A).opacity(0.35))
                .frame(width: size.width * 0.9, height: size.height * 0.26)
                .position(x: size.width * 0.82, y: size.height * 0.66)
                .blur(radius: unit * 0.12)
                .blendMode(.plusLighter)
        }
    }

    private func ridgePath(size: CGSize, start: Double, end: Double,
                           c1: Double, c2: Double) -> Path {
        Path { path in
            path.move(to: CGPoint(x: 0, y: size.height * start))
            path.addCurve(to: CGPoint(x: size.width, y: size.height * end),
                          control1: CGPoint(x: size.width * 0.34, y: size.height * c1),
                          control2: CGPoint(x: size.width * 0.70, y: size.height * c2))
            path.addLine(to: CGPoint(x: size.width, y: size.height))
            path.addLine(to: CGPoint(x: 0, y: size.height))
            path.closeSubpath()
        }
    }

    private func crestPath(size: CGSize, start: Double, end: Double,
                           c1: Double, c2: Double) -> Path {
        Path { path in
            path.move(to: CGPoint(x: 0, y: size.height * start))
            path.addCurve(to: CGPoint(x: size.width, y: size.height * end),
                          control1: CGPoint(x: size.width * 0.34, y: size.height * c1),
                          control2: CGPoint(x: size.width * 0.70, y: size.height * c2))
        }
    }

    // MARK: polar night

    /// An aurora over a snowfield: two curtains of vertical rays, a star field, a cold line
    /// of light at the horizon and a faint reflection in the snow below it.
    @ViewBuilder
    private func polarNight(size: CGSize, unit: CGFloat) -> some View {
        auroraCurtain(size: size, unit: unit,
                      from: CGPoint(x: -0.06, y: 0.22), to: CGPoint(x: 1.06, y: 0.12),
                      c1: CGPoint(x: 0.28, y: -0.04), c2: CGPoint(x: 0.70, y: 0.30),
                      color: Color(hex: 0x7BF0BE), rays: 26, peak: 0.34, seed: 0x1234_5678)
        auroraCurtain(size: size, unit: unit,
                      from: CGPoint(x: -0.06, y: 0.36), to: CGPoint(x: 1.06, y: 0.26),
                      c1: CGPoint(x: 0.32, y: 0.12), c2: CGPoint(x: 0.66, y: 0.46),
                      color: Color(hex: 0x8E7BF0), rays: 20, peak: 0.18, seed: 0x9ABC_DEF0)
        polarStars(size: size, unit: unit)
        let horizon = size.height * 0.74
        // Snowfield: a long, soft falloff rather than a visible edge.
        Rectangle()
            .fill(LinearGradient(colors: [Color(hex: 0x0B1526).opacity(0.20),
                                          Color(hex: 0x0B1526).opacity(0.55),
                                          Color(hex: 0x02040A).opacity(0.92)],
                                 startPoint: .top, endPoint: .bottom))
            .frame(width: size.width, height: size.height - horizon + size.height * 0.10)
            .position(x: size.width / 2, y: horizon + (size.height - horizon) / 2)
            .blur(radius: unit * 0.05)
        // The cold line of the horizon, wide and faint.
        Ellipse()
            .fill(Color(hex: 0x5C9FBC).opacity(0.22))
            .frame(width: size.width * 1.3, height: size.height * 0.05)
            .position(x: size.width * 0.5, y: horizon)
            .blur(radius: unit * 0.045)
            .blendMode(.plusLighter)
        // Aurora reflected in the snow.
        Ellipse()
            .fill(Color(hex: 0x6FE3B0).opacity(0.20))
            .frame(width: size.width * 0.55, height: size.height * 0.10)
            .position(x: size.width * 0.40, y: horizon + size.height * 0.05)
            .blur(radius: unit * 0.06)
            .blendMode(.plusLighter)
    }

    private func auroraCurtain(size: CGSize, unit: CGFloat, from: CGPoint, to: CGPoint,
                               c1: CGPoint, c2: CGPoint, color: Color,
                               rays: Int, peak: Double, seed: UInt64) -> some View {
        Canvas { context, canvasSize in
            var state = seed
            func next() -> Double {
                state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
                return Double((state >> 33) & 0x7F_FFFF) / Double(0x7F_FFFF)
            }
            func point(_ t: Double) -> CGPoint {
                let mt = 1 - t
                let x = mt * mt * mt * from.x + 3 * mt * mt * t * c1.x + 3 * mt * t * t * c2.x + t * t * t * to.x
                let y = mt * mt * mt * from.y + 3 * mt * mt * t * c1.y + 3 * mt * t * t * c2.y + t * t * t * to.y
                return CGPoint(x: x * canvasSize.width, y: y * canvasSize.height)
            }
            for index in 0..<rays {
                let t = (Double(index) + next() * 0.9) / Double(rays)
                let origin = point(t)
                // Fade the curtain in and out along the arc instead of ending it with a cut.
                let envelope = sin(min(max(t, 0), 1) * .pi)
                let height = (0.10 + next() * 0.20) * canvasSize.height
                let width = (0.018 + next() * 0.030) * canvasSize.width
                let skew = (next() - 0.5) * 0.020 * canvasSize.width
                let alpha = peak * (0.30 + next() * 0.70) * (0.30 + envelope * 0.70)
                let top = origin.y - height * 0.14
                let path = Path { path in
                    path.move(to: CGPoint(x: origin.x - width / 2, y: top))
                    path.addLine(to: CGPoint(x: origin.x + width / 2, y: top))
                    path.addLine(to: CGPoint(x: origin.x + width / 2 + skew, y: top + height))
                    path.addLine(to: CGPoint(x: origin.x - width / 2 + skew, y: top + height))
                    path.closeSubpath()
                }
                context.fill(path, with: .linearGradient(
                    Gradient(colors: [color.opacity(0), color.opacity(alpha),
                                      color.opacity(alpha * 0.45), color.opacity(0)]),
                    startPoint: CGPoint(x: origin.x, y: top),
                    endPoint: CGPoint(x: origin.x + skew, y: top + height)))
            }
        }
        .blur(radius: unit * 0.030)
        .blendMode(.plusLighter)
    }

    /// A hand-scattered star field: deterministic, denser towards the top, never on a grid.
    private func polarStars(size: CGSize, unit: CGFloat) -> some View {
        Canvas { context, _ in
            var state: UInt64 = 0x5DEE_CE66_D1CE_1234
            func next() -> Double {
                state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
                return Double((state >> 33) & 0x7F_FFFF) / Double(0x7F_FFFF)
            }
            for index in 0..<190 {
                let x = next()
                let y = pow(next(), 1.30) * 0.68
                let bright = next()
                // A handful of stars get a soft halo; the rest are single pixels.
                let radius = 0.5 + bright * 1.3
                let alpha = 0.25 + bright * 0.70
                if index % 17 == 0 {
                    let halo = radius * 5
                    let rect = CGRect(x: x * size.width - halo / 2, y: y * size.height - halo / 2,
                                      width: halo, height: halo)
                    context.fill(Path(ellipseIn: rect), with: .color(.white.opacity(alpha * 0.22)))
                }
                let rect = CGRect(x: x * size.width, y: y * size.height,
                                  width: radius, height: radius)
                context.fill(Path(ellipseIn: rect), with: .color(.white.opacity(alpha)))
            }
        }
        .blendMode(.plusLighter)
    }

    // MARK: finishing

    /// Corners pulled down slightly, so the eye stays in the middle of the window.
    private func vignette(size: CGSize) -> some View {
        RadialGradient(colors: [.clear, Color(hex: 0x000000).opacity(wash.isDark ? 0.28 : 0.07)],
                       center: .center,
                       startRadius: min(size.width, size.height) * 0.34,
                       endRadius: max(size.width, size.height) * 0.82)
    }

    @ViewBuilder
    private var grain: some View {
        if let grain = HarborGrain.image {
            Image(nsImage: grain)
                .resizable(resizingMode: .tile)
                .opacity(0.06)
                .blendMode(.overlay)
        }
    }
}
