//! The 2.4 GHz receiver scheduler: enumerate, schedule, query, cache, publish.
//!
//! One thread owns every receiver channel, because the listener protocols (Keychron Link,
//! YJX) must keep their channel open between passes. Receivers have independent due times and
//! a slow sweep yields to other due jobs rather than finishing its whole scan first.
//!
//! Lock discipline: [`BatteryEngine::state`] is one mutex and no driver call, publisher call,
//! observer callback or channel `close()` ever runs inside it. Methods that a channel's input
//! handler or a replay response closure can call (`refresh`, `kick`, `store`, …) take `&self`,
//! so the scheduler is safe to re-enter from the same thread that is polling.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use batteryharbor_core::budget::{BudgetedReceiverChannel, ReceiverQueryBudget};
use batteryharbor_core::channel::{ChannelError, ReceiverChannel, ReceiverChannelExt};
use batteryharbor_core::identity::{self, IDENTITY_PREFIX};
use batteryharbor_core::policy;
use batteryharbor_core::protocols::standard::{StandardBattery, StandardField};
use batteryharbor_core::protocols::{
    asus, atk, aula, compx, endgame, glorious, keychron, logitech, mchose, nordic, pmo, qhw, razer,
    steelseries, vaxee, yjx,
};
use batteryharbor_core::reading::BatteryReading;
use batteryharbor_core::receiver_table::{HIDDeviceInfo, Protocol, ReceiverProfile, ReceiverTable};
use batteryharbor_core::registry::DeviceRegistry;
use batteryharbor_core::wireless::{
    DeviceSample, WirelessObservation, WirelessPeripheralLink, WirelessReadIssue,
    WirelessReadProblem, WirelessReadingAvailability,
};
use serde_json::{Map, Value};

use crate::seam::{
    InputAccess, NoopSink, ReceiverClock, ReceiverEndpoint, ReceiverPowerSourceSink,
    ReceiverPreferences, ReceiverSource, keys,
};

/// Errors surface only after this grace period without a fresh sample.
pub const ERROR_GRACE: f64 = 1800.0;
/// How often the HID device list is rebuilt. Plug/unplug shows up within this window.
pub const ENUMERATE_INTERVAL: f64 = 10.0;
/// Loop wake-up. Kept short so a forced refresh is served in about a second.
pub const TICK_INTERVAL: f64 = 1.0;
/// App-level query budget per pass. A driver call already in flight may overrun it.
pub const PASS_BUDGET: f64 = 2.0;
/// How long `start()` waits for a stopping scan thread to retire.
const RETIRE_TIMEOUT: f64 = 5.0;

/// One row the UI shows: a logical device behind a receiver, or an unrecognised dongle.
#[derive(Debug, Clone, PartialEq)]
pub struct WirelessRow {
    pub id: String,
    pub physical: String,
    pub slot: usize,
    pub name: String,
    pub category: String,
    pub status: String,
    pub sample: Option<DeviceSample>,
    /// USB receiver presence, not peripheral connectivity (the legacy field name).
    pub connected: bool,
    pub peripheral_link: WirelessPeripheralLink,
    pub reading_availability: WirelessReadingAvailability,
    pub read_issue: Option<WirelessReadIssue>,
    pub mapped: bool,
    pub published: bool,
    pub selectable: bool,
    pub fresh: bool,
    pub sampled_since: Option<f64>,
}

impl WirelessRow {
    pub fn receiver_present(&self) -> bool {
        self.connected
    }
}

/// The result of one isolated support-session pass.
#[derive(Debug, Clone, PartialEq)]
pub struct SupportReading {
    pub slot: u8,
    pub completed: bool,
    pub peripheral_link: WirelessPeripheralLink,
    pub availability: WirelessReadingAvailability,
    pub issue: Option<WirelessReadIssue>,
    pub percent: Option<u8>,
    pub charging: Option<bool>,
    pub full: Option<bool>,
    pub approximate: bool,
}

/// A persisted device. The name and category are the table's, not a user rename.
#[derive(Debug, Clone)]
struct KnownDevice {
    physical: String,
    name: String,
    category: String,
}

#[derive(Debug, Clone, PartialEq)]
struct PublishedReading {
    reading: BatteryReading,
    name: String,
    category: String,
}

/// One receiver and when it is next due.
#[derive(Clone)]
struct Job {
    device: ReceiverEndpoint,
    kind: Protocol,
    /// Input reports the device table says this receiver answers on. Empty means "accept
    /// any", which is what protocols that never filter their replies leave out.
    input_reports: HashSet<u32>,
    name: String,
    due_at: f64,
    failures: u32,
    requested_full_sweep: bool,
    active_targets: BTreeSet<String>,
    logitech_sweep: Option<LogitechSweep>,
}

#[derive(Clone)]
struct LogitechSweep {
    remaining_slots: VecDeque<u8>,
    known_slots: BTreeSet<u8>,
    current: LogitechSlotQuery,
    found_reading: bool,
}

#[derive(Clone)]
struct LogitechSlotQuery {
    feature: u16,
    index: Option<u8>,
    retried_index: bool,
    saw_rejection: bool,
}

impl Default for LogitechSlotQuery {
    fn default() -> Self {
        Self {
            feature: 0x1004,
            index: None,
            retried_index: false,
            saw_rejection: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueryOutcome {
    Complete(bool),
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureProbe {
    Index(u8),
    /// The receiver answered but the feature is not present on this device.
    Absent,
    /// The receiver answered with an error frame for this slot (no device there).
    Rejected,
}

#[derive(Debug, Clone, PartialEq)]
enum BatteryProbe {
    Reading(BatteryReading),
    Absent,
    Rejected,
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Stopped,
    Running,
    Stopping,
}

struct Gate {
    phase: Phase,
    generation: u64,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// Everything shared between the scan thread, the UI thread and channel input handlers.
struct State {
    known: BTreeMap<String, KnownDevice>,
    samples: BTreeMap<String, DeviceSample>,
    observations: BTreeMap<String, WirelessObservation>,
    /// Interface failures apply to a whole receiver; read outcomes belong to individual slots.
    receiver_problems: BTreeMap<String, WirelessReadProblem>,
    published: BTreeMap<String, PublishedReading>,
    /// Listener channels (Keychron Link, YJX) stay open across passes. Each is behind its own
    /// mutex so the scan thread can use it without holding the state lock.
    listeners: BTreeMap<String, Arc<Mutex<Box<dyn ReceiverChannel + Send>>>>,
    /// Resolved HID++ feature indices and device names, so a due pass does not rediscover them.
    features: BTreeMap<String, BTreeMap<u16, u8>>,
    names: BTreeMap<String, (String, String)>,
    jobs: BTreeMap<String, Job>,
    /// Last enumeration, kept for the ASUS OMNI paired-keyboard lookup.
    enumerated: Vec<ReceiverEndpoint>,
    /// Receivers that look wireless but have no protocol; surfaced once so users can report them.
    unsupported: BTreeSet<String>,
    refresh_targets: BTreeMap<String, BTreeSet<String>>,
    deletion_targets: BTreeSet<String>,
    link_attempts: BTreeMap<String, f64>,
    sample_versions: BTreeMap<String, u64>,
    rows: Vec<WirelessRow>,
    force_poll: bool,
    needs_publish: bool,
    last_enumerate: Option<f64>,
    last_access: InputAccess,
    scans: u64,
    access: InputAccess,
}

impl Default for State {
    fn default() -> Self {
        Self {
            known: BTreeMap::new(),
            samples: BTreeMap::new(),
            observations: BTreeMap::new(),
            receiver_problems: BTreeMap::new(),
            published: BTreeMap::new(),
            listeners: BTreeMap::new(),
            features: BTreeMap::new(),
            names: BTreeMap::new(),
            jobs: BTreeMap::new(),
            enumerated: Vec::new(),
            unsupported: BTreeSet::new(),
            refresh_targets: BTreeMap::new(),
            deletion_targets: BTreeSet::new(),
            link_attempts: BTreeMap::new(),
            sample_versions: BTreeMap::new(),
            rows: Vec::new(),
            force_poll: true,
            needs_publish: false,
            last_enumerate: None,
            last_access: InputAccess::Granted,
            scans: 0,
            access: InputAccess::Granted,
        }
    }
}

type Observer = Arc<dyn Fn(&[WirelessRow]) + Send + Sync>;

/// The 2.4 GHz receiver engine.
pub struct BatteryEngine {
    state: Mutex<State>,
    gate: Mutex<Gate>,
    tick: Condvar,
    observers: Mutex<Vec<Observer>>,
    source: ReceiverSource,
    preferences: ReceiverPreferences,
    publisher: Arc<dyn ReceiverPowerSourceSink>,
    clock: ReceiverClock,
    wait_for_input_monitoring: bool,
    /// Set only in an isolated, one-pass support session; never inherits live preferences.
    support_slot: Option<u8>,
}

impl BatteryEngine {
    pub fn new(
        source: ReceiverSource,
        preferences: ReceiverPreferences,
        publisher: Arc<dyn ReceiverPowerSourceSink>,
        clock: ReceiverClock,
        wait_for_input_monitoring: bool,
    ) -> Self {
        Self::with_support_slot(
            source,
            preferences,
            publisher,
            clock,
            wait_for_input_monitoring,
            None,
        )
    }

    pub fn with_support_slot(
        source: ReceiverSource,
        preferences: ReceiverPreferences,
        publisher: Arc<dyn ReceiverPowerSourceSink>,
        clock: ReceiverClock,
        wait_for_input_monitoring: bool,
        support_slot: Option<u8>,
    ) -> Self {
        let initial_access = source.input_access();
        preferences.migrate_hidden_devices_if_needed();
        let engine = Self {
            state: Mutex::new(State {
                last_access: initial_access,
                access: initial_access,
                ..State::default()
            }),
            gate: Mutex::new(Gate {
                phase: Phase::Stopped,
                generation: 0,
                handle: None,
            }),
            tick: Condvar::new(),
            observers: Mutex::new(Vec::new()),
            source,
            preferences,
            publisher,
            clock,
            wait_for_input_monitoring,
            support_slot,
        };
        engine.load_persisted();
        engine
    }

    /// A headless engine that publishes nowhere.
    pub fn headless(
        source: ReceiverSource,
        preferences: ReceiverPreferences,
        clock: ReceiverClock,
    ) -> Self {
        Self::new(source, preferences, Arc::new(NoopSink), clock, false)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|error| error.into_inner())
    }

    // MARK: observation

    pub fn snapshot(&self) -> Vec<WirelessRow> {
        self.state().rows.clone()
    }

    /// Registers a callback for a changed row set. Observers run outside every lock.
    pub fn add_observer(&self, observer: impl Fn(&[WirelessRow]) + Send + Sync + 'static) {
        self.observers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(Arc::new(observer));
    }

    /// Completed passes over the HID device list, so the scan cadence can be checked.
    pub fn scan_count(&self) -> u64 {
        self.state().scans
    }

    /// The current access state, independent of any specific read failure.
    pub fn hid_access(&self) -> InputAccess {
        self.state().access
    }

    /// May be true before a multi-slot receiver has yielded any individual device row.
    pub fn needs_input_monitoring(&self) -> bool {
        let state = self.state();
        if self.wait_for_input_monitoring
            && state.access != InputAccess::Granted
            && !state.jobs.is_empty()
        {
            return true;
        }
        state
            .receiver_problems
            .values()
            .any(|problem| problem.issue == WirelessReadIssue::InputMonitoringDenied)
    }

    // MARK: lifecycle

    fn is_stopping(&self) -> bool {
        self.gate().phase == Phase::Stopping
    }

    pub fn is_running(&self) -> bool {
        self.gate().phase != Phase::Stopped
    }

    /// Starts the scan thread. A second call while running is a no-op; a call while a previous
    /// thread is still retiring waits (bounded) and then starts again.
    pub fn start(self: &Arc<Self>) {
        let handle = {
            let mut gate = self.gate();
            if gate.phase == Phase::Stopping {
                let deadline = std::time::Instant::now() + Duration::from_secs_f64(RETIRE_TIMEOUT);
                while gate.phase == Phase::Stopping {
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let (next, _) = self
                        .tick
                        .wait_timeout(gate, deadline - now)
                        .unwrap_or_else(|error| error.into_inner());
                    gate = next;
                }
            }
            if gate.phase != Phase::Stopped {
                return;
            }
            gate.generation = gate.generation.wrapping_add(1);
            let generation = gate.generation;
            gate.phase = Phase::Running;
            let previous = gate.handle.take();
            let engine = Arc::clone(self);
            let spawned = std::thread::Builder::new()
                .name("batteryharbor-hid".to_string())
                .spawn(move || engine.run_loop(generation))
                .ok();
            gate.handle = spawned;
            // Drop a finished predecessor outside the lock so joining cannot deadlock.
            previous
        };
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        self.state().force_poll = true;
    }

    /// Asynchronous: the loop leaves after the pass in flight. `is_running` reports when it is gone.
    pub fn stop(&self) {
        let mut gate = self.gate();
        if gate.phase != Phase::Running {
            return;
        }
        gate.phase = Phase::Stopping;
        drop(gate);
        // Do not wait out the tick when the caller wants the thread gone.
        self.tick.notify_all();
    }

    pub fn kick(&self) {
        self.state().force_poll = true;
    }

    pub fn refresh(&self, identity: &str) {
        let Some(physical) = identity::physical_id(identity) else {
            return;
        };
        self.state()
            .refresh_targets
            .entry(physical.to_string())
            .or_default()
            .insert(identity.to_string());
    }

    pub fn forget(&self, identity: &str) {
        self.state().deletion_targets.insert(identity.to_string());
    }

    /// A mapping change needs reconciliation, not another hardware query.
    pub fn settings_changed(&self) {
        self.state().needs_publish = true;
    }

    fn run_loop(self: Arc<Self>, generation: u64) {
        while !self.is_stopping() {
            self.poll_once();
            if self.is_stopping() {
                break;
            }
            self.wait_tick();
        }
        self.close_listeners();
        let withdrawn = {
            let mut state = self.state();
            let keys: Vec<String> = state.published.keys().cloned().collect();
            state.published.clear();
            state.observations.clear();
            state.receiver_problems.clear();
            keys
        };
        for key in withdrawn {
            self.publisher.withdraw(&key);
        }
        let mut gate = self.gate();
        if gate.generation == generation {
            gate.handle = None;
            gate.phase = Phase::Stopped;
            drop(gate);
            self.tick.notify_all();
        }
    }

    fn wait_tick(&self) {
        let gate = self.gate();
        if gate.phase == Phase::Running {
            let _ = self
                .tick
                .wait_timeout(gate, Duration::from_secs_f64(TICK_INTERVAL));
        }
    }

    fn close_listeners(&self) {
        let channels: Vec<Arc<Mutex<Box<dyn ReceiverChannel + Send>>>> = {
            let mut state = self.state();
            let channels = state.listeners.values().cloned().collect();
            state.listeners.clear();
            channels
        };
        for channel in channels {
            listener_guard(&channel).close();
        }
    }

    fn listener(&self, physical: &str) -> Option<Arc<Mutex<Box<dyn ReceiverChannel + Send>>>> {
        self.state().listeners.get(physical).cloned()
    }

    fn set_listener(&self, physical: &str, channel: Option<Box<dyn ReceiverChannel + Send>>) {
        let replaced = {
            let mut state = self.state();
            match channel {
                Some(channel) => state
                    .listeners
                    .insert(physical.to_string(), Arc::new(Mutex::new(channel))),
                None => state.listeners.remove(physical),
            }
        };
        if let Some(replaced) = replaced {
            listener_guard(&replaced).close();
        }
    }

    // MARK: one step

    /// One scheduler step. Only call on the engine thread, or drive steps directly in a replay
    /// that has not started the thread.
    pub fn poll_once(self: &Arc<Self>) {
        let now = self.clock.uptime();
        let forced = {
            let mut state = self.state();
            let forced = state.force_poll;
            state.force_poll = false;
            forced
        };
        let access_changed =
            self.wait_for_input_monitoring && self.source.input_access() != self.hid_access();
        let enumerate_due = {
            let state = self.state();
            state
                .last_enumerate
                .map(|last| now - last >= ENUMERATE_INTERVAL)
                .unwrap_or(true)
        };
        if forced || access_changed || enumerate_due {
            self.enumerate(now, forced);
        }
        if !self.wait_for_input_monitoring || self.hid_access() == InputAccess::Granted {
            let query_start = self.clock.uptime();
            self.make_refresh_targets_due(query_start);
            self.drain(query_start);
        }
        if self.state().needs_publish {
            self.publish_current_rows(None);
        }
    }

    fn make_refresh_targets_due(&self, now: f64) {
        let mut state = self.state();
        let physicals: Vec<String> = state.refresh_targets.keys().cloned().collect();
        for physical in physicals {
            if let Some(job) = state.jobs.get_mut(&physical)
                && job.due_at > now
            {
                job.due_at = now;
            }
        }
    }

    fn take_job(&self, due_by: f64, visited: &BTreeSet<String>) -> Option<(String, Job)> {
        let mut state = self.state();
        let (physical, mut job) = state
            .jobs
            .iter()
            .filter(|(key, job)| !visited.contains(*key) && job.due_at <= due_by)
            .min_by(|left, right| {
                left.1
                    .due_at
                    .total_cmp(&right.1.due_at)
                    .then_with(|| left.0.cmp(right.0))
            })
            .map(|(key, job)| (key.clone(), job.clone()))?;
        // Claim only the requests that are already present. A refresh arriving inside a query
        // is left in this queue for the next pass instead of being cleared at finish.
        if job.logitech_sweep.is_none()
            && let Some(requested) = state.refresh_targets.remove(&physical)
            && !job.requested_full_sweep
        {
            job.active_targets.extend(requested);
        }
        Some((physical, job))
    }

    fn drain(self: &Arc<Self>, now: f64) {
        let deadline = now + PASS_BUDGET;
        let mut visited: BTreeSet<String> = BTreeSet::new();
        while !self.is_stopping() && self.clock.uptime() < deadline {
            let Some((physical, candidate)) = self.take_job(now, &visited) else {
                break;
            };
            let first_attempt = visited.is_empty();
            visited.insert(physical.clone());
            let mut job = candidate;
            let uptime = self.clock.uptime_handle();
            let budget = ReceiverQueryBudget::new(deadline, move || uptime());
            match self.run(&mut job, &physical, &budget) {
                QueryOutcome::Deferred => {
                    // A job that could not even start a query keeps its place ahead of a job
                    // that already used this pass. Rotate the first attempt even if opening its
                    // channel consumed the entire window.
                    if budget.overran_operation_window() {
                        // Keep partial progress, but a repeatedly stalled driver must not cause
                        // another blocking hardware call on every wake of the scan loop.
                        job.due_at = self.clock.uptime() + policy::RETRY_DELAY;
                    } else if first_attempt || budget.started_query() {
                        job.due_at = self.clock.uptime();
                    }
                }
                QueryOutcome::Complete(produced) => {
                    job.requested_full_sweep = false;
                    job.active_targets.clear();
                    job.logitech_sweep = None;
                    job.failures = if produced { 0 } else { job.failures + 1 };
                    let jitter = if produced {
                        rand::random::<f64>() * 60.0
                    } else {
                        0.0
                    };
                    job.due_at = policy::next_due(
                        self.clock.uptime(),
                        produced,
                        job.failures,
                        self.preferences.interval(),
                        jitter,
                    );
                }
            }
            self.state().jobs.insert(physical, job);
        }
        if !visited.is_empty() {
            self.publish_current_rows(None);
        }
    }

    fn publish_current_rows(&self, present: Option<BTreeSet<String>>) {
        self.state().needs_publish = false;
        let present = present.unwrap_or_else(|| self.present_set());
        let interval = self.preferences.interval();
        self.reconcile(&present, interval);
        self.build_rows(&present, interval);
    }

    fn present_set(&self) -> BTreeSet<String> {
        let state = self.state();
        let mut present: BTreeSet<String> = state.jobs.keys().cloned().collect();
        present.extend(state.unsupported.iter().cloned());
        present
    }

    fn sample_version(&self, physical: &str) -> u64 {
        self.state()
            .sample_versions
            .get(physical)
            .copied()
            .unwrap_or(0)
    }

    // MARK: enumeration

    fn enumerate(self: &Arc<Self>, now: f64, forced: bool) {
        let devices = self.source.enumerate();
        {
            let mut state = self.state();
            state.scans += 1;
            state.last_enumerate = Some(now);
            state.enumerated = devices.clone();
        }

        let classified: Vec<(ReceiverEndpoint, Option<ReceiverProfile>)> = devices
            .iter()
            .map(|device| (device.clone(), ReceiverTable::profile(&device.info)))
            .collect();
        // One USB receiver can expose several interfaces. Prefer its known vendor protocol
        // over the standard-HID fallback even if enumeration listed the fallback first.
        let mut ordered: Vec<(ReceiverEndpoint, Option<ReceiverProfile>)> =
            Vec::with_capacity(classified.len());
        ordered.extend(
            classified
                .iter()
                .filter(|(_, profile)| {
                    profile
                        .as_ref()
                        .is_some_and(|profile| profile.kind != Protocol::StandardHid)
                })
                .cloned(),
        );
        ordered.extend(
            classified
                .iter()
                .filter(|(_, profile)| {
                    profile
                        .as_ref()
                        .is_some_and(|profile| profile.kind == Protocol::StandardHid)
                })
                .cloned(),
        );
        ordered.extend(
            classified
                .iter()
                .filter(|(_, profile)| profile.is_none())
                .cloned(),
        );

        let mut present: BTreeSet<String> = classified
            .iter()
            .filter_map(|(device, profile)| profile.as_ref().map(|_| device.info.physical_id()))
            .collect();
        self.apply_deletions(&present);
        self.adopt_moved_receivers(&present);

        let granted = self.source.input_access();
        let (became_granted, lost_grant) = {
            let mut state = self.state();
            state.access = granted;
            let became_granted = granted == InputAccess::Granted && state.last_access != granted;
            let lost_grant = self.wait_for_input_monitoring
                && granted != InputAccess::Granted
                && state.last_access == InputAccess::Granted;
            state.last_access = granted;
            (became_granted, lost_grant)
        };
        let force_all = forced || became_granted;

        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut unrecognized: BTreeSet<String> = BTreeSet::new();
        let mut replaced_interfaces: BTreeSet<String> = BTreeSet::new();
        for (device, profile) in &ordered {
            let info = &device.info;
            if !info.is_usb() {
                continue;
            }
            let kind = profile.as_ref().map(|p| p.kind).unwrap_or(Protocol::None);
            // The table says which input reports this receiver answers on; empty means "any".
            let reports: HashSet<u32> = DeviceRegistry::decide(info)
                .record
                .map(|record| record.input_reports.iter().copied().collect())
                .unwrap_or_default();
            if kind == Protocol::None {
                // Only flag a dongle that has no matched interface at all: a receiver's second
                // vendor collection must not shadow the interface that carries the protocol.
                if ReceiverTable::looks_like_receiver(info)
                    && !present.contains(&info.physical_id())
                    && unrecognized.insert(info.physical_id())
                {
                    // It must count as present, or the placeholder row says "receiver not
                    // connected" while the dongle is sitting in a port.
                    let physical = info.physical_id();
                    present.insert(physical.clone());
                    self.remember(
                        &identity::logical_id(&physical, 0),
                        &physical,
                        info.product.as_deref().unwrap_or("USB Receiver"),
                        "Accessory",
                    );
                }
                continue;
            }
            let physical = info.physical_id();
            if !seen.insert(physical.clone()) {
                continue;
            }
            // The device table owns display names now; this is only the fallback.
            let name = profile
                .as_ref()
                .map(|profile| profile.name.clone())
                .or_else(|| info.product.clone())
                .unwrap_or_else(|| "USB Receiver".to_string());

            // Logitech devices live in numbered slots: remember them only after a slot
            // answers, otherwise a placeholder slot-0 row duplicates the real device.
            if let Some(profile) = profile
                && kind != Protocol::Logitech
            {
                self.remember(
                    &identity::logical_id(&physical, 0),
                    &physical,
                    &name,
                    &profile.category,
                );
            }

            let mut state = self.state();
            let replaced = match state.jobs.get_mut(&physical) {
                Some(existing) => {
                    let previous_generation = existing.device.generation;
                    existing.device = device.clone();
                    let replaced =
                        existing.kind != kind || previous_generation != device.generation;
                    if replaced {
                        existing.kind = kind;
                        existing.input_reports = reports;
                        existing.failures = 0;
                        existing.due_at = now;
                        existing.requested_full_sweep = true;
                        existing.active_targets.clear();
                        existing.logitech_sweep = None;
                    }
                    existing.name = name;
                    if force_all {
                        existing.due_at = now;
                        existing.requested_full_sweep = true;
                        existing.active_targets.clear();
                        existing.logitech_sweep = None;
                    }
                    replaced
                }
                None => {
                    // A receiver seen for the first time is queried on the next tick.
                    state.jobs.insert(
                        physical.clone(),
                        Job {
                            device: device.clone(),
                            kind,
                            input_reports: reports,
                            name,
                            due_at: now,
                            failures: 0,
                            requested_full_sweep: true,
                            active_targets: BTreeSet::new(),
                            logitech_sweep: None,
                        },
                    );
                    false
                }
            };
            if replaced {
                replaced_interfaces.insert(physical.clone());
                state.link_attempts.remove(&physical);
            }
        }

        let gone: Vec<String> = {
            let mut state = self.state();
            let gone: Vec<String> = state
                .jobs
                .keys()
                .filter(|physical| !seen.contains(*physical))
                .cloned()
                .collect();
            for physical in &gone {
                state.jobs.remove(physical);
                state.link_attempts.remove(physical);
                state.sample_versions.remove(physical);
            }
            state.refresh_targets.retain(|key, _| seen.contains(key));
            state.unsupported = unrecognized;
            gone
        };

        // An interface can disappear and reappear between enumerations at the same USB
        // address. Both a new service generation and a witnessed unplug end the old session.
        let mut ended: BTreeSet<String> = replaced_interfaces;
        ended.extend(gone);
        if lost_grant {
            ended.extend(seen.iter().cloned());
        }
        for physical in ended {
            self.reset_receiver_session(&physical);
        }

        self.publish_current_rows(Some(present.clone()));

        if self.support_slot.is_none() && std::env::var_os("BB_DEBUG").is_some() {
            eprintln!("scan: {} devices, present={:?}", devices.len(), present);
        }
    }

    /// A dongle moved to another USB port changes its location id, which is part of every
    /// stored identity. When exactly one absent port-scoped group and one present receiver
    /// share a vid:pid (and slot), move the old entries over instead of making the user re-map.
    fn adopt_moved_receivers(&self, present: &BTreeSet<String>) {
        let identities: Vec<String> = self.state().known.keys().cloned().collect();
        let present_vec: Vec<String> = present.iter().cloned().collect();
        for adoption in identity::adoptable_identities(&identities, &present_vec) {
            let Some(physical) = identity::physical_id(&adoption.new).map(str::to_string) else {
                continue;
            };
            if self.state().known.contains_key(&adoption.new) {
                continue;
            }
            self.migrate(&adoption.old, &adoption.new, &physical);
        }
    }

    fn migrate(&self, old: &str, new: &str, physical: &str) {
        let was_published = {
            let mut state = self.state();
            let Some(info) = state.known.remove(old) else {
                return;
            };
            state.known.insert(
                new.to_string(),
                KnownDevice {
                    physical: physical.to_string(),
                    ..info
                },
            );
            if let Some(sample) = state.samples.remove(old) {
                state.samples.insert(new.to_string(), sample);
            }
            // Keep the number and preferences across port moves, never the old link evidence.
            state.observations.remove(old);
            state.features.remove(old);
            state.names.remove(old);
            state.published.remove(old).is_some()
        };
        if was_published {
            self.publisher.withdraw(old);
        }

        if self.preferences.mapped(old) {
            self.preferences.set_mapped(old, false);
            self.preferences.set_mapped(new, true);
        }
        let mut names = self.preferences.device_names();
        if let Some(custom) = names.remove(old) {
            names.insert(new.to_string(), custom);
            self.preferences.set_device_names(names);
        }
        self.preferences.move_deletion(old, new);
    }

    fn reset_receiver_session(&self, physical: &str) {
        self.set_listener(physical, None);
        let prefix = format!("{IDENTITY_PREFIX}{physical}.");
        let withdrawn = {
            let mut state = self.state();
            state.features.retain(|key, _| !key.starts_with(&prefix));
            state.names.retain(|key, _| !key.starts_with(&prefix));
            state.receiver_problems.remove(physical);
            state
                .observations
                .retain(|key, _| !key.starts_with(&prefix));
            let affected: Vec<String> = state
                .published
                .keys()
                .filter(|key| key.starts_with(&prefix))
                .cloned()
                .collect();
            for key in &affected {
                state.published.remove(key);
            }
            affected
        };
        for key in withdrawn {
            self.publisher.withdraw(&key);
        }
    }

    // MARK: one receiver

    /// Run one bounded attempt; Logitech can resume its sweep after yielding.
    fn run(
        self: &Arc<Self>,
        job: &mut Job,
        physical: &str,
        budget: &ReceiverQueryBudget,
    ) -> QueryOutcome {
        let kind = job.kind;
        // Leave room to close a PMO session after start and battery query.
        let minimum = if kind == Protocol::Pmo { 1.3 } else { 0.0 };
        if !budget.allow(minimum) {
            return QueryOutcome::Deferred;
        }
        let before = self.sample_version(physical);
        match kind {
            Protocol::KeychronLink => {
                self.handle_keychron_link(
                    &job.device,
                    physical,
                    &job.name,
                    &job.active_targets,
                    budget,
                );
            }
            Protocol::Yjx => {
                self.handle_yjx(
                    &job.device,
                    physical,
                    &job.name,
                    &job.active_targets,
                    budget,
                );
            }
            Protocol::None => {
                // Enumerate never creates a job without a protocol; keep the case explicit so a
                // new kind has to be routed here deliberately.
                return QueryOutcome::Complete(false);
            }
            _ => {
                let mut boxed = self.make_channel(&job.device, &job.input_reports);
                let outcome = {
                    let mut channel = BudgetedReceiverChannel::new(&mut *boxed, budget);
                    if !channel.open() {
                        if budget.deferred() {
                            Some(QueryOutcome::Deferred)
                        } else {
                            self.record_open_failure(channel.last_error(), physical);
                            Some(QueryOutcome::Complete(false))
                        }
                    } else {
                        self.set_receiver_problem(None, physical);
                        let early = match kind {
                            Protocol::Logitech => {
                                Some(self.query_logitech(&mut channel, job, physical, budget))
                            }
                            Protocol::Qhw => {
                                let sequence: u8 = rand::random();
                                let cell = RefCell::new(None::<BatteryReading>);
                                let _ = channel.exchange(
                                    0x4d,
                                    &qhw::query(sequence),
                                    0.65,
                                    &|_, data: &[u8]| {
                                        *cell.borrow_mut() =
                                            qhw::decode(Some(data), 0x4d, sequence);
                                        cell.borrow().is_some()
                                    },
                                    None,
                                );
                                if let Some(reading) = cell.into_inner() {
                                    self.store(&reading, physical, 0, &job.name, "Keyboard");
                                } else if !budget.deferred() {
                                    self.record_observation(
                                        physical,
                                        0,
                                        None,
                                        Some(WirelessReadProblem::new(
                                            WirelessReadIssue::NoResponse,
                                            "未收到有效电量；可能休眠或官方驱动正在使用设备",
                                        )),
                                    );
                                }
                                None
                            }
                            Protocol::AulaF75 | Protocol::AulaSc580 => {
                                self.query_aula(&mut channel, kind, physical, &job.name, budget);
                                None
                            }
                            _ => match ReceiverTable::profile(&job.device.info) {
                                Some(profile) => {
                                    self.query(&profile, &mut channel, physical, &job.name, budget);
                                    None
                                }
                                None => {
                                    self.set_receiver_problem(
                                        Some(WirelessReadProblem::new(
                                            WirelessReadIssue::UnsupportedProtocol,
                                            "未识别该接收器的电量协议",
                                        )),
                                        physical,
                                    );
                                    Some(QueryOutcome::Complete(false))
                                }
                            },
                        };
                        channel.close();
                        early
                    }
                };
                if let Some(outcome) = outcome {
                    return outcome;
                }
            }
        }
        let produced = self.sample_version(physical) != before;
        if budget.deferred() && !produced {
            QueryOutcome::Deferred
        } else {
            QueryOutcome::Complete(produced)
        }
    }

    fn make_channel(
        self: &Arc<Self>,
        device: &ReceiverEndpoint,
        reports: &HashSet<u32>,
    ) -> Box<dyn ReceiverChannel + Send> {
        let mut channel = device.make_channel();
        channel.set_allowed_input_reports(reports.clone());
        let weak = Arc::downgrade(self);
        channel.set_cancellation(Some(Arc::new(move || {
            weak.upgrade()
                .map(|engine| engine.is_stopping())
                .unwrap_or(true)
        })));
        channel
    }

    fn set_receiver_problem(&self, problem: Option<WirelessReadProblem>, physical: &str) {
        let mut state = self.state();
        match problem {
            Some(problem) => {
                state
                    .receiver_problems
                    .insert(physical.to_string(), problem);
                let State {
                    known,
                    observations,
                    ..
                } = &mut *state;
                for (identity, device) in known.iter() {
                    if device.physical == physical
                        && let Some(observation) = observations.get_mut(identity)
                    {
                        observation.sampled_since = None;
                    }
                }
            }
            None => {
                state.receiver_problems.remove(physical);
            }
        }
    }

    fn monitor_problem(&self, access: InputAccess) -> Option<WirelessReadProblem> {
        match access {
            InputAccess::Granted => None,
            InputAccess::NotDetermined => Some(WirelessReadProblem::new(
                WirelessReadIssue::InputMonitoringRequired,
                "需要输入监控才能读取 2.4G 电量",
            )),
            InputAccess::Denied => Some(WirelessReadProblem::new(
                WirelessReadIssue::InputMonitoringDenied,
                "设备访问被拒绝；请检查输入监控权限",
            )),
        }
    }

    fn record_open_failure(&self, error: ChannelError, physical: &str) {
        let code = error_code(error);
        if error.is_permission()
            && self.wait_for_input_monitoring
            && self.hid_access() != InputAccess::Granted
        {
            self.set_receiver_problem(
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::InputMonitoringDenied,
                    format!("设备访问被拒绝 {code}；请检查输入监控权限"),
                )),
                physical,
            );
        } else if error.is_permission() {
            // Linux has no Input Monitoring grant: a refused open is the udev rule, not a
            // permission prompt, and the remedy is the one `setup udev` installs.
            self.set_receiver_problem(
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::InterfaceUnavailable,
                    format!(
                        "无法打开接收器接口 {code}；运行 `sudo batteryharbor setup udev` 后重新插拔"
                    ),
                )),
                physical,
            );
        } else {
            self.set_receiver_problem(
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::InterfaceUnavailable,
                    format!("接收器接口暂不可用 {code}；可关闭其他驱动后重试"),
                )),
                physical,
            );
        }
    }

    fn record_observation(
        &self,
        physical: &str,
        slot: usize,
        link: Option<WirelessPeripheralLink>,
        problem: Option<WirelessReadProblem>,
    ) {
        let identity = identity::logical_id(physical, slot);
        self.state()
            .observations
            .entry(identity)
            .or_default()
            .update(link, problem);
    }

    // MARK: per-protocol queries

    fn query(
        self: &Arc<Self>,
        profile: &ReceiverProfile,
        channel: &mut BudgetedReceiverChannel<'_>,
        physical: &str,
        name: &str,
        budget: &ReceiverQueryBudget,
    ) {
        let mut reading: Option<BatteryReading> = None;
        let mut display_name = name.to_string();
        let mut observed_link: Option<WirelessPeripheralLink> = None;
        let mut problem: Option<WirelessReadProblem> = None;
        match profile.kind {
            Protocol::Pmo => {
                // Reserve all three windows before sending start so a budget yield does not
                // deliberately leave the device in a protocol session.
                if !budget.allow(1.3) || self.is_stopping() {
                    return;
                }
                let _ = channel.exchange(0, &pmo::query(pmo::START), 0.3, &|_, _| true, None);
                let cell = RefCell::new(None::<BatteryReading>);
                let _ = channel.exchange(
                    0,
                    &pmo::query(pmo::BATTERY),
                    0.8,
                    &|_, data: &[u8]| {
                        *cell.borrow_mut() = pmo::decode(Some(data));
                        cell.borrow().is_some()
                    },
                    None,
                );
                reading = cell.into_inner();
                if budget.started_query() {
                    channel.finish_session(0, &pmo::query(pmo::STOP), 0.2);
                }
            }
            Protocol::StandardHid => {
                if let Some(field) = &profile.standard {
                    reading = read_standard(field, channel);
                }
                problem = Some(WirelessReadProblem::new(
                    WirelessReadIssue::NoResponse,
                    "标准 HID 电量字段暂无可读值；请唤醒设备后重试",
                ));
            }
            Protocol::Razer => {
                let Some(transaction) = profile.transaction else {
                    return;
                };
                if let Some(query) = razer::query(transaction, razer::COMMAND_LEVEL)
                    && let Some((_, reply)) = channel.exchange(0, &query, 0.65, &|_, _| true, None)
                    && let Some(level) =
                        razer::decode(Some(&reply), transaction, razer::COMMAND_LEVEL)
                {
                    let charge_query =
                        razer::query(transaction, razer::COMMAND_CHARGE).unwrap_or_default();
                    let charge = channel
                        .exchange(0, &charge_query, 0.65, &|_, _| true, None)
                        .and_then(|(_, reply)| {
                            razer::decode(Some(&reply), transaction, razer::COMMAND_CHARGE)
                        });
                    if let Some(charge) = charge {
                        reading = Some(BatteryReading {
                            percent: Some(level),
                            charging: Some(charge != 0),
                            full: Some(level == 100 && charge == 0),
                            ..BatteryReading::default()
                        });
                    }
                }
            }
            Protocol::Compx => {
                let result = self.compx_battery(channel);
                reading = result.0;
                observed_link = result.1;
                problem = result.2;
            }
            Protocol::Mchose => {
                if let Some(report_id) = profile.report_id {
                    let length = if report_id == mchose::REPORT_ID_SHORT {
                        20
                    } else {
                        64
                    };
                    if let Some(query) = mchose::query(length) {
                        let reply = channel.feature_query(&query, report_id, 0.03);
                        reading = mchose::decode(reply.as_deref(), report_id);
                    }
                }
            }
            Protocol::AtkKeyboard => {
                let sequence: u16 = rand::random::<u16>().max(1);
                let length = profile.payload_length.unwrap_or(31);
                let cell = RefCell::new(None::<BatteryReading>);
                let _ = channel.exchange(
                    atk::REPORT_ID,
                    &atk::query_with_length(sequence, length),
                    0.65,
                    &|_, data: &[u8]| {
                        *cell.borrow_mut() =
                            atk::decode_with_length(Some(data), atk::REPORT_ID, sequence, length);
                        cell.borrow().is_some()
                    },
                    None,
                );
                reading = cell.into_inner();
            }
            Protocol::AsusMouse => {
                let cell = RefCell::new(None::<BatteryReading>);
                let _ = channel.exchange(
                    3,
                    &asus::query(false),
                    0.65,
                    &|_, data: &[u8]| {
                        *cell.borrow_mut() = asus::decode(Some(data), 3, false);
                        cell.borrow().is_some()
                    },
                    None,
                );
                reading = cell.into_inner();
            }
            Protocol::AsusOmni => {
                let pair_cell = RefCell::new(None::<(String, u16)>);
                let _ = channel.exchange(
                    1,
                    &asus::pair_query(),
                    0.65,
                    &|_, data: &[u8]| {
                        *pair_cell.borrow_mut() = asus::paired_keyboard(Some(data), 1);
                        pair_cell.borrow().is_some()
                    },
                    None,
                );
                if let Some(paired) = pair_cell.into_inner() {
                    let keyboard = self.state().enumerated.iter().find_map(|endpoint| {
                        (endpoint.info.physical_id() == physical
                            && ReceiverTable::is_asus_omni_battery_interface(&endpoint.info))
                        .then(|| endpoint.clone())
                    });
                    if let Some(keyboard) = keyboard {
                        let mut boxed = self.make_channel(&keyboard, &HashSet::from([2u32]));
                        let keyboard_cell = RefCell::new(None::<BatteryReading>);
                        {
                            let mut keyboard_channel =
                                BudgetedReceiverChannel::new(&mut *boxed, budget);
                            if keyboard_channel.open() {
                                let _ = keyboard_channel.exchange(
                                    2,
                                    &asus::query(true),
                                    0.65,
                                    &|_, data: &[u8]| {
                                        *keyboard_cell.borrow_mut() =
                                            asus::decode(Some(data), 2, true);
                                        keyboard_cell.borrow().is_some()
                                    },
                                    None,
                                );
                                keyboard_channel.close();
                            } else if !budget.deferred() {
                                self.record_open_failure(keyboard_channel.last_error(), physical);
                                return;
                            }
                        }
                        let keyboard_reading = keyboard_cell.into_inner();
                        if keyboard_reading.is_some() {
                            reading = keyboard_reading;
                            display_name = format!("ASUS {}", paired.0);
                        }
                    }
                }
            }
            Protocol::Glorious => {
                reading = channel
                    .feature_query(&glorious::query(), 0, 0.1)
                    .and_then(|reply| glorious::decode(Some(&reply)));
            }
            Protocol::EndgameGear => {
                // The first read only wakes the receiver; a second one carries the level.
                let mut reply = channel.feature_query(&endgame::query(), 0xa1, 0.35);
                if endgame::decode(reply.as_deref()).is_none() {
                    reply = channel.feature_query(&endgame::query(), 0xa1, 0.35);
                }
                reading = endgame::decode(reply.as_deref());
                if reading.is_none() && reply.is_some() {
                    problem = Some(WirelessReadProblem::new(
                        WirelessReadIssue::NoResponse,
                        "接收器已应答但设备休眠或未就绪，稍后自动重试",
                    ));
                }
            }
            Protocol::Vaxee => {
                reading = channel
                    .feature_query(&vaxee::query(), 0x0e, 0.12)
                    .and_then(|reply| vaxee::decode(Some(&reply)));
            }
            Protocol::NordicDongle => {
                reading = channel
                    .feature_query(&nordic::query(), 0x05, 0.09)
                    .and_then(|reply| nordic::decode(Some(&reply)));
            }
            Protocol::Keychron => {
                let cell = RefCell::new(None::<BatteryReading>);
                let _ = channel.exchange(
                    0xb3,
                    &keychron::ultra_link::query(),
                    0.65,
                    &|_, data: &[u8]| {
                        *cell.borrow_mut() = keychron::ultra_link::decode(Some(data), 0xb4);
                        cell.borrow().is_some()
                    },
                    None,
                );
                reading = cell.into_inner();
            }
            Protocol::SteelSeries => {
                // The 0x92 family answers the older command; 0xD2 the modern one. Some models
                // reply to only one of them, so try both before giving up.
                for command in steelseries::COMMANDS {
                    let cell = RefCell::new(None::<BatteryReading>);
                    let _ = channel.exchange(
                        0,
                        &steelseries::query_with(command),
                        0.65,
                        &|report_id: u32, data: &[u8]| {
                            if report_id != 0 {
                                return false;
                            }
                            *cell.borrow_mut() = steelseries::decode(Some(data));
                            cell.borrow().is_some()
                        },
                        None,
                    );
                    let decoded = cell.into_inner();
                    if decoded.is_some() {
                        reading = decoded;
                        break;
                    }
                }
            }
            Protocol::None => {}
            Protocol::Logitech
            | Protocol::Qhw
            | Protocol::AulaF75
            | Protocol::AulaSc580
            | Protocol::KeychronLink
            | Protocol::Yjx => {
                // Handled by their own paths in run(); reaching them here means the dispatch
                // above is wrong, and querying with the generic frame would be a guess.
                return;
            }
        }
        if let Some(reading) = reading {
            self.store(&reading, physical, 0, &display_name, &profile.category);
        } else if observed_link == Some(WirelessPeripheralLink::Offline) {
            self.record_observation(physical, 0, Some(WirelessPeripheralLink::Offline), None);
        } else if budget.deferred() {
            // A validated link reply is evidence even if the battery query had to yield.
            if let Some(link) = observed_link {
                let identity = identity::logical_id(physical, 0);
                self.state()
                    .observations
                    .entry(identity)
                    .or_default()
                    .update_link(link);
            }
        } else {
            let detail = || {
                format!(
                    "未收到有效电量（{}）；请唤醒设备或关闭占用接收器的网页驱动",
                    error_code(channel.last_error())
                )
            };
            let problem = problem.unwrap_or_else(|| {
                WirelessReadProblem::new(WirelessReadIssue::NoResponse, detail())
            });
            self.record_observation(physical, 0, observed_link, Some(problem));
        }
    }

    /// Only a validated negative link reply establishes that the peripheral is offline.
    /// Silence says nothing about the link, and an affirmative reply need not include a percentage.
    fn compx_battery(
        &self,
        channel: &mut dyn ReceiverChannel,
    ) -> (
        Option<BatteryReading>,
        Option<WirelessPeripheralLink>,
        Option<WirelessReadProblem>,
    ) {
        let Some(online_query) = compx::query(compx::COMMAND_LINK) else {
            return (None, None, None);
        };
        let online_cell = RefCell::new(None::<bool>);
        let _ = channel.exchange(
            compx::REPORT_ID,
            &online_query,
            0.65,
            &|_, data: &[u8]| {
                *online_cell.borrow_mut() =
                    compx::decode(Some(data), compx::REPORT_ID, compx::COMMAND_LINK)
                        .and_then(|reading| reading.online);
                online_cell.borrow().is_some()
            },
            None,
        );
        let Some(online) = online_cell.into_inner() else {
            let message = format!(
                "接收器无回复（{}）；请关闭占用接收器的网页驱动后重试",
                error_code(channel.last_error())
            );
            return (
                None,
                None,
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::NoResponse,
                    message,
                )),
            );
        };
        if !online {
            return (None, Some(WirelessPeripheralLink::Offline), None);
        }
        let Some(battery_query) = compx::query(compx::COMMAND_BATTERY) else {
            return (None, Some(WirelessPeripheralLink::Online), None);
        };
        let reading_cell = RefCell::new(None::<BatteryReading>);
        let _ = channel.exchange(
            compx::REPORT_ID,
            &battery_query,
            0.65,
            &|_, data: &[u8]| {
                *reading_cell.borrow_mut() =
                    compx::decode(Some(data), compx::REPORT_ID, compx::COMMAND_BATTERY);
                reading_cell.borrow().is_some()
            },
            None,
        );
        let reading = reading_cell.into_inner();
        let problem = if reading.is_none() {
            Some(WirelessReadProblem::new(
                WirelessReadIssue::NoBatteryLevel,
                "设备在线，但这次没有回报电量；稍后会自动重试",
            ))
        } else {
            None
        };
        (reading, Some(WirelessPeripheralLink::Online), problem)
    }

    fn query_aula(
        self: &Arc<Self>,
        channel: &mut dyn ReceiverChannel,
        kind: Protocol,
        physical: &str,
        name: &str,
        budget: &ReceiverQueryBudget,
    ) {
        let mut reading: Option<BatteryReading> = None;
        if kind == Protocol::AulaF75 {
            let cell = RefCell::new(None::<BatteryReading>);
            let _ = channel.exchange(
                aula::f75::REPORT_ID,
                &aula::f75::query(),
                0.65,
                &|_, data: &[u8]| {
                    *cell.borrow_mut() = aula::f75::decode(Some(data), aula::f75::REPORT_ID);
                    cell.borrow().is_some()
                },
                None,
            );
            reading = cell.into_inner();
        } else {
            let sequence: u8 = rand::random();
            let query = aula::sc580::query(sequence);
            if channel
                .exchange(0x0f, &query, 0.02, &|_, _| false, None)
                .is_none()
            {
                for _ in 0..3 {
                    let reply =
                        channel.feature_query(&[0x0f, 1, 0x30, 0, sequence, 1, 0], 0x0f, 0.1);
                    if let Some(decoded) = aula::sc580::decode(reply.as_deref(), sequence) {
                        reading = Some(decoded);
                        break;
                    }
                }
            }
        }
        if let Some(reading) = reading {
            if reading.percent.is_some() {
                let category = if kind == Protocol::AulaF75 {
                    "Keyboard"
                } else {
                    "Mouse"
                };
                self.store(&reading, physical, 0, name, category);
            } else {
                self.record_observation(
                    physical,
                    0,
                    Some(WirelessPeripheralLink::Online),
                    Some(WirelessReadProblem::new(
                        WirelessReadIssue::NoBatteryLevel,
                        "设备已连接充电线，接收器不提供真实百分比；切回 2.4G 后刷新",
                    )),
                );
            }
        } else if !budget.deferred() {
            let detail = format!(
                "未收到有效电量（{}）；请切到 2.4G、唤醒设备并关闭其他驱动",
                error_code(channel.last_error())
            );
            self.record_observation(
                physical,
                0,
                None,
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::NoResponse,
                    detail,
                )),
            );
        }
    }

    // MARK: Logitech HID++

    fn cached_feature(&self, identity: &str, feature: u16) -> Option<u8> {
        self.state()
            .features
            .get(identity)
            .and_then(|features| features.get(&feature))
            .copied()
    }

    fn drop_feature(&self, identity: &str, feature: u16) {
        if let Some(features) = self.state().features.get_mut(identity) {
            features.remove(&feature);
        }
    }

    /// Asks for a feature index without letting the channel-wide `rejected` flag leak into the
    /// caller's control flow. A device that lacks 0x1004 but has 0x1000 (the G304 is one) must
    /// still be read, so "feature absent" and "slot empty" are separate outcomes.
    fn probe_feature(
        &self,
        channel: &mut dyn ReceiverChannel,
        slot: u8,
        feature: u16,
        identity: &str,
        timeout: f64,
    ) -> FeatureProbe {
        if let Some(cached) = self.cached_feature(identity, feature)
            && cached != 0
        {
            return FeatureProbe::Index(cached);
        }
        let sub = logitech::sub_id(0);
        let query = hidpp_short(slot, 0, 0, &[(feature >> 8) as u8, (feature & 0xff) as u8]);
        let reply = channel.verified_exchange(
            0x10,
            &query,
            timeout,
            &|_, data: &[u8]| {
                let Some(envelope) = logitech::envelope(Some(data), 0x11)
                    .or_else(|| logitech::envelope(Some(data), 0x10))
                else {
                    return false;
                };
                envelope.slot == usize::from(slot)
                    && envelope.feature == 0
                    && envelope.function == usize::from(sub)
            },
            Some(&|_, data: &[u8]| logitech::is_error(data, slot, sub)),
        );
        if channel.rejected() {
            return FeatureProbe::Rejected;
        }
        let Some((report_id, data)) = reply else {
            return FeatureProbe::Absent;
        };
        let Some(envelope) = logitech::envelope(Some(&data), report_id as u8) else {
            return FeatureProbe::Absent;
        };
        let Some(&first) = envelope.payload.first() else {
            return FeatureProbe::Absent;
        };
        if first == 0 {
            return FeatureProbe::Absent;
        }
        self.state()
            .features
            .entry(identity.to_string())
            .or_default()
            .insert(feature, first);
        FeatureProbe::Index(first)
    }

    /// Leave enough time to finish a verified exchange, including its drain send.
    fn hidpp_window(timeout: f64) -> f64 {
        timeout.min(0.08) + 2.0 * timeout
    }

    /// Resume at the next pending feature lookup or battery read, not at the first slot.
    fn read_logitech_battery(
        &self,
        channel: &mut dyn ReceiverChannel,
        slot: u8,
        identity: &str,
        timeout: f64,
        query: &mut LogitechSlotQuery,
        budget: &ReceiverQueryBudget,
    ) -> BatteryProbe {
        let window = Self::hidpp_window(timeout);
        while !self.is_stopping() {
            let feature = query.feature;
            if query.index.is_none() {
                if self.cached_feature(identity, feature).is_none() && !budget.allow(window) {
                    return BatteryProbe::Deferred;
                }
                let probe = self.probe_feature(channel, slot, feature, identity, timeout);
                if budget.deferred() {
                    return BatteryProbe::Deferred;
                }
                match probe {
                    FeatureProbe::Index(index) => query.index = Some(index),
                    FeatureProbe::Absent => {}
                    FeatureProbe::Rejected => query.saw_rejection = true,
                }
            }
            if let Some(index) = query.index {
                if !budget.allow(window) {
                    return BatteryProbe::Deferred;
                }
                let function: u8 = if feature == 0x1004 { 1 } else { 0 };
                let reply = hidpp_call(channel, slot, index, function, &[], timeout);
                if let Some(decoded) = logitech::decode_battery(reply.as_deref(), feature) {
                    return BatteryProbe::Reading(decoded);
                }
                if budget.deferred() {
                    return BatteryProbe::Deferred;
                }
                // A cached index can go stale after re-pairing. Resolve it once more, even if
                // the new lookup has to wait for the next pass.
                if !query.retried_index {
                    self.drop_feature(identity, feature);
                    query.index = None;
                    query.retried_index = true;
                    continue;
                }
            }
            if feature == 0x1000 {
                return if query.saw_rejection {
                    BatteryProbe::Rejected
                } else {
                    BatteryProbe::Absent
                };
            }
            query.feature = 0x1000;
            query.index = None;
            query.retried_index = false;
        }
        BatteryProbe::Deferred
    }

    fn logitech_sweep(&self, physical: &str, targets: &BTreeSet<String>) -> LogitechSweep {
        if let Some(slot) = self.support_slot {
            return LogitechSweep {
                remaining_slots: VecDeque::from([slot]),
                known_slots: BTreeSet::from([slot]),
                current: LogitechSlotQuery::default(),
                found_reading: false,
            };
        }
        // Start with previously identified devices, then visit the remaining physical slots.
        let known_slots: BTreeSet<u8> = {
            let state = self.state();
            state
                .known
                .keys()
                .filter(|identity| identity::physical_id(identity) == Some(physical))
                .filter_map(|identity| identity::slot_of(identity))
                .filter_map(|slot| slot.parse::<u8>().ok())
                .filter(|slot| (1..=6).contains(slot))
                .collect()
        };
        let mut order: Vec<u8> = known_slots.iter().copied().collect();
        order.extend((1u8..=6).filter(|slot| !known_slots.contains(slot)));
        let slots: Vec<u8> = if targets.is_empty() {
            order
        } else {
            order
                .into_iter()
                .filter(|slot| {
                    targets.contains(&identity::logical_id(physical, usize::from(*slot)))
                })
                .collect()
        };
        LogitechSweep {
            remaining_slots: VecDeque::from(slots),
            known_slots,
            current: LogitechSlotQuery::default(),
            found_reading: false,
        }
    }

    fn query_logitech(
        &self,
        channel: &mut BudgetedReceiverChannel<'_>,
        job: &mut Job,
        physical: &str,
        budget: &ReceiverQueryBudget,
    ) -> QueryOutcome {
        let mut sweep = job
            .logitech_sweep
            .take()
            .unwrap_or_else(|| self.logitech_sweep(physical, &job.active_targets));
        while let Some(&slot) = sweep.remaining_slots.front() {
            if self.is_stopping() {
                job.logitech_sweep = Some(sweep);
                return QueryOutcome::Deferred;
            }
            let identity = identity::logical_id(physical, usize::from(slot));
            // Unseen slots get a shorter timeout. Keep known slots on their existing window.
            let timeout = if sweep.known_slots.contains(&slot) {
                0.3
            } else {
                0.15
            };
            match self.read_logitech_battery(
                channel,
                slot,
                &identity,
                timeout,
                &mut sweep.current,
                budget,
            ) {
                BatteryProbe::Reading(reading) => {
                    // Battery is useful even if the optional name/type lookup cannot finish in
                    // this pass. Preserve the previous name if it is already known.
                    let previous = self.state().known.get(&identity).cloned();
                    let device = if self.support_slot.is_none()
                        && budget.remaining() >= Self::hidpp_window(timeout)
                    {
                        self.logitech_device(channel, slot, &identity, timeout)
                    } else {
                        None
                    };
                    let name = device
                        .as_ref()
                        .map(|(name, _)| name.clone())
                        .or_else(|| previous.as_ref().map(|known| known.name.clone()))
                        .unwrap_or_else(|| format!("Logitech 设备 {slot}"));
                    let category = device
                        .as_ref()
                        .map(|(_, category)| category.clone())
                        .or_else(|| previous.as_ref().map(|known| known.category.clone()))
                        .unwrap_or_else(|| "Accessory".to_string());
                    self.store(&reading, physical, usize::from(slot), &name, &category);
                    sweep.found_reading = true;
                }
                BatteryProbe::Rejected | BatteryProbe::Absent => {
                    // A feature error is not necessarily proof that a paired device
                    // disconnected. Do not let one silent slot downgrade the other slots.
                    if sweep.known_slots.contains(&slot) {
                        self.record_observation(
                            physical,
                            usize::from(slot),
                            None,
                            Some(WirelessReadProblem::new(
                                WirelessReadIssue::NoResponse,
                                "未找到支持的电量回复；可能休眠或协议尚未适配",
                            )),
                        );
                    }
                }
                BatteryProbe::Deferred => {
                    job.logitech_sweep = Some(sweep);
                    return QueryOutcome::Deferred;
                }
            }
            sweep.remaining_slots.pop_front();
            sweep.current = LogitechSlotQuery::default();
            if budget.deferred() && !sweep.remaining_slots.is_empty() {
                job.logitech_sweep = Some(sweep);
                return QueryOutcome::Deferred;
            }
        }
        let produced = sweep.found_reading;
        job.logitech_sweep = Some(sweep);
        QueryOutcome::Complete(produced)
    }

    fn logitech_device(
        &self,
        channel: &mut dyn ReceiverChannel,
        slot: u8,
        identity: &str,
        timeout: f64,
    ) -> Option<(String, String)> {
        if let Some(cached) = self.state().names.get(identity) {
            return Some(cached.clone());
        }
        let FeatureProbe::Index(index) =
            self.probe_feature(channel, slot, 0x0005, identity, timeout)
        else {
            return None;
        };
        let count_payload = hidpp_call(channel, slot, index, 0, &[], timeout)?;
        let count = *count_payload.first()?;
        if !(1..=96).contains(&count) {
            return None;
        }
        let mut name: Vec<u8> = Vec::new();
        while name.len() < usize::from(count) {
            let part = hidpp_call(channel, slot, index, 1, &[name.len() as u8], timeout)?;
            if part.is_empty() {
                return None;
            }
            let take = usize::from(count) - name.len();
            name.extend(part.iter().take(take));
        }
        let text = String::from_utf8(name).ok()?;
        if text.is_empty() {
            return None;
        }
        let kind = hidpp_call(channel, slot, index, 2, &[], timeout)
            .and_then(|payload| payload.first().copied());
        let device = (
            text,
            logitech::category_for_type(kind.unwrap_or(0xff)).to_string(),
        );
        // A budget yield or a temporary timeout must not permanently cache a guessed category.
        if kind.is_some() {
            self.state()
                .names
                .insert(identity.to_string(), device.clone());
        }
        Some(device)
    }

    // MARK: Keychron Link

    fn handle_keychron_link(
        self: &Arc<Self>,
        device: &ReceiverEndpoint,
        physical: &str,
        name: &str,
        targets: &BTreeSet<String>,
        budget: &ReceiverQueryBudget,
    ) {
        self.remember(
            &identity::logical_id(physical, 0),
            physical,
            name,
            "Keyboard",
        );
        let mut listener = self.listener(physical);
        if listener.is_none() {
            let mut boxed = self.make_channel(device, &HashSet::from([0u32]));
            {
                let mut channel = BudgetedReceiverChannel::new(&mut *boxed, budget);
                if !channel.open() {
                    if !budget.deferred() {
                        self.record_open_failure(channel.last_error(), physical);
                    }
                    return;
                }
            }
            self.set_receiver_problem(None, physical);
            let weak = Arc::downgrade(self);
            let physical_owned = physical.to_string();
            let name_owned = name.to_string();
            boxed.set_input_handler(Some(Arc::new(move |_report_id: u32, data: Vec<u8>| {
                if let Some(engine) = weak.upgrade()
                    && let Some(reading) = keychron::link::decode(Some(&data))
                {
                    engine.store(&reading, &physical_owned, 0, &name_owned, "Keyboard");
                }
            })));
            self.set_listener(physical, Some(boxed));
            listener = self.listener(physical);
        }
        // A Link dongle answers only while the keyboard is awake, so poll at a bounded rate.
        let now = self.clock.uptime();
        let identity = identity::logical_id(physical, 0);
        let usable = {
            let state = self.state();
            state
                .observations
                .get(&identity)
                .map(|observation| {
                    observation.has_usable_sample(
                        state.samples.get(&identity),
                        true,
                        self.clock.date(),
                        self.preferences.interval(),
                    )
                })
                .unwrap_or(false)
        };
        let targeted = targets.contains(&identity);
        let last_attempt = {
            let state = self.state();
            state.link_attempts.get(physical).copied().unwrap_or(now)
        };
        if targeted || (!usable && (targets.is_empty() || now - last_attempt >= 120.0)) {
            if let Some(listener) = listener {
                self.state().link_attempts.insert(physical.to_string(), now);
                let before = self.sample_version(physical);
                let mut guard = listener_guard(&listener);
                {
                    let mut channel = BudgetedReceiverChannel::new(&mut **guard, budget);
                    let _ = channel.exchange(
                        0,
                        &keychron::link::query(),
                        0.65,
                        &|_, data: &[u8]| keychron::link::decode(Some(data)).is_some(),
                        None,
                    );
                }
                drop(guard);
                if !budget.deferred() && self.sample_version(physical) == before {
                    self.record_observation(
                        physical,
                        0,
                        None,
                        Some(WirelessReadProblem::new(
                            WirelessReadIssue::WaitingForPush,
                            "等待键盘主动推送电量（当前固件实测无应答）",
                        )),
                    );
                }
            }
        }
    }

    // MARK: YJX

    fn handle_yjx(
        self: &Arc<Self>,
        device: &ReceiverEndpoint,
        physical: &str,
        name: &str,
        targets: &BTreeSet<String>,
        budget: &ReceiverQueryBudget,
    ) {
        self.remember(&identity::logical_id(physical, 0), physical, name, "Mouse");
        let mut listener = self.listener(physical);
        if listener.is_none() {
            let mut boxed = self.make_channel(device, &HashSet::from([0xabu32, 0xf0u32]));
            {
                let mut channel = BudgetedReceiverChannel::new(&mut *boxed, budget);
                if !channel.open() {
                    if !budget.deferred() {
                        self.record_open_failure(channel.last_error(), physical);
                    }
                    return;
                }
            }
            self.set_receiver_problem(None, physical);
            let weak = Arc::downgrade(self);
            let physical_owned = physical.to_string();
            let name_owned = name.to_string();
            boxed.set_input_handler(Some(Arc::new(move |report_id: u32, data: Vec<u8>| {
                if let Some(engine) = weak.upgrade()
                    && let Some(reading) = yjx::decode(Some(&data), report_id as u8)
                {
                    engine.store(&reading, &physical_owned, 0, &name_owned, "Mouse");
                }
            })));
            self.set_listener(physical, Some(boxed));
            listener = self.listener(physical);
        }
        let identity = identity::logical_id(physical, 0);
        if !(targets.is_empty() || targets.contains(&identity)) {
            return;
        }
        let Some(listener) = listener else {
            return;
        };
        let before = self.sample_version(physical);
        let mut guard = listener_guard(&listener);
        {
            let mut channel = BudgetedReceiverChannel::new(&mut **guard, budget);
            let _ = channel.exchange(
                0xf0,
                &yjx::online_query(),
                0.65,
                &|report_id: u32, data: &[u8]| {
                    let command = if data.first() == Some(&(report_id as u8)) {
                        data.get(1).copied()
                    } else {
                        data.first().copied()
                    };
                    command == Some(0xed)
                },
                None,
            );
            for _ in 0..2 {
                if self.sample_version(physical) != before {
                    break;
                }
                let _ = channel.exchange(
                    0xf0,
                    &yjx::battery_query(),
                    0.65,
                    &|report_id: u32, data: &[u8]| {
                        yjx::decode(Some(data), report_id as u8).is_some()
                    },
                    None,
                );
            }
        }
        drop(guard);
        if !budget.deferred() && self.sample_version(physical) == before {
            self.record_observation(
                physical,
                0,
                None,
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::NoResponse,
                    "接口已打开，未收到有效 0x30 电量回复；请唤醒设备或关闭占用接收器的网页驱动",
                )),
            );
        }
    }

    // MARK: storage

    fn remember(&self, identity: &str, physical: &str, name: &str, category: &str) {
        if category == "Unknown" {
            return;
        }
        self.state().known.insert(
            identity.to_string(),
            KnownDevice {
                physical: physical.to_string(),
                name: name.to_string(),
                category: category.to_string(),
            },
        );
    }

    fn store(
        &self,
        reading: &BatteryReading,
        physical: &str,
        slot: usize,
        name: &str,
        category: &str,
    ) {
        if category == "Unknown" {
            return;
        }
        let identity = identity::logical_id(physical, slot);
        let Some(percent) = reading.percent else {
            // Some devices affirm the link or charging state but do not supply a value.
            // Do not erase an earlier percentage or refresh its timestamp in that case.
            self.record_observation(
                physical,
                slot,
                Some(WirelessPeripheralLink::Online),
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::NoBatteryLevel,
                    "设备已响应，但没有可用的电量读数",
                )),
            );
            return;
        };
        if percent > 100 {
            self.record_observation(
                physical,
                slot,
                Some(WirelessPeripheralLink::Online),
                Some(WirelessReadProblem::new(
                    WirelessReadIssue::NoBatteryLevel,
                    "设备已响应，但没有可用的电量读数",
                )),
            );
            return;
        }
        let sample = DeviceSample::new(reading, self.clock.date());
        let mut state = self.state();
        // A temporary generic classification must not erase a more precise category.
        let previous = state
            .known
            .get(&identity)
            .map(|known| known.category.clone())
            .unwrap_or_else(|| "Accessory".to_string());
        let effective = if category == "Accessory" {
            previous
        } else {
            category.to_string()
        };
        state.known.insert(
            identity.clone(),
            KnownDevice {
                physical: physical.to_string(),
                name: name.to_string(),
                category: effective,
            },
        );
        state.samples.insert(identity.clone(), sample.clone());
        // An unplug/reopen can yield a new reading within the same engine pass. Preserve the
        // discontinuity even when no intermediate row was published.
        let since = if reading.charging == Some(true) || reading.full == Some(true) {
            None
        } else {
            state
                .observations
                .get(&identity)
                .and_then(|observation| observation.sampled_since)
        };
        state.observations.insert(
            identity,
            WirelessObservation {
                link: WirelessPeripheralLink::Online,
                has_confirmed_sample: true,
                problem: None,
                sampled_since: Some(since.unwrap_or(sample.updated)),
            },
        );
        *state
            .sample_versions
            .entry(physical.to_string())
            .or_insert(0) += 1;
        state.needs_publish = true;
    }

    fn apply_deletions(&self, present: &BTreeSet<String>) {
        let targets = std::mem::take(&mut self.state().deletion_targets);
        for identity in targets {
            let known = self.state().known.get(&identity).cloned();
            let Some(known) = known else { continue };
            if present.contains(&known.physical) {
                continue;
            }
            {
                let mut state = self.state();
                state.known.remove(&identity);
                state.samples.remove(&identity);
                state.observations.remove(&identity);
                state.published.remove(&identity);
            }
            self.publisher.withdraw(&identity);
            self.preferences.set_mapped(&identity, false);
        }
    }

    fn reconcile(&self, present: &BTreeSet<String>, interval: f64) {
        let now = self.clock.date();
        let (known, samples, observations, unavailable) = {
            let state = self.state();
            let mut unavailable: BTreeSet<String> =
                state.receiver_problems.keys().cloned().collect();
            unavailable.extend(state.unsupported.iter().cloned());
            (
                state.known.clone(),
                state.samples.clone(),
                state.observations.clone(),
                unavailable,
            )
        };
        for (identity, info) in &known {
            let sample = samples.get(identity);
            let observation = observations.get(identity).cloned().unwrap_or_default();
            let receiver_ready =
                present.contains(&info.physical) && !unavailable.contains(&info.physical);
            let already_published = self.state().published.contains_key(identity);
            // A short silence can hold an existing display in the system menu, but it cannot
            // create or restore one. New publication requires a current value.
            let usable = observation.has_usable_sample(sample, receiver_ready, now, interval);
            let current = observation.reading_is_current(sample, receiver_ready, now, interval);
            let Some(sample) = sample else {
                if self.state().published.remove(identity).is_some() {
                    self.publisher.withdraw(identity);
                }
                continue;
            };
            if !self.preferences.mapped(identity) || !usable || !(already_published || current) {
                if self.state().published.remove(identity).is_some() {
                    self.publisher.withdraw(identity);
                }
                continue;
            }
            let reading = BatteryReading {
                percent: sample.percent,
                charging: sample.charging,
                full: sample.full,
                approximate: sample.approximate,
                online: None,
                percent_step: sample.percent_step,
            };
            let candidate = PublishedReading {
                reading: reading.clone(),
                name: info.name.clone(),
                category: info.category.clone(),
            };
            let differs = self
                .state()
                .published
                .get(identity)
                .map(|published| published != &candidate)
                .unwrap_or(true);
            if current
                && differs
                && self
                    .publisher
                    .publish(identity, &info.name, &info.category, &reading)
            {
                self.state().published.insert(identity.clone(), candidate);
            }
        }
    }

    fn build_rows(&self, present: &BTreeSet<String>, interval: f64) {
        let now = self.clock.date();
        let mut result: Vec<WirelessRow> = Vec::new();
        let (
            known,
            samples,
            observations,
            receiver_problems,
            permission,
            supported,
            published,
            unsupported,
        ) = {
            let state = self.state();
            (
                state.known.clone(),
                state.samples.clone(),
                state.observations.clone(),
                state.receiver_problems.clone(),
                state.access,
                state.jobs.keys().cloned().collect::<BTreeSet<String>>(),
                state.published.clone(),
                state.unsupported.clone(),
            )
        };

        for (identity, info) in &known {
            let sample = samples.get(identity);
            let connected = present.contains(&info.physical);
            let receiver_problem =
                if self.wait_for_input_monitoring && supported.contains(&info.physical) {
                    self.monitor_problem(permission)
                        .or_else(|| receiver_problems.get(&info.physical).cloned())
                } else {
                    receiver_problems.get(&info.physical).cloned()
                };
            let unrecognized = unsupported.contains(&info.physical)
                || receiver_problem
                    .as_ref()
                    .is_some_and(|problem| problem.issue == WirelessReadIssue::UnsupportedProtocol);
            let observation = observations.get(identity).cloned().unwrap_or_default();
            let receiver_ready = connected && receiver_problem.is_none() && !unrecognized;
            let fresh = observation.has_usable_sample(sample, receiver_ready, now, interval);
            let is_published = published.contains_key(identity);
            let mapped = self.preferences.mapped(identity);
            // Only explicit link evidence proves offline. A healthy reading ages out, while an
            // affirmative link without a new level can still be reported independently.
            let link = if !connected {
                WirelessPeripheralLink::Unconfirmed
            } else if observation.link == WirelessPeripheralLink::Offline {
                WirelessPeripheralLink::Offline
            } else if !receiver_ready
                || (observation.has_confirmed_sample && !fresh && observation.problem.is_none())
            {
                WirelessPeripheralLink::Unconfirmed
            } else {
                observation.link
            };
            let problem = receiver_problem
                .clone()
                .or_else(|| observation.problem.clone());
            let issue = if !connected {
                None
            } else if unrecognized {
                Some(WirelessReadIssue::UnsupportedProtocol)
            } else {
                problem.as_ref().map(|problem| problem.issue)
            };
            let current = observation.reading_is_current(sample, receiver_ready, now, interval);
            let availability = match sample.and_then(|sample| sample.percent) {
                None => WirelessReadingAvailability::Unavailable,
                Some(_) if current => WirelessReadingAvailability::Current,
                Some(_) => WirelessReadingAvailability::Cached,
            };
            let mut status = if !connected {
                "接收器未连接".to_string()
            } else if unrecognized {
                "未识别该接收器的电量协议，可导出诊断反馈".to_string()
            } else if link == WirelessPeripheralLink::Offline {
                "设备未开机或未切到 2.4G".to_string()
            } else if is_published {
                "已映射到系统电量".to_string()
            } else if fresh {
                if mapped {
                    "等待系统接收".to_string()
                } else {
                    "已读取，未选择映射".to_string()
                }
            } else if let Some(sample) = sample {
                let age = now - sample.updated;
                let clock = short_time(sample.updated);
                let relative = if age >= 3600.0 {
                    format!("{} 小时前", (age / 3600.0) as i64)
                } else {
                    format!("{} 分钟前", 1.max((age / 60.0) as i64))
                };
                format!("上次读取 {clock}（{relative}）")
            } else {
                "等待有效电量".to_string()
            };
            if connected
                && !unrecognized
                && let Some(problem) = &problem
                && (receiver_problem.is_some()
                    || sample.is_none()
                    || now - sample.map(|sample| sample.updated).unwrap_or(0.0) > ERROR_GRACE)
            {
                status.push('；');
                status.push_str(&problem.message);
            }
            let slot = identity::slot_of(identity)
                .and_then(|slot| slot.parse::<usize>().ok())
                .unwrap_or(0);
            result.push(WirelessRow {
                id: identity.clone(),
                physical: info.physical.clone(),
                slot,
                name: info.name.clone(),
                category: info.category.clone(),
                status,
                sample: sample.cloned(),
                connected,
                peripheral_link: link,
                reading_availability: availability,
                read_issue: issue,
                mapped,
                published: is_published,
                selectable: !unrecognized,
                fresh,
                sampled_since: observation.sampled_since,
            });
        }
        if self.support_slot.is_none() && std::env::var_os("BB_DEBUG").is_some() {
            eprintln!("rows: known={} result={}", known.len(), result.len());
        }
        // Save the normal cache only on changed rows. Never write a support report here.
        if self.publish_rows(result) {
            self.persist();
        }
    }

    /// Publishes the rows and reports whether they differ from the previously published set.
    fn publish_rows(&self, result: Vec<WirelessRow>) -> bool {
        let changed = {
            let mut state = self.state();
            let changed = state.rows != result;
            state.rows = result.clone();
            changed
        };
        if changed {
            let observers = self
                .observers
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            for observer in observers {
                observer(&result);
            }
        }
        changed
    }

    // MARK: persistence

    fn load_persisted(&self) {
        // Drop the placeholder slot-0 rows the first Swift build saved for Logitech receivers:
        // those devices only ever live in numbered slots.
        if let Some(Value::Object(legacy)) = self.preferences.raw(keys::KNOWN) {
            let mut legacy = legacy;
            let logitech_physicals: BTreeSet<String> = legacy
                .values()
                .filter_map(|info| info.get("physical").and_then(Value::as_str))
                .filter(|physical| physical.starts_with("046d:"))
                .map(str::to_string)
                .collect();
            let mut removed = false;
            for physical in logitech_physicals {
                let placeholder = format!("{IDENTITY_PREFIX}{physical}.0");
                let prefix = format!("{IDENTITY_PREFIX}{physical}.");
                let has_real_slot = legacy
                    .keys()
                    .any(|key| key.starts_with(&prefix) && !key.ends_with(".0"));
                if has_real_slot && legacy.remove(&placeholder).is_some() {
                    removed = true;
                }
            }
            if removed {
                self.preferences
                    .set_raw(keys::KNOWN, Some(Value::Object(legacy)));
            }
        }
        if let Some(Value::Object(stored)) = self.preferences.raw(keys::KNOWN) {
            let mut state = self.state();
            for (identity, info) in stored {
                let (Some(physical), Some(name), Some(category)) = (
                    info.get("physical").and_then(Value::as_str),
                    info.get("name").and_then(Value::as_str),
                    info.get("category").and_then(Value::as_str),
                ) else {
                    continue;
                };
                state.known.insert(
                    identity.clone(),
                    KnownDevice {
                        physical: physical.to_string(),
                        name: name.to_string(),
                        category: category.to_string(),
                    },
                );
            }
        }
        if let Some(Value::Object(stored)) = self.preferences.raw(keys::SAMPLES) {
            let mut state = self.state();
            for (identity, raw) in stored {
                // Earlier builds stored {reading: {...}, updated: n}; accept both shapes so a
                // cached percentage survives the rewrite.
                let reading = raw.get("reading").unwrap_or(&raw);
                let percent = reading
                    .get("percent")
                    .and_then(Value::as_u64)
                    .map(|value| value as u8);
                let stamp = raw.get("updated").and_then(Value::as_f64).unwrap_or(0.0);
                if stamp <= 0.0 {
                    continue;
                }
                let battery = BatteryReading {
                    percent,
                    charging: reading.get("charging").and_then(Value::as_bool),
                    full: reading.get("full").and_then(Value::as_bool),
                    approximate: reading
                        .get("approximate")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    online: None,
                    percent_step: reading
                        .get("percentStep")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u8,
                };
                state
                    .samples
                    .insert(identity.clone(), DeviceSample::new(&battery, stamp));
            }
        }
    }

    fn persist(&self) {
        let (known, samples) = {
            let state = self.state();
            (state.known.clone(), state.samples.clone())
        };
        let mut known_out = Map::new();
        for (identity, info) in &known {
            let mut entry = Map::new();
            entry.insert("identity".into(), Value::String(identity.clone()));
            entry.insert("physical".into(), Value::String(info.physical.clone()));
            entry.insert("name".into(), Value::String(info.name.clone()));
            entry.insert("category".into(), Value::String(info.category.clone()));
            known_out.insert(identity.clone(), Value::Object(entry));
        }
        let mut samples_out = Map::new();
        for (identity, sample) in &samples {
            let mut entry = Map::new();
            entry.insert(
                "percent".into(),
                sample.percent.map(Value::from).unwrap_or(Value::Null),
            );
            entry.insert("approximate".into(), Value::Bool(sample.approximate));
            entry.insert("updated".into(), Value::from(sample.updated));
            if sample.percent_step != 1 {
                entry.insert("percentStep".into(), Value::from(sample.percent_step));
            }
            if let Some(charging) = sample.charging {
                entry.insert("charging".into(), Value::Bool(charging));
            }
            if let Some(full) = sample.full {
                entry.insert("full".into(), Value::Bool(full));
            }
            samples_out.insert(identity.clone(), Value::Object(entry));
        }
        self.preferences
            .set_raw(keys::KNOWN, Some(Value::Object(known_out)));
        self.preferences
            .set_raw(keys::SAMPLES, Some(Value::Object(samples_out)));
    }

    /// Run a single step and keep the result solely as a shareable typed summary.
    /// The caller owns this engine and supplies only endpoints for the selected receiver.
    pub fn capture_support_reading(self: &Arc<Self>, physical: &str, slot: u8) -> SupportReading {
        assert_eq!(self.support_slot, Some(slot));
        self.poll_once();
        let identity = identity::logical_id(physical, usize::from(slot));
        let (row, observed_link, completed, receiver_problem) = {
            let state = self.state();
            (
                state.rows.iter().find(|row| row.id == identity).cloned(),
                state.observations.get(&identity).cloned(),
                state
                    .jobs
                    .get(physical)
                    .map(|job| !job.requested_full_sweep)
                    .unwrap_or(false),
                state.receiver_problems.get(physical).cloned(),
            )
        };
        self.close_listeners();
        SupportReading {
            slot,
            completed,
            peripheral_link: row
                .as_ref()
                .map(|row| row.peripheral_link)
                .or_else(|| observed_link.as_ref().map(|observation| observation.link))
                .unwrap_or(WirelessPeripheralLink::Unconfirmed),
            availability: row
                .as_ref()
                .map(|row| row.reading_availability)
                .unwrap_or(WirelessReadingAvailability::Unavailable),
            issue: row
                .as_ref()
                .and_then(|row| row.read_issue)
                .or_else(|| receiver_problem.map(|problem| problem.issue))
                .or_else(|| {
                    observed_link
                        .as_ref()
                        .and_then(|observation| observation.problem.as_ref())
                        .map(|problem| problem.issue)
                }),
            percent: row
                .as_ref()
                .and_then(|row| row.sample.as_ref())
                .and_then(|sample| sample.percent),
            charging: row
                .as_ref()
                .and_then(|row| row.sample.as_ref())
                .and_then(|sample| sample.charging),
            full: row
                .as_ref()
                .and_then(|row| row.sample.as_ref())
                .and_then(|sample| sample.full),
            approximate: row
                .as_ref()
                .and_then(|row| row.sample.as_ref())
                .map(|sample| sample.approximate)
                .unwrap_or(false),
        }
    }
}

/// Read a standard HID Feature field without writing a report first.
fn read_standard(
    field: &StandardField,
    channel: &mut dyn ReceiverChannel,
) -> Option<BatteryReading> {
    if !field.is_feature {
        return None;
    }
    let id_bytes = usize::from(field.report_id != 0);
    let byte_count = id_bytes + field.byte_count();
    let report = channel.read_feature_report(field.report_id, byte_count)?;
    StandardBattery::decode(field, &report)
}

/// The six-byte HID++ short message.
fn hidpp_short(slot: u8, feature: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let mut message = vec![0u8; 6];
    message[0] = slot;
    message[1] = feature;
    message[2] = logitech::sub_id(function);
    for (index, value) in params.iter().take(3).enumerate() {
        message[3 + index] = *value;
    }
    message
}

fn hidpp_call(
    channel: &mut dyn ReceiverChannel,
    slot: u8,
    feature: u8,
    function: u8,
    params: &[u8],
    timeout: f64,
) -> Option<Vec<u8>> {
    let sub = logitech::sub_id(function);
    let query = hidpp_short(slot, feature, function, params);
    let reply = channel.verified_exchange(
        0x10,
        &query,
        timeout,
        &|_, data: &[u8]| {
            let Some(envelope) = logitech::envelope(Some(data), 0x11)
                .or_else(|| logitech::envelope(Some(data), 0x10))
            else {
                return false;
            };
            envelope.slot == usize::from(slot)
                && envelope.feature == usize::from(feature)
                && envelope.function == usize::from(sub)
        },
        Some(&|_, data: &[u8]| logitech::is_error(data, slot, sub)),
    )?;
    logitech::envelope(Some(&reply.1), reply.0 as u8).map(|envelope| envelope.payload)
}

fn error_code(error: ChannelError) -> String {
    match error {
        ChannelError::Io(errno) => format!("0x{errno:08x}"),
        other => other.as_str().to_string(),
    }
}

fn listener_guard(
    channel: &Arc<Mutex<Box<dyn ReceiverChannel + Send>>>,
) -> MutexGuard<'_, Box<dyn ReceiverChannel + Send>> {
    channel.lock().unwrap_or_else(|error| error.into_inner())
}

/// Local short time (`%H:%M`) for a status line, without pulling in a date-time crate.
fn short_time(epoch: f64) -> String {
    let seconds = epoch.floor() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&seconds, &mut tm).is_null() };
    if !ok {
        return String::new();
    }
    let mut buffer = [0 as libc::c_char; 16];
    let written =
        unsafe { libc::strftime(buffer.as_mut_ptr(), buffer.len(), c"%H:%M".as_ptr(), &tm) };
    if written == 0 {
        return String::new();
    }
    let bytes: Vec<u8> = buffer[..written].iter().map(|byte| *byte as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[allow(dead_code)]
fn _assert_info_send(_: HIDDeviceInfo) {}
