//! Stopping cleanly on `SIGTERM` and `SIGINT`.
//!
//! systemd sends `SIGTERM` and then waits; a daemon that only checks for it once a minute
//! would be killed after the timeout instead of stopping. The handler only sets a flag (the
//! one thing that is async-signal-safe here), and the sleep is cut into short slices so a
//! stop request is honoured within a fraction of a second.

use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn handle(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

pub fn install() {
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe, and
    // `signal` is called before any thread other than main exists.
    unsafe {
        libc::signal(libc::SIGTERM, handle as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, handle as *const () as libc::sighandler_t);
    }
}

pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Sleeps for `seconds`, returning early when a stop was requested.
pub fn sleep(seconds: f64) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(seconds.max(0.0));
    while !stop_requested() {
        let now = std::time::Instant::now();
        if now >= deadline {
            return;
        }
        let slice = (deadline - now).min(std::time::Duration::from_millis(200));
        std::thread::sleep(slice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_sleep_returns_at_once() {
        sleep(0.0);
        assert!(!stop_requested());
    }
}
