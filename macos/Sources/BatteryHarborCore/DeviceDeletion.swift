import Foundation

/// How a deleted device is allowed to come back.
///
/// A device deleted while connected is only hidden for the moment: the user can bring it
/// back with an explicit rescan. A device deleted while offline is treated as "not in use"
/// and stays hidden until it really connects again, which is also what makes a never-seen
/// placeholder appear automatically on its first connection.
public enum DeviceDeletionState: String, CaseIterable, Sendable {
    case untilRescan
    case untilReconnect
}

/// Pure rules behind delete / rescan / auto-discovery. Kept free of AppKit and UserDefaults so
/// the behaviour can be pinned down without a radio or a window.
public enum DeviceDeletionPolicy {
    /// The state recorded when the user deletes a device.
    public static func state(isOnline: Bool) -> DeviceDeletionState {
        isOnline ? .untilRescan : .untilReconnect
    }

    /// Automatic reloads must never resurrect a device the user deleted while it was online.
    /// An offline deletion may only clear when the device has genuinely reconnected.
    public static func shouldRestoreOnReload(_ state: DeviceDeletionState, isOnlineNow: Bool) -> Bool {
        state == .untilReconnect && isOnlineNow
    }

    /// What an explicit "rescan" does to one deletion record.
    public enum RescanOutcome: Equatable, Sendable {
        /// Keep the record as it is.
        case keep
        /// The device is online now: remove the record and show it again.
        case restore
        /// It was deleted while online but is offline now: keep it hidden until it reconnects.
        case waitForReconnect
    }

    public static func rescanOutcome(_ state: DeviceDeletionState, isOnlineNow: Bool) -> RescanOutcome {
        switch state {
        case .untilReconnect:
            return .keep
        case .untilRescan:
            return isOnlineNow ? .restore : .waitForReconnect
        }
    }
}
