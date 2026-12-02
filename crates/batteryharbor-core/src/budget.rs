//! A per-pass time budget shared by every receiver attempt.
//!
//! Synchronous calls can overrun their deadline, so the budget never starts new work after a
//! call returns past it; it only records that it did. Both the live HID channel and the replay
//! transport are wrapped in [`BudgetedReceiverChannel`], which is why the replay tests can
//! assert the exact deferrals the engine would produce on real hardware.
//!
//! The budget is cheap to clone and shares its state: the channel wrapper installs a
//! cancellation predicate that also fires when the budget runs out, and that predicate has to
//! observe the same deadline the wrapper checks between calls.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use crate::channel::{
    Cancellation, ChannelError, FrameMatch, FrameReject, InputHandler, ReceiverChannel,
    ReceiverFrame,
};

/// Timers can overshoot their requested wake slightly under ordinary load; only past this
/// margin does an operation count as having overrun.
pub const OVERSHOOT_GRACE: f64 = 0.02;

struct BudgetState {
    deadline: AtomicU64,
    uptime: Box<dyn Fn() -> f64 + Send + Sync>,
    deferred: AtomicBool,
    started_query: AtomicBool,
    overran_operation_window: AtomicBool,
}

/// An absolute deadline for one pass over the receivers, plus what the pass did with it.
#[derive(Clone)]
pub struct ReceiverQueryBudget {
    state: Arc<BudgetState>,
}

impl ReceiverQueryBudget {
    /// `uptime` returns seconds on a clock that keeps advancing across system sleep
    /// (`CLOCK_BOOTTIME` on Linux), which is what makes a budget survive suspend.
    pub fn new(deadline: f64, uptime: impl Fn() -> f64 + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(BudgetState {
                deadline: AtomicU64::new(deadline.to_bits()),
                uptime: Box::new(uptime),
                deferred: AtomicBool::new(false),
                started_query: AtomicBool::new(false),
                overran_operation_window: AtomicBool::new(false),
            }),
        }
    }

    /// A budget measured with [`Instant`], for tests and one-shot CLI queries.
    pub fn from_instant(deadline: f64) -> Self {
        let start = Instant::now();
        Self::new(deadline, move || start.elapsed().as_secs_f64())
    }

    pub fn remaining(&self) -> f64 {
        let deadline = f64::from_bits(self.state.deadline.load(Ordering::Relaxed));
        (deadline - (self.state.uptime)()).max(0.0)
    }

    pub fn allow(&self, minimum: f64) -> bool {
        let available = self.remaining();
        if available > 0.0 && available >= minimum {
            return true;
        }
        self.defer_work();
        false
    }

    pub fn defer_work(&self) {
        self.state.deferred.store(true, Ordering::Relaxed);
    }

    pub fn deferred(&self) -> bool {
        self.state.deferred.load(Ordering::Relaxed)
    }

    pub fn started_query(&self) -> bool {
        self.state.started_query.load(Ordering::Relaxed)
    }

    pub fn overran_operation_window(&self) -> bool {
        self.state.overran_operation_window.load(Ordering::Relaxed)
    }

    pub fn measure<T>(&self, window: f64, operation: impl FnOnce() -> T) -> T {
        let start = (self.state.uptime)();
        let result = operation();
        if (self.state.uptime)() - start > window + OVERSHOOT_GRACE {
            self.state
                .overran_operation_window
                .store(true, Ordering::Relaxed);
        }
        result
    }

    pub fn start_query(&self) {
        self.state.started_query.store(true, Ordering::Relaxed);
    }

    /// A cancellation predicate that is true once this budget is exhausted.
    pub fn cancellation_handle(&self) -> Cancellation {
        let budget = self.clone();
        Arc::new(move || budget.remaining() == 0.0)
    }
}

/// Adds the same budget at the boundary used by both live HID and the replay transport.
///
/// A listener keeps its raw channel open; the bounded view only lives during an attempt, so
/// `open`/`close`/`set_input_handler` pass straight through.
pub struct BudgetedReceiverChannel<'a> {
    base: &'a mut dyn ReceiverChannel,
    budget: ReceiverQueryBudget,
    skipped: bool,
    rejected: bool,
}

impl<'a> BudgetedReceiverChannel<'a> {
    pub fn new(base: &'a mut dyn ReceiverChannel, budget: &ReceiverQueryBudget) -> Self {
        Self {
            base,
            budget: budget.clone(),
            skipped: false,
            rejected: false,
        }
    }

    pub fn budget(&self) -> &ReceiverQueryBudget {
        &self.budget
    }

    fn begin(&mut self, minimum: f64) -> bool {
        self.skipped = !self.budget.allow(minimum);
        !self.skipped
    }

    fn until_deadline<T>(
        &mut self,
        window: Option<f64>,
        operation: impl FnOnce(&mut dyn ReceiverChannel) -> T,
    ) -> T {
        self.budget.start_query();
        let previous = self.base.cancellation();
        let budget_handle = self.budget.cancellation_handle();
        let cancellation: Cancellation = match previous.clone() {
            Some(outer) => Arc::new(move || outer() || budget_handle()),
            None => budget_handle,
        };
        self.base.set_cancellation(Some(cancellation));
        let window = window.unwrap_or_else(|| self.budget.remaining());
        let result = self.budget.measure(window, || operation(self.base));
        self.base.set_cancellation(previous);
        result
    }
}

impl ReceiverChannel for BudgetedReceiverChannel<'_> {
    fn allowed_input_reports(&self) -> &HashSet<u32> {
        self.base.allowed_input_reports()
    }

    fn set_allowed_input_reports(&mut self, reports: HashSet<u32>) {
        self.base.set_allowed_input_reports(reports);
    }

    fn last_error(&self) -> ChannelError {
        if self.skipped {
            ChannelError::Timeout
        } else {
            self.base.last_error()
        }
    }

    fn rejected(&self) -> bool {
        self.rejected
    }

    fn cancellation(&self) -> Option<Cancellation> {
        self.base.cancellation()
    }

    fn set_cancellation(&mut self, cancellation: Option<Cancellation>) {
        self.base.set_cancellation(cancellation);
    }

    fn open(&mut self) -> bool {
        if !self.begin(0.0) {
            return false;
        }
        let window = self.budget.remaining();
        self.budget.measure(window, || self.base.open())
    }

    fn close(&mut self) {
        self.base.close();
    }

    fn set_input_handler(&mut self, handler: Option<InputHandler>) {
        self.base.set_input_handler(handler);
    }

    fn exchange(
        &mut self,
        report_id: u8,
        payload: &[u8],
        timeout: f64,
        match_frame: FrameMatch<'_>,
        reject: FrameReject<'_>,
    ) -> Option<ReceiverFrame> {
        self.rejected = false;
        if !self.begin(0.0) {
            return None;
        }
        let allowed = timeout.min(self.budget.remaining());
        if allowed <= 0.0 {
            self.budget.defer_work();
            return None;
        }
        let reply = self.until_deadline(Some(allowed), |base| {
            base.exchange(report_id, payload, allowed, match_frame, reject)
        });
        self.rejected = self.base.rejected();
        let error = self.base.last_error();
        let clipped_wait = allowed < timeout && error == ChannelError::Timeout;
        let hit_deadline = self.budget.remaining() == 0.0 && error == ChannelError::Aborted;
        if reply.is_none() && !self.rejected && (clipped_wait || hit_deadline) {
            self.budget.defer_work();
        }
        reply
    }

    fn feature_query(&mut self, query: &[u8], report_id: u8, delay: f64) -> Option<Vec<u8>> {
        // Shortening the required settling delay would change the query, not just its budget.
        if !self.begin(delay) {
            return None;
        }
        let reply = self.until_deadline(None, |base| base.feature_query(query, report_id, delay));
        if reply.is_none()
            && self.base.last_error() == ChannelError::Aborted
            && self.budget.remaining() == 0.0
        {
            self.budget.defer_work();
        }
        reply
    }

    fn read_feature_report(&mut self, report_id: u8, byte_count: usize) -> Option<Vec<u8>> {
        if !self.begin(0.0) {
            return None;
        }
        let reply =
            self.until_deadline(None, |base| base.read_feature_report(report_id, byte_count));
        if reply.is_none()
            && self.base.last_error() == ChannelError::Aborted
            && self.budget.remaining() == 0.0
        {
            self.budget.defer_work();
        }
        reply
    }
}

impl BudgetedReceiverChannel<'_> {
    /// Close an already-started protocol session even during shutdown. Only the closing
    /// command bypasses cancellation, with minimal waiting when stopped or out of budget.
    pub fn finish_session(&mut self, report_id: u8, payload: &[u8], max_reply_wait: f64) {
        let cancellation = self.base.cancellation();
        let cancelled = cancellation.as_ref().is_some_and(|predicate| predicate());
        let wait = if cancelled {
            0.001
        } else {
            max_reply_wait.min(self.budget.remaining()).max(0.001)
        };
        self.base.set_cancellation(None);
        let _ = self
            .base
            .exchange(report_id, payload, wait, &|_, _| true, None);
        self.base.set_cancellation(cancellation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A scripted channel whose clock the test advances by hand.
    struct FakeChannel {
        clock: Arc<Mutex<f64>>,
        /// How long the next exchange pretends to take.
        cost: f64,
        reply: Option<ReceiverFrame>,
        last_error: ChannelError,
        calls: Arc<Mutex<Vec<(u8, f64)>>>,
        cancellation: Option<Cancellation>,
        /// The predicate that was installed while the last exchange ran, kept so a test can
        /// inspect it after the call has restored the previous one.
        installed: Arc<Mutex<Option<Cancellation>>>,
    }

    impl FakeChannel {
        fn new(clock: Arc<Mutex<f64>>, cost: f64) -> Self {
            Self {
                clock,
                cost,
                reply: Some((0xb4, vec![0xb4])),
                last_error: ChannelError::Success,
                calls: Arc::new(Mutex::new(Vec::new())),
                cancellation: None,
                installed: Arc::new(Mutex::new(None)),
            }
        }
    }

    impl ReceiverChannel for FakeChannel {
        fn allowed_input_reports(&self) -> &HashSet<u32> {
            static EMPTY: std::sync::LazyLock<HashSet<u32>> =
                std::sync::LazyLock::new(HashSet::new);
            &EMPTY
        }

        fn set_allowed_input_reports(&mut self, _reports: HashSet<u32>) {}

        fn last_error(&self) -> ChannelError {
            self.last_error
        }

        fn rejected(&self) -> bool {
            false
        }

        fn cancellation(&self) -> Option<Cancellation> {
            self.cancellation.clone()
        }

        fn set_cancellation(&mut self, cancellation: Option<Cancellation>) {
            self.cancellation = cancellation;
        }

        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn set_input_handler(&mut self, _handler: Option<InputHandler>) {}

        fn exchange(
            &mut self,
            report_id: u8,
            _payload: &[u8],
            timeout: f64,
            _match_frame: FrameMatch<'_>,
            _reject: FrameReject<'_>,
        ) -> Option<ReceiverFrame> {
            self.calls.lock().unwrap().push((report_id, timeout));
            *self.installed.lock().unwrap() = self.cancellation.clone();
            if self
                .cancellation
                .as_ref()
                .is_some_and(|predicate| predicate())
            {
                self.last_error = ChannelError::Aborted;
                return None;
            }
            *self.clock.lock().unwrap() += self.cost.min(timeout);
            self.reply.clone()
        }

        fn feature_query(&mut self, _query: &[u8], _report_id: u8, delay: f64) -> Option<Vec<u8>> {
            *self.clock.lock().unwrap() += delay;
            Some(vec![1, 2, 3])
        }

        fn read_feature_report(&mut self, _report_id: u8, _byte_count: usize) -> Option<Vec<u8>> {
            Some(vec![1, 2, 3])
        }
    }

    fn budget(clock: &Arc<Mutex<f64>>, deadline: f64) -> ReceiverQueryBudget {
        let clock = clock.clone();
        ReceiverQueryBudget::new(deadline, move || *clock.lock().unwrap())
    }

    #[test]
    fn remaining_never_goes_negative() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 1.0);
        assert!((budget.remaining() - 1.0).abs() < f64::EPSILON);
        *clock.lock().unwrap() = 5.0;
        assert_eq!(budget.remaining(), 0.0);
    }

    #[test]
    fn allow_records_a_deferral_when_out_of_time() {
        let clock = Arc::new(Mutex::new(0.0));
        let pass = budget(&clock, 1.0);
        assert!(pass.allow(0.0));
        assert!(!pass.deferred());
        assert!(pass.allow(1.0));
        assert!(!pass.allow(1.5));
        assert!(pass.deferred());

        *clock.lock().unwrap() = 1.0;
        let exhausted = budget(&clock, 1.0);
        assert!(!exhausted.allow(0.0));
        assert!(exhausted.deferred());
    }

    #[test]
    fn measure_flags_only_a_real_overrun() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 1.0);
        budget.measure(0.5, || *clock.lock().unwrap() += 0.5);
        assert!(!budget.overran_operation_window());
        budget.measure(0.5, || {
            *clock.lock().unwrap() += 0.5 + OVERSHOOT_GRACE + 0.001
        });
        assert!(budget.overran_operation_window());
    }

    #[test]
    fn an_exchange_is_clipped_to_the_budget_and_defers_when_clipped() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 0.5);
        let mut base = FakeChannel::new(clock, 10.0);
        base.reply = None;
        base.last_error = ChannelError::Timeout;
        let calls = base.calls.clone();

        let mut channel = BudgetedReceiverChannel::new(&mut base, &budget);
        let reply = channel.exchange(0xb4, &[0xb4], 1.0, &|_, _| true, None);

        assert!(reply.is_none());
        assert_eq!(calls.lock().unwrap().as_slice(), &[(0xb4, 0.5)]);
        assert!(channel.budget().deferred());
        assert!(channel.budget().started_query());
    }

    #[test]
    fn an_exchange_that_fits_does_not_defer() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 1.0);
        let mut base = FakeChannel::new(clock, 0.1);

        let mut channel = BudgetedReceiverChannel::new(&mut base, &budget);
        let reply = channel.exchange(0xb4, &[0xb4], 0.65, &|_, _| true, None);

        assert_eq!(reply, Some((0xb4, vec![0xb4])));
        assert!(!channel.budget().deferred());
    }

    #[test]
    fn no_budget_left_skips_the_exchange_entirely() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 0.0);
        let mut base = FakeChannel::new(clock, 0.0);
        let calls = base.calls.clone();

        let mut channel = BudgetedReceiverChannel::new(&mut base, &budget);
        assert!(
            channel
                .exchange(0xb4, &[0xb4], 0.65, &|_, _| true, None)
                .is_none()
        );
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(channel.last_error(), ChannelError::Timeout);
        assert!(channel.budget().deferred());
    }

    #[test]
    fn a_feature_query_requires_its_settling_delay_up_front() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 0.2);
        let mut base = FakeChannel::new(clock, 0.0);

        let mut channel = BudgetedReceiverChannel::new(&mut base, &budget);
        assert!(channel.feature_query(&[0x12], 0, 0.1).is_some());
        assert!(channel.feature_query(&[0x12], 0, 0.5).is_none());
        assert!(channel.budget().deferred());
    }

    #[test]
    fn the_cancellation_predicate_includes_the_budget() {
        let clock = Arc::new(Mutex::new(0.0));
        let pass = budget(&clock, 1.0);
        let mut base = FakeChannel::new(clock.clone(), 0.0);
        let seen = Arc::new(Mutex::new(0));
        let seen_clone = seen.clone();
        let outer: Cancellation = Arc::new(move || {
            *seen_clone.lock().unwrap() += 1;
            false
        });
        base.set_cancellation(Some(outer));
        let installed = base.installed.clone();

        let mut channel = BudgetedReceiverChannel::new(&mut base, &pass);
        assert!(
            channel
                .exchange(0xb4, &[0xb4], 0.65, &|_, _| true, None)
                .is_some()
        );

        // The wrapper composed the outer predicate with the budget for the duration of the call.
        let composed = installed
            .lock()
            .unwrap()
            .clone()
            .expect("a predicate was installed");
        let before = *seen.lock().unwrap();
        assert!(!composed());
        assert_eq!(
            *seen.lock().unwrap(),
            before + 1,
            "the outer predicate still runs"
        );

        // The budget is now exhausted, so the composed predicate reports cancellation.
        *clock.lock().unwrap() = 2.0;
        assert!(composed());
    }

    #[test]
    fn finish_session_waits_minimally_when_cancelled() {
        let clock = Arc::new(Mutex::new(0.0));
        let pass = budget(&clock, 0.4);
        let mut base = FakeChannel::new(clock, 0.0);
        let calls = base.calls.clone();
        base.set_cancellation(Some(Arc::new(|| true)));

        let mut channel = BudgetedReceiverChannel::new(&mut base, &pass);
        channel.finish_session(0xb4, &[0xb4, 0], 0.3);

        assert_eq!(calls.lock().unwrap().as_slice(), &[(0xb4, 0.001)]);
        assert!(
            base.cancellation().is_some(),
            "the previous predicate is restored"
        );
    }

    #[test]
    fn finish_session_clips_to_the_remaining_budget() {
        let clock = Arc::new(Mutex::new(0.0));
        let budget = budget(&clock, 0.1);
        let mut base = FakeChannel::new(clock, 0.0);
        let calls = base.calls.clone();

        let mut channel = BudgetedReceiverChannel::new(&mut base, &budget);
        channel.finish_session(0xb4, &[0xb4, 0], 0.3);

        assert_eq!(calls.lock().unwrap().as_slice(), &[(0xb4, 0.1)]);
    }
}
