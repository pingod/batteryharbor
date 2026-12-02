import AppKit
import ImageIO
import UniformTypeIdentifiers

/// Downsampled wallpaper decoding.
///
/// Decoded image memory is width × height × 4 bytes regardless of file size, so a 24 MP
/// phone photo is ~96 MB once decoded — and the app used to keep exactly that alive for the
/// whole session while blurring it in real time. Everything here goes through ImageIO's
/// thumbnail path instead, which never materialises the full-resolution bitmap.
enum HarborImageIO {
    /// Longest-edge cap for the image behind the window. 2400 px covers a 1200 pt window on a
    /// 2× display and costs ~15.4 MB decoded at 3:2; 2560 px measured 17.5 MB, over budget.
    static let backgroundMaxPixelSize: CGFloat = 2400
    /// Longest-edge cap for gallery tiles and the 392 pt mini-window preview.
    static let thumbMaxPixelSize: CGFloat = 800

    /// Decodes `url` straight to a bitmap no larger than `maxPixelSize` on its long edge.
    /// `kCGImageSourceCreateThumbnailFromImageAlways` is required: without it ImageIO refuses
    /// to synthesise a thumbnail for a source that has no embedded one. The transform key
    /// applies the EXIF orientation, which a plain CGImage draw would ignore.
    static func downsample(url: URL, maxPixelSize: CGFloat) -> CGImage? {
        let sourceOptions = [kCGImageSourceShouldCache: false] as CFDictionary
        guard let source = CGImageSourceCreateWithURL(url as CFURL, sourceOptions) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixelSize,
            // Decode here, on whatever thread this runs on, rather than later on the main thread.
            kCGImageSourceShouldCacheImmediately: true
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    /// The file's pixel dimensions without decoding it, for the support report and diagnostics.
    static func pixelSize(url: URL) -> CGSize? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Double,
              let height = properties[kCGImagePropertyPixelHeight] as? Double else { return nil }
        return CGSize(width: width, height: height)
    }
}

/// Average tone of a wallpaper: luminance decides the ink, the color is the window's
/// fallback so a rebuilt backdrop never flashes the near-white canvas.
struct HarborImageSample {
    let luminance: Double
    let averageColor: NSColor
}

/// Relative luminance (0…1) and average RGB on a 12×12 grid. Runs on an already-small image,
/// so the cost is the context, not the decode.
enum HarborLuminance {
    static func sample(_ image: CGImage) -> HarborImageSample {
        let side = 12
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        let space = CGColorSpaceCreateDeviceRGB()
        let info = CGImageAlphaInfo.premultipliedLast.rawValue
        let sample: HarborImageSample? = pixels.withUnsafeMutableBytes { buffer -> HarborImageSample? in
            guard let base = buffer.baseAddress,
                  let context = CGContext(data: base, width: side, height: side,
                                          bitsPerComponent: 8, bytesPerRow: side * 4,
                                          space: space, bitmapInfo: info) else { return nil }
            context.interpolationQuality = .medium
            context.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
            let bytes = buffer.bindMemory(to: UInt8.self)
            var total = 0.0
            var red = 0.0
            var green = 0.0
            var blue = 0.0
            for index in 0..<(side * side) {
                let offset = index * 4
                let r = Double(bytes[offset]) / 255
                let g = Double(bytes[offset + 1]) / 255
                let b = Double(bytes[offset + 2]) / 255
                total += 0.2126 * r + 0.7152 * g + 0.0722 * b
                red += r
                green += g
                blue += b
            }
            let count = Double(side * side)
            return HarborImageSample(luminance: total / count,
                                     averageColor: NSColor(srgbRed: red / count,
                                                           green: green / count,
                                                           blue: blue / count,
                                                           alpha: 1))
        }
        return sample ?? HarborImageSample(luminance: 0.5, averageColor: .black)
    }
}

extension NSColor {
    /// The color the view actually shows after its black dim overlay.
    func harborDimmed(by fraction: Double) -> NSColor {
        guard let rgb = usingColorSpace(.sRGB) else { return self }
        let scale = 1 - min(max(fraction, 0), 1)
        return NSColor(srgbRed: rgb.redComponent * scale,
                       green: rgb.greenComponent * scale,
                       blue: rgb.blueComponent * scale,
                       alpha: 1)
    }
}

/// One decoded wallpaper at the two sizes the UI actually draws. `CGImage` is immutable and
/// thread-safe once created, so passing it across the decode boundary is safe; the type is
/// marked accordingly rather than making the store `@unchecked Sendable`.
///
/// `proxyImage`/`thumbImage` are cached, not rebuilt. SwiftUI compares `Image` by the
/// `NSImage` instance it wraps; returning a fresh wrapper on every read made the window
/// reload the wallpaper on any body pass (a section switch re-evaluates the whole window),
/// which showed up as a one-frame white flash over the photo.
final class WallpaperImage: @unchecked Sendable {
    /// Behind the window: ≤2560 px long edge.
    let proxy: CGImage
    /// Gallery tile and mini-window preview: ≤800 px long edge.
    let thumb: CGImage
    /// Average luminance of the thumbnail; drives the ink choice.
    let luminance: Double
    /// Average RGB of the thumbnail; the window's fallback behind the photo.
    let averageColor: NSColor

    /// Built once on first use, on the main thread that draws it.
    private(set) lazy var proxyImage = NSImage(cgImage: proxy,
                                               size: NSSize(width: proxy.width, height: proxy.height))
    private(set) lazy var thumbImage = NSImage(cgImage: thumb,
                                               size: NSSize(width: thumb.width, height: thumb.height))

    init(proxy: CGImage, thumb: CGImage, luminance: Double, averageColor: NSColor) {
        self.proxy = proxy
        self.thumb = thumb
        self.luminance = luminance
        self.averageColor = averageColor
    }

    /// Decoded bytes this instance keeps alive.
    var decodedBytes: Int { proxy.bytesPerRow * proxy.height + thumb.bytesPerRow * thumb.height }
}

enum WallpaperPipeline {
    /// Decodes off the main thread. Both sizes and the luminance come from one pass, so the
    /// file is read once per selection instead of once per size.
    static func prepare(url: URL) async -> WallpaperImage? {
        await Task.detached(priority: .userInitiated) { () -> WallpaperImage? in
            guard let proxy = HarborImageIO.downsample(url: url, maxPixelSize: HarborImageIO.backgroundMaxPixelSize),
                  let thumb = HarborImageIO.downsample(url: url, maxPixelSize: HarborImageIO.thumbMaxPixelSize)
            else { return nil }
            let sample = HarborLuminance.sample(thumb)
            return WallpaperImage(proxy: proxy, thumb: thumb,
                                  luminance: sample.luminance, averageColor: sample.averageColor)
        }.value
    }

    /// Synchronous variant for launch, where the store must publish a usable backdrop before
    /// the first frame. Same downsampling, so it still never decodes the full image.
    static func prepareImmediately(url: URL) -> WallpaperImage? {
        guard let proxy = HarborImageIO.downsample(url: url, maxPixelSize: HarborImageIO.backgroundMaxPixelSize),
              let thumb = HarborImageIO.downsample(url: url, maxPixelSize: HarborImageIO.thumbMaxPixelSize)
        else { return nil }
        let sample = HarborLuminance.sample(thumb)
        return WallpaperImage(proxy: proxy, thumb: thumb,
                              luminance: sample.luminance, averageColor: sample.averageColor)
    }
}
