//! How a deleted device is allowed to come back.
//!
//! A device deleted while connected is only hidden for the moment: the user can bring it back
//! with an explicit rescan. A device deleted while offline is treated as "not in use" and
//! stays hidden until it really connects again, which is also what makes a never-seen
//! placeholder appear automatically on its first connection.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionState {
    UntilRescan,
    UntilReconnect,
}

/// What an explicit "rescan" does to one deletion record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescanOutcome {
    /// Keep the record as it is.
    Keep,
    /// The device is online now: remove the record and show it again.
    Restore,
    /// It was deleted while online but is offline now: keep it hidden until it reconnects.
    WaitForReconnect,
}

/// The state recorded when the user deletes a device.
pub fn state(is_online: bool) -> DeletionState {
    if is_online {
        DeletionState::UntilRescan
    } else {
        DeletionState::UntilReconnect
    }
}

/// Automatic reloads must never resurrect a device the user deleted while it was online.
/// An offline deletion may only clear when the device has genuinely reconnected.
pub fn should_restore_on_reload(state: DeletionState, is_online_now: bool) -> bool {
    state == DeletionState::UntilReconnect && is_online_now
}

pub fn rescan_outcome(state: DeletionState, is_online_now: bool) -> RescanOutcome {
    match state {
        DeletionState::UntilReconnect => RescanOutcome::Keep,
        DeletionState::UntilRescan if is_online_now => RescanOutcome::Restore,
        DeletionState::UntilRescan => RescanOutcome::WaitForReconnect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_an_online_device_is_temporary() {
        assert_eq!(state(true), DeletionState::UntilRescan);
    }

    #[test]
    fn deleting_an_offline_device_waits_for_reconnect() {
        assert_eq!(state(false), DeletionState::UntilReconnect);
    }

    #[test]
    fn automatic_reload_never_restores_an_online_deletion() {
        assert!(!should_restore_on_reload(DeletionState::UntilRescan, true));
    }

    #[test]
    fn automatic_reload_restores_an_offline_deletion_on_reconnect() {
        assert!(should_restore_on_reload(
            DeletionState::UntilReconnect,
            true
        ));
        assert!(!should_restore_on_reload(
            DeletionState::UntilReconnect,
            false
        ));
    }

    #[test]
    fn rescan_restores_only_a_live_online_deletion() {
        assert_eq!(
            rescan_outcome(DeletionState::UntilRescan, true),
            RescanOutcome::Restore
        );
        assert_eq!(
            rescan_outcome(DeletionState::UntilReconnect, true),
            RescanOutcome::Keep
        );
        assert_eq!(
            rescan_outcome(DeletionState::UntilReconnect, false),
            RescanOutcome::Keep
        );
        assert_eq!(
            rescan_outcome(DeletionState::UntilRescan, false),
            RescanOutcome::WaitForReconnect
        );
    }

    #[test]
    fn the_three_product_scenarios() {
        // 1. Connected device: delete -> rescan while still connected -> comes back.
        let connected = state(true);
        assert_eq!(rescan_outcome(connected, true), RescanOutcome::Restore);

        // 2. Old offline device: delete -> rescan (still offline) -> stays hidden.
        let offline = state(false);
        assert_eq!(rescan_outcome(offline, false), RescanOutcome::Keep);
        assert!(!should_restore_on_reload(offline, false));

        // 3. Never-connected placeholder: delete -> first real connection -> appears.
        assert!(should_restore_on_reload(offline, true));
    }
}
