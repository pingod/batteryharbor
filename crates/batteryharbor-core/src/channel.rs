//! The transport seam the engine talks to.
//!
//! Live hidraw, the replay transport and the budget wrapper all implement
//! [`ReceiverChannel`], so the engine never learns which one it holds. Everything here is
//! deliberately synchronous: the query budget measures how long each call took and the
//! replay tests assert the exact sequence, both of which an async runtime would obscure.

use std::collections::HashSet;
use std::sync::Arc;

/// A `(report ID, data)` pair read from or written to the receiver.
pub type ReceiverFrame = (u32, Vec<u8>);

/// Cancellation predicate shared between the engine and a channel.
pub type Cancellation = Arc<dyn Fn() -> bool + Send + Sync>;

/// A frame handler installed on a channel that reads input reports in the background.
pub type InputHandler = Arc<dyn Fn(u32, Vec<u8>) + Send + Sync>;

/// Decides whether an incoming frame answers a query.
pub type FrameMatch<'a> = &'a dyn Fn(u32, &[u8]) -> bool;
/// Recognises an error reply so an exchange ends instead of waiting out its timeout.
pub type FrameReject<'a> = Option<&'a dyn Fn(u32, &[u8]) -> bool>;

/// The failure classes the engine distinguishes. `Io` keeps the raw OS error number so a
/// diagnostic can still print it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    Success,
    /// The exchange was stopped because the engine cancelled it or the budget ran out.
    Aborted,
    Timeout,
    NotFound,
    BadArgument,
    /// The process lacks the permission (udev/uaccess missing, or hidraw node not readable).
    NotPermitted,
    /// The process is not allowed to open the device even with permission (privilege policy).
    NotPrivileged,
    Io(i32),
}

impl ChannelError {
    pub fn is_permission(self) -> bool {
        matches!(self, Self::NotPermitted | Self::NotPrivileged)
    }

    /// The spelling diagnostics print, matching the macOS error names the docs already use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Aborted => "aborted",
            Self::Timeout => "timeout",
            Self::NotFound => "not-found",
            Self::BadArgument => "bad-argument",
            Self::NotPermitted => "not-permitted",
            Self::NotPrivileged => "not-privileged",
            Self::Io(_) => "io-error",
        }
    }

    /// Maps an `errno` from hidraw or i2c onto the engine's failure classes.
    pub fn from_errno(errno: i32) -> Self {
        match errno {
            libc::EACCES => Self::NotPermitted,
            libc::EPERM => Self::NotPrivileged,
            libc::ETIMEDOUT => Self::Timeout,
            libc::ENODEV | libc::ENOENT => Self::NotFound,
            libc::EINVAL => Self::BadArgument,
            libc::EINTR | libc::ECANCELED => Self::Aborted,
            other => Self::Io(other),
        }
    }
}

/// One open receiver interface.
pub trait ReceiverChannel {
    /// Input report IDs the channel accepts from the device. Reports outside this set are
    /// discarded, which is what keeps unrelated keyboard traffic out of the protocol match.
    fn allowed_input_reports(&self) -> &HashSet<u32>;
    fn set_allowed_input_reports(&mut self, reports: HashSet<u32>);

    fn last_error(&self) -> ChannelError;

    /// True when the last exchange saw a frame the protocol recognised as a rejection
    /// (an error reply), as opposed to simply timing out.
    fn rejected(&self) -> bool;

    fn cancellation(&self) -> Option<Cancellation>;
    fn set_cancellation(&mut self, cancellation: Option<Cancellation>);

    fn open(&mut self) -> bool;
    fn close(&mut self);
    fn set_input_handler(&mut self, handler: Option<InputHandler>);

    /// Writes one report and waits for a matching reply until `timeout` seconds elapse.
    /// `reject` is consulted for frames that are not matches; a rejected frame ends the
    /// exchange immediately rather than waiting out the timeout.
    fn exchange(
        &mut self,
        report_id: u8,
        payload: &[u8],
        timeout: f64,
        match_frame: FrameMatch<'_>,
        reject: FrameReject<'_>,
    ) -> Option<ReceiverFrame>;

    /// Writes a feature report, waits `delay`, then reads the feature report back.
    fn feature_query(&mut self, query: &[u8], report_id: u8, delay: f64) -> Option<Vec<u8>>;

    /// Reads a feature report without writing one first.
    fn read_feature_report(&mut self, report_id: u8, byte_count: usize) -> Option<Vec<u8>>;
}

/// Convenience wrappers mirroring the Swift default arguments.
pub trait ReceiverChannelExt: ReceiverChannel {
    fn exchange_match(
        &mut self,
        report_id: u8,
        payload: &[u8],
        timeout: f64,
        match_frame: FrameMatch<'_>,
    ) -> Option<ReceiverFrame> {
        self.exchange(report_id, payload, timeout, match_frame, None)
    }

    fn feature_query_default(&mut self, query: &[u8], delay: f64) -> Option<Vec<u8>> {
        self.feature_query(query, 0, delay)
    }

    /// Some receivers only flush the previous answer on the next OUT report. A short drain
    /// and then a verified exchange share this policy in the engine, CLI and replays.
    fn verified_exchange(
        &mut self,
        report_id: u8,
        payload: &[u8],
        timeout: f64,
        match_frame: FrameMatch<'_>,
        reject: FrameReject<'_>,
    ) -> Option<ReceiverFrame> {
        let _ = self.exchange(report_id, payload, timeout.min(0.08), match_frame, reject);
        if self.rejected() {
            return None;
        }
        if let Some(reply) = self.exchange(report_id, payload, timeout, match_frame, reject) {
            return Some(reply);
        }
        if self.rejected() {
            return None;
        }
        self.exchange(report_id, payload, timeout, match_frame, reject)
    }
}

impl<T: ReceiverChannel + ?Sized> ReceiverChannelExt for T {}
