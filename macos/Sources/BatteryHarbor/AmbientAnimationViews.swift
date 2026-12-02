import AppKit
import SwiftUI

/// Observes `HarborWindowActivity` and republishes its current value as the SwiftUI
/// environment flag. Observing must happen in a view: `.environment(\.key, activity.value)`
/// applied once at window creation captures a plain `Bool` and never refreshes.
struct HarborAnimationGate<Content: View>: View {
    @ObservedObject var activity: HarborWindowActivity
    private let content: Content

    init(activity: HarborWindowActivity, @ViewBuilder content: () -> Content) {
        self.activity = activity
        self.content = content()
    }

    var body: some View {
        content.environment(\.harborAnimationsEnabled, activity.animationsEnabled)
    }
}

/// Keeps ambient animations alive while a window is visible, without the per-frame SwiftUI
/// cost of `repeatForever`. Core Animation runs these animations in the render server; the
/// app process only contributes when the layer tree changes.
///
/// These views deliberately use plain `CALayer`s instead of SwiftUI `Shape` animations:
/// animating a SwiftUI view's `scaleEffect` invalidates the hosting view's whole display
/// list on every frame (measured at ~30% CPU for four 2×11 pt bars on an M4), while a layer
/// animation of the same bars stays below 1%.
struct HarborWatchBarsLayer: NSViewRepresentable {
    let animating: Bool

    func makeNSView(context: Context) -> HarborWatchBarsHostView {
        HarborWatchBarsHostView()
    }

    func updateNSView(_ nsView: HarborWatchBarsHostView, context: Context) {
        nsView.setAnimating(animating)
    }
}

final class HarborWatchBarsHostView: NSView {
    private let heights: [CGFloat] = [5, 9, 6, 11]
    private let barWidth: CGFloat = 2
    private let spacing: CGFloat = 2
    private var bars: [CALayer] = []
    private var animating = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        for _ in heights.indices {
            let bar = CALayer()
            bar.anchorPoint = CGPoint(x: 0.5, y: 0)
            bar.cornerRadius = barWidth / 2
            bar.masksToBounds = false
            layer?.addSublayer(bar)
            bars.append(bar)
        }
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var intrinsicContentSize: NSSize {
        NSSize(width: CGFloat(heights.count) * barWidth + CGFloat(heights.count - 1) * spacing,
               height: heights.max() ?? 0)
    }

    override func layout() {
        super.layout()
        // Rebuilding a layer tree must not introduce implicit fades every time SwiftUI
        // re-evaluates the parent view.
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        var x: CGFloat = 0
        for (index, bar) in bars.enumerated() {
            bar.bounds = CGRect(x: 0, y: 0, width: barWidth, height: heights[index])
            bar.position = CGPoint(x: x + barWidth / 2, y: 0)
            bar.backgroundColor = fillColor(at: index).cgColor
            if !animating { bar.transform = CATransform3DMakeScale(1, 0.55, 1) }
            x += barWidth + spacing
        }
        CATransaction.commit()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsLayout = true
    }

    func setAnimating(_ on: Bool) {
        guard on != animating else { return }
        animating = on
        if on { startAnimations() } else { stopAnimations() }
    }

    /// Internal, for the Core Animation regression test: zero when stopped, four when
    /// every bar is breathing.
    var activeAnimationCount: Int {
        bars.reduce(0) { $0 + (($1.animationKeys() ?? []).count) }
    }

    private func fillColor(at index: Int) -> NSColor {
        let opacity = 0.55 + CGFloat(index) * 0.10
        return NSColor(Color.harborGreen).withAlphaComponent(opacity)
    }

    private func startAnimations() {
        let now = CACurrentMediaTime()
        for (index, bar) in bars.enumerated() {
            bar.removeAnimation(forKey: "breathe")
            bar.transform = CATransform3DIdentity
            let animation = CABasicAnimation(keyPath: "transform.scale.y")
            animation.fromValue = 0.55
            animation.toValue = 1.0
            animation.duration = 0.9
            animation.autoreverses = true
            animation.repeatCount = .infinity
            animation.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            // Same 0.10 s stagger as the old SwiftUI version.
            animation.beginTime = now + Double(index) * 0.10
            animation.fillMode = .both
            bar.add(animation, forKey: "breathe")
        }
    }

    private func stopAnimations() {
        for bar in bars {
            bar.removeAnimation(forKey: "breathe")
            bar.transform = CATransform3DMakeScale(1, 0.55, 1)
        }
    }
}

/// The breathing bolt counterpart. `HarborChargeBolt` still uses the SwiftUI `BoltShape`
/// for the static state; this view is only instantiated while the bolt should breathe.
struct HarborBoltPulse: NSViewRepresentable {
    let size: CGFloat

    func makeNSView(context: Context) -> HarborBoltPulseHostView {
        let view = HarborBoltPulseHostView(size: size)
        view.setAnimating(true)
        return view
    }

    func updateNSView(_ nsView: HarborBoltPulseHostView, context: Context) {
        nsView.update(size: size)
        nsView.setAnimating(true)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: HarborBoltPulseHostView,
                      context: Context) -> CGSize? {
        nsView.intrinsicContentSize
    }
}

final class HarborBoltPulseHostView: NSView {
    private let imageView = NSImageView()
    private var symbolSize: CGFloat
    private var animating = false

    init(size: CGFloat) {
        symbolSize = size
        super.init(frame: .zero)
        wantsLayer = true
        imageView.imageScaling = .scaleProportionallyUpOrDown
        imageView.wantsLayer = true
        imageView.layer?.shadowOffset = .zero
        addSubview(imageView)
        applyImage()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var intrinsicContentSize: NSSize {
        let imageSize = imageView.image?.size ?? NSSize(width: symbolSize, height: symbolSize)
        return NSSize(width: ceil(imageSize.width), height: ceil(imageSize.height))
    }

    override func layout() {
        super.layout()
        imageView.frame = bounds
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyTint()
    }

    func update(size: CGFloat) {
        guard size != symbolSize else { return }
        symbolSize = size
        applyImage()
    }

    func setAnimating(_ on: Bool) {
        guard on != animating, let layer = imageView.layer else { return }
        animating = on
        if on {
            layer.removeAnimation(forKey: "breathe")
            let group = CAAnimationGroup()
            group.animations = [scaleAnimation(), opacityAnimation()]
            group.duration = 1.1
            group.autoreverses = true
            group.repeatCount = .infinity
            group.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            layer.add(group, forKey: "breathe")
        } else {
            layer.removeAnimation(forKey: "breathe")
            layer.opacity = 0.55
            layer.transform = CATransform3DMakeScale(0.94, 0.94, 1)
        }
    }

    /// Internal, for the Core Animation regression test.
    var activeAnimationCount: Int {
        imageView.layer?.animationKeys()?.count ?? 0
    }

    private func applyImage() {
        let configuration = NSImage.SymbolConfiguration(pointSize: symbolSize, weight: .bold)
        imageView.image = NSImage(systemSymbolName: "bolt.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(configuration)
        imageView.layer?.shadowRadius = symbolSize * 0.55
        imageView.layer?.shadowOpacity = 0.85
        imageView.layer?.shadowOffset = .zero
        applyTint()
        invalidateIntrinsicContentSize()
    }

    private func applyTint() {
        let tint = NSColor(Color.harborGreen)
        imageView.contentTintColor = tint
        imageView.layer?.shadowColor = tint.cgColor
    }

    private func scaleAnimation() -> CABasicAnimation {
        let animation = CABasicAnimation(keyPath: "transform.scale")
        animation.fromValue = 0.94
        animation.toValue = 1.12
        animation.duration = 1.1
        return animation
    }

    private func opacityAnimation() -> CABasicAnimation {
        let animation = CABasicAnimation(keyPath: "opacity")
        animation.fromValue = 0.55
        animation.toValue = 1.0
        animation.duration = 1.1
        return animation
    }
}
