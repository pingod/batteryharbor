import AppKit
import Combine

/// Tracks whether any of the app's windows is actually on screen, so ambient animations can
/// stop when they cannot be seen.
///
/// `onDisappear` is not enough: a panel that stays ordered-in behind another app, or a main
/// window that is minimised, keeps its SwiftUI views alive and its `repeatForever` animations
/// compositing. `NSWindow.occlusionState` is the only signal that covers those cases.
///
/// Window tracking is explicit rather than a scan of `NSApp.windows`: AppKit also owns menu-bar
/// and helper windows whose `isVisible` is not a useful signal for our content.
@MainActor
final class HarborWindowActivity: ObservableObject {
    /// True when at least one tracked window is visible and not occluded.
    @Published private(set) var animationsEnabled = false

    /// Written only on the main actor. Marked unsafe because `deinit` is non-isolated and must
    /// still unregister: this instance lives as long as the app, but leaving blocks registered
    /// in NotificationCenter outlives the object otherwise.
    nonisolated(unsafe) private var observers: [NSObjectProtocol] = []

    private struct WeakWindow {
        weak var value: NSWindow?
    }
    private var trackedWindows: [WeakWindow] = []

    init() {
        let center = NotificationCenter.default
        let names: [Notification.Name] = [
            NSWindow.didChangeOcclusionStateNotification,
            NSWindow.didMiniaturizeNotification,
            NSWindow.didDeminiaturizeNotification
        ]
        for name in names {
            let token = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                // Deferred: the notification is delivered before the window's state settles.
                DispatchQueue.main.async { self?.update() }
            }
            observers.append(token)
        }
    }

    deinit {
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
    }

    /// Registers a window whose visibility should drive ambient animations. Weak, so a closed
    /// and released window does not keep the tracker (or the app) alive.
    func track(_ window: NSWindow) {
        trackedWindows.removeAll { $0.value == nil }
        if !trackedWindows.contains(where: { $0.value === window }) {
            trackedWindows.append(WeakWindow(value: window))
        }
        update()
    }

    /// Called after a window is ordered in or out, where no notification is guaranteed.
    func update() {
        trackedWindows.removeAll { $0.value == nil }
        let visible = trackedWindows.contains { entry in
            guard let window = entry.value else { return false }
            return window.isVisible
                && !window.isMiniaturized
                && window.occlusionState.contains(.visible)
                && window.frame.width > 1 && window.frame.height > 1
        }
        if visible != animationsEnabled { animationsEnabled = visible }
    }
}
