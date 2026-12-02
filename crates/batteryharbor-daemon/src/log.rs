//! Logging for a process whose stdout belongs to the journal.
//!
//! systemd already timestamps every line, so the only thing worth adding is where in this
//! daemon's life the line happened. `--verbose` is for a user running it by hand; the normal
//! level only reports what changed (a reminder sent, a device that answered, a display that
//! came or went), because a daemon that logs every poll is a daemon nobody reads.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static VERBOSE: AtomicBool = AtomicBool::new(false);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub fn set_verbose(verbose: bool) {
    VERBOSE.store(verbose, Ordering::Relaxed);
}

pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

fn elapsed() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub fn info(message: impl AsRef<str>) {
    eprintln!("[+{:7.1}s] {}", elapsed(), message.as_ref());
}

pub fn debug(message: impl AsRef<str>) {
    if verbose() {
        info(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbose_is_off_by_default_and_can_be_turned_on() {
        set_verbose(true);
        assert!(verbose());
        set_verbose(false);
        assert!(!verbose());
    }
}
