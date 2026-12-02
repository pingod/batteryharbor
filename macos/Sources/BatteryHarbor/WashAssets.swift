import AppKit

/// The four built-in wallpapers are shipped as graded artwork (2560×1707 HEIC, ~1.3 MB for
/// all eight files including the thumbnails).
///
/// Thumbnails are tiny (640×400, ~15 KB each) and stay cached: the gallery draws all four at
/// once. Full-size artwork is ~17 MB decoded each, so only the selected wash is kept and the
/// cache is bounded — decoding all four to browse the gallery used to hold ~70 MB for the
/// rest of the session.
@MainActor
enum HarborWashAssets {
    private static var thumbs: [BackgroundWash: NSImage] = [:]
    /// Full-size artwork, keyed by wash. Bounded by `select(_:)`, which drops every wash that
    /// is not the one behind the window: a redraw must never re-decode 17 MB, but browsing the
    /// gallery must not pin all four either.
    private static var full: [BackgroundWash: NSImage] = [:]

    /// The cached full-size artwork for `wash`, if it is resident.
    static func cachedImage(for wash: BackgroundWash) -> NSImage? { full[wash] }

    /// Marks `wash` as the one whose full-size artwork should stay resident.
    static func select(_ wash: BackgroundWash?) {
        if let wash {
            guard full[wash] == nil else {
                // Same wash (or already loaded): just drop the others.
                full = full.filter { $0.key == wash }
                return
            }
            full = [:]
            if let image = load(wash) { full[wash] = image }
        } else {
            full = [:]
        }
    }

    static func image(for wash: BackgroundWash, thumb: Bool = false) -> NSImage? {
        if thumb {
            if let cached = thumbs[wash] { return cached }
            let image = load(wash, thumb: true)
            thumbs[wash] = image
            return image
        }
        if let cached = full[wash] { return cached }
        // A transition can briefly draw the outgoing wash; keep it so the frames do not each
        // pay for a decode. `select(_:)` trims this back to one entry when the switch settles.
        guard let image = load(wash) else { return nil }
        full = full.filter { $0.key == wash }
        full[wash] = image
        return image
    }

    /// True when the bundled artwork is available. `HarborWashArtwork` falls back to the
    /// procedural painting when it is not (a bare `swift build` binary has no bundle).
    static var isAvailable: Bool {
        BackgroundWash.allCases.allSatisfy { url(for: $0, thumb: false) != nil }
    }

    private static func load(_ wash: BackgroundWash, thumb: Bool = false) -> NSImage? {
        guard let url = url(for: wash, thumb: thumb) else { return nil }
        return NSImage(contentsOf: url)
    }

    private static func url(for wash: BackgroundWash, thumb: Bool) -> URL? {
        let name = thumb ? wash.thumbnailName : wash.artworkName
        let file = "\(name).heic"
        for directory in searchDirectories() {
            // Flat layout in the packaged app: Contents/Resources/Wallpapers/<file>.
            let direct = directory.appendingPathComponent("Wallpapers/\(file)")
            if FileManager.default.fileExists(atPath: direct.path) { return direct }
            // SwiftPM resource bundles (`swift run`, `swift test`) or a bundle copied into
            // Contents/Resources by the packaging script.
            guard let entries = try? FileManager.default.contentsOfDirectory(
                at: directory, includingPropertiesForKeys: nil) else { continue }
            for entry in entries where entry.pathExtension == "bundle" {
                // macOS resource bundles keep their payload in Contents/Resources; other
                // platforms put it at the bundle root.
                for nested in [entry.appendingPathComponent("Contents/Resources/Wallpapers/\(file)"),
                               entry.appendingPathComponent("Wallpapers/\(file)")] {
                    if FileManager.default.fileExists(atPath: nested.path) { return nested }
                }
            }
        }
        // Last resort: read the source assets next to this file.
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()   // BatteryHarbor
            .deletingLastPathComponent()   // Resources
            .deletingLastPathComponent()   // Sources
            .deletingLastPathComponent()   // repository root
        let candidate = root.appendingPathComponent("Sources/BatteryHarbor/Resources/Wallpapers/\(file)")
        return FileManager.default.fileExists(atPath: candidate.path) ? candidate : nil
    }

    /// Where the artwork may live, in priority order. Deliberately avoids `Bundle.module`:
    /// its generated accessor traps when the resource bundle is absent, so a packaging
    /// mistake or an unusual launch path would crash instead of falling back to the painted
    /// artwork. Looking the bundle up by name degrades instead.
    private static func searchDirectories() -> [URL] {
        var directories: [URL] = []
        if let resources = Bundle.main.resourceURL { directories.append(resources) }
        // Inside an .app, Contents/Resources is the resource directory; also check the
        // directory holding the executable so a `swift run` build finds the sibling bundle.
        directories.append(Bundle.main.bundleURL)
        directories.append(Bundle.main.bundleURL.appendingPathComponent("Contents/Resources"))
        directories.append(Bundle.main.bundleURL.deletingLastPathComponent())
        return directories
    }
}