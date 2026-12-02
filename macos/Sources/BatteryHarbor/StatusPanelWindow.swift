import AppKit
import Combine
import QuartzCore
import SwiftUI

final class HarborPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// A borderless, non-activating glass panel anchored under the status item. Replaces
/// NSPopover so the whole surface can be one Liquid Glass block.
@MainActor
final class StatusPanelController: NSWindowController, NSWindowDelegate {
    private let panelWindow: HarborPanel
    private let store: DeviceStore
    private var updates: UpdateStore { UpdateStore.shared }
    private let windowActivity: HarborWindowActivity

    private var outsideMonitor: Any?
    private var localMonitor: Any?
    private var hideWorkItem: DispatchWorkItem?
    private weak var anchorButton: NSStatusBarButton?
    private var observations = Set<AnyCancellable>()
    private var sessionIsOpen = false
    private var resizeScheduled = false

    /// One spring-like curve is shared by the surface scale and the window fade so the
    /// glass and everything inside it move as a single card.
    private static let entranceDuration: CFTimeInterval = 0.24
    private static let exitDuration: CFTimeInterval = 0.16
    private static let entranceScale: CGFloat = 0.965
    private static let exitScale: CGFloat = 0.978
    private static let motionCurve = CAMediaTimingFunction(controlPoints: 0.18, 0.92, 0.26, 1)

    private static let maxPanelSize = NSSize(width: PanelMetrics.width, height: PanelMetrics.maxHeight)

    var isShown: Bool { sessionIsOpen && panelWindow.isVisible }

    init(windowActivity: HarborWindowActivity,
         store: DeviceStore, appearance: AppearanceStore, router _: AppRouter,
         openWindow: @escaping () -> Void, openSettings: @escaping () -> Void,
         quit: @escaping () -> Void) {
        self.store = store
        self.windowActivity = windowActivity

        let content = HarborAnimationGate(activity: windowActivity) {
            StatusPanel(store: store, appearance: appearance, updates: UpdateStore.shared,
                        openWindow: openWindow, openSettings: openSettings, quit: quit)
                .environmentObject(appearance)
        }
        let hosting = NSHostingView(rootView: content)
        // The surrounding window owns the viewport; the scroll view takes the remaining
        // height after the fixed chrome, without imposing its document's intrinsic size.
        hosting.sizingOptions = []
        hosting.frame = NSRect(origin: .zero, size: Self.maxPanelSize)

        let panel = HarborPanel(contentRect: NSRect(origin: .zero, size: Self.maxPanelSize),
                                styleMask: [.borderless, .nonactivatingPanel],
                                backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.isFloatingPanel = true
        panel.level = .statusBar
        panel.collectionBehavior = [.transient, .ignoresCycle, .fullScreenAuxiliary]
        panel.hidesOnDeactivate = false // Go through the same session cleanup on deactivation.
        panel.isReleasedWhenClosed = false
        panel.animationBehavior = .none
        panel.becomesKeyOnlyIfNeeded = false
        panel.isMovable = false
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.contentView = Self.makeSurface(content: hosting)
        self.panelWindow = panel
        super.init(window: panel)
        panel.delegate = self
        windowActivity.track(panel)

        store.objectWillChange.sink { [weak self] _ in self?.scheduleResize() }
            .store(in: &observations)
        updates.objectWillChange.sink { [weak self] _ in self?.scheduleResize() }
            .store(in: &observations)
        NotificationCenter.default.publisher(for: NSApplication.didChangeScreenParametersNotification)
            .sink { [weak self] _ in self?.scheduleResize() }
            .store(in: &observations)
        NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)
            .sink { [weak self] _ in self?.dismiss(animated: false) }
            .store(in: &observations)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    // MARK: surface

    private static func makeSurface(content: NSView) -> NSView {
        content.translatesAutoresizingMaskIntoConstraints = false
        let surface: NSView
        if #available(macOS 26.0, *) {
            let glass = NSGlassEffectView()
            glass.style = .regular
            glass.cornerRadius = 26
            glass.tintColor = NSColor(name: nil) { appearance in
                appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                    ? NSColor(white: 0.05, alpha: 0.10)
                    : NSColor(white: 1.0, alpha: 0.06)
            }
            // NSGlassEffectView rounds its glass, but its hosted content and the
            // backing layer stay rectangular unless we clip them explicitly. Without
            // this, a square halo shows behind the rounded panel.
            glass.wantsLayer = true
            glass.layer?.cornerRadius = 26
            glass.layer?.cornerCurve = .continuous
            glass.layer?.masksToBounds = true
            glass.contentView = content
            content.wantsLayer = true
            content.layer?.cornerRadius = 26
            content.layer?.cornerCurve = .continuous
            content.layer?.masksToBounds = true
            NSLayoutConstraint.activate([
                content.leadingAnchor.constraint(equalTo: glass.leadingAnchor),
                content.trailingAnchor.constraint(equalTo: glass.trailingAnchor),
                content.topAnchor.constraint(equalTo: glass.topAnchor),
                content.bottomAnchor.constraint(equalTo: glass.bottomAnchor),
            ])
            surface = glass
        } else {
            let effect = NSVisualEffectView()
            effect.material = .hudWindow
            effect.blendingMode = .behindWindow
            effect.state = .active
            effect.wantsLayer = true
            effect.layer?.cornerRadius = 26
            effect.layer?.cornerCurve = .continuous
            effect.layer?.masksToBounds = true
            effect.addSubview(content)
            NSLayoutConstraint.activate([
                content.leadingAnchor.constraint(equalTo: effect.leadingAnchor),
                content.trailingAnchor.constraint(equalTo: effect.trailingAnchor),
                content.topAnchor.constraint(equalTo: effect.topAnchor),
                content.bottomAnchor.constraint(equalTo: effect.bottomAnchor),
            ])
            surface = effect
        }

        // The window's content view is the animation container: scaling it scales the
        // glass surface and the SwiftUI content together, so nothing can lag behind.
        let container = NSView(frame: NSRect(origin: .zero, size: Self.maxPanelSize))
        container.wantsLayer = true
        container.layer?.cornerRadius = 26
        container.layer?.cornerCurve = .continuous
        container.layer?.masksToBounds = true
        container.autoresizingMask = [.width, .height]
        surface.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(surface)
        NSLayoutConstraint.activate([
            surface.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            surface.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            surface.topAnchor.constraint(equalTo: container.topAnchor),
            surface.bottomAnchor.constraint(equalTo: container.bottomAnchor),
        ])
        return container
    }

    // MARK: motion

    /// A transform that scales around the top edge, where the panel meets the menu bar.
    private func surfaceTransform(scale: CGFloat, layer: CALayer) -> CATransform3D {
        // CALayer applies the transform relative to its anchorPoint, not to bounds.origin.
        let x = (0.5 - layer.anchorPoint.x) * layer.bounds.width
        let y = ((layer.isGeometryFlipped ? 0 : 1) - layer.anchorPoint.y) * layer.bounds.height
        var transform = CATransform3DIdentity
        transform = CATransform3DTranslate(transform, x, y, 0)
        transform = CATransform3DScale(transform, scale, scale, 1)
        transform = CATransform3DTranslate(transform, -x, -y, 0)
        return transform
    }

    private func applySurfaceScale(_ scale: CGFloat, animated: Bool, duration: CFTimeInterval) {
        guard let layer = panelWindow.contentView?.layer else { return }
        let from = animated ? (layer.presentation()?.transform ?? layer.transform) : layer.transform
        let target = surfaceTransform(scale: scale, layer: layer)
        layer.removeAnimation(forKey: "surfaceScale")

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.transform = target
        CATransaction.commit()

        guard animated, !CATransform3DEqualToTransform(from, target) else { return }
        let animation = CABasicAnimation(keyPath: "transform")
        animation.fromValue = NSValue(caTransform3D: from)
        animation.toValue = NSValue(caTransform3D: target)
        animation.duration = duration
        animation.timingFunction = Self.motionCurve
        layer.add(animation, forKey: "surfaceScale")
    }

    // MARK: layout

    private func anchoredFrame(relativeTo button: NSStatusBarButton) -> NSRect? {
        guard let buttonWindow = button.window,
              let screen = buttonWindow.screen ?? NSScreen.main else { return nil }
        let buttonRect = buttonWindow.convertToScreen(button.convert(button.bounds, to: nil))
        let visible = screen.visibleFrame
        let inset: CGFloat = 8
        let width = PanelMetrics.width
        let height = min(PanelMetrics(store: store, updateStore: updates).height, max(1, visible.height - 2 * inset))
        let left = visible.minX + inset
        let right = max(left, visible.maxX - width - inset)
        let x = min(max(buttonRect.midX - width / 2, left), right)
        return NSRect(x: x, y: visible.maxY - inset - height, width: width, height: height)
    }

    private func scheduleResize() {
        guard sessionIsOpen, !resizeScheduled else { return }
        resizeScheduled = true
        // objectWillChange fires before the assignments. Wait until all rows, permissions
        // and scope from this publication are readable, then change frame once as a unit.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.resizeScheduled = false
            guard self.sessionIsOpen, let button = self.anchorButton,
                  let frame = self.anchoredFrame(relativeTo: button), frame != self.panelWindow.frame else { return }
            self.panelWindow.setFrame(frame, display: false, animate: false)
            self.panelWindow.invalidateShadow()
        }
    }

    // MARK: show / hide

    func toggle(relativeTo button: NSStatusBarButton) {
        if isShown { hide() }
        else { show(relativeTo: button) }
    }

    func show(relativeTo button: NSStatusBarButton) {
        guard !isShown else { return }
        if hideWorkItem != nil { finishHiding() }
        store.setPanelOfflineRecordsVisible(false)
        store.reload()
        guard let frame = anchoredFrame(relativeTo: button) else { return }
        anchorButton = button
        sessionIsOpen = true
        panelWindow.setFrame(frame, display: false, animate: false)
        panelWindow.contentView?.layoutSubtreeIfNeeded()

        let animate = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        applySurfaceScale(animate ? Self.entranceScale : 1, animated: false, duration: 0)
        panelWindow.alphaValue = animate ? 0 : 1
        panelWindow.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        DispatchQueue.main.async { [weak self] in self?.windowActivity.update() }
        guard sessionIsOpen else { return }

        if animate {
            // Glass + content are one surface, including while it opens.
            applySurfaceScale(1, animated: true, duration: Self.entranceDuration)
            NSAnimationContext.runAnimationGroup { context in
                context.duration = Self.entranceDuration
                context.timingFunction = Self.motionCurve
                panelWindow.animator().alphaValue = 1
            }
        }
        installMonitors()
    }

    func hide() { dismiss(animated: true) }

    func windowDidResignKey(_ notification: Notification) {
        dismiss(animated: false)
    }

    private func dismiss(animated: Bool) {
        guard sessionIsOpen else { return }
        sessionIsOpen = false
        removeMonitors()
        guard animated, panelWindow.isVisible, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            finishHiding()
            return
        }
        applySurfaceScale(Self.exitScale, animated: true, duration: Self.exitDuration)
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Self.exitDuration
            context.timingFunction = Self.motionCurve
            panelWindow.animator().alphaValue = 0
        }
        let work = DispatchWorkItem { [weak self] in self?.finishHiding() }
        hideWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.exitDuration + 0.02, execute: work)
    }

    private func finishHiding() {
        hideWorkItem?.cancel()
        hideWorkItem = nil
        panelWindow.orderOut(nil)
        panelWindow.alphaValue = 1
        applySurfaceScale(1, animated: false, duration: 0)
        anchorButton = nil
        // Leave the outgoing list intact while it fades; never persist the override.
        store.setPanelOfflineRecordsVisible(false)
        DispatchQueue.main.async { [weak self] in self?.windowActivity.update() }
    }

    // MARK: monitors

    private func installMonitors() {
        removeMonitors()
        let mask: NSEvent.EventTypeMask = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        outsideMonitor = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] _ in
            let point = NSEvent.mouseLocation
            Task { @MainActor in
                guard let self, self.isShown else { return }
                if self.isPointInStatusItem(point) || self.panelWindow.frame.contains(point) { return }
                self.hide()
            }
        }
        localMonitor = NSEvent.addLocalMonitorForEvents(matching: mask.union(.keyDown)) { [weak self] event in
            guard let self, self.isShown else { return event }
            if event.type == .keyDown {
                guard event.keyCode == 53, self.panelWindow.isKeyWindow else { return event }
                self.hide()
                return nil
            }
            if self.isPointInStatusItem(NSEvent.mouseLocation) { return event }
            if event.window !== self.panelWindow { self.hide() }
            return event
        }
    }

    private func removeMonitors() {
        if let outsideMonitor { NSEvent.removeMonitor(outsideMonitor) }
        if let localMonitor { NSEvent.removeMonitor(localMonitor) }
        outsideMonitor = nil
        localMonitor = nil
    }

    private func isPointInStatusItem(_ point: NSPoint) -> Bool {
        guard let button = anchorButton, let window = button.window else { return false }
        return window.convertToScreen(button.convert(button.bounds, to: nil)).contains(point)
    }
}
