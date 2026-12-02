import Foundation

/// macOS stores the Input Monitoring grant against the code signature that asked for it, so
/// a build with a different signature is not covered by that record: the switch in System
/// Settings stays on while this process is still denied. That is the state a user reaches by
/// granting the permission and getting the same "needs permission" banner anyway, because the
/// record points at a binary that no longer exists. Asking again cannot change it — only a
/// fresh record can — so the UI has to tell this denial apart from a user who simply has not
/// granted yet, instead of sending them back to the same switch.
public enum InputMonitoringRepair {
    /// How long the pane gets before the UI mentions the reset. The switch cannot work while
    /// the record is stale, so this only decides when to say so — never whether to act.
    public static let grace: TimeInterval = 15

    /// True once the user has been sent to the pane and has had time to come back still
    /// denied: the switch demonstrably does not apply to this build.
    public static func needsReset(state: InputMonitoringState, visitedAt: Date?, now: Date,
                                  grace: TimeInterval = InputMonitoringRepair.grace) -> Bool {
        guard state == .denied, let visitedAt else { return false }
        return now.timeIntervalSince(visitedAt) >= grace
    }
}