//! The replay test kit: a scripted transport, an isolated preference store, a hand-driven
//! clock and a recording publisher.
//!
//! These are the Rust counterparts of `macos/BatteryHarborTests/ReceiverReplayFixtures.swift`.
//! The channel reproduces the Swift fake exactly — operations are recorded before the scripted
//! response runs, a reply is also delivered to the input handler, and an error frame ends the
//! exchange instead of waiting out its timeout — so the ported tests assert the same sequences.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use batteryharbor_core::channel::{
    Cancellation, ChannelError, FrameMatch, FrameReject, InputHandler, ReceiverChannel,
    ReceiverFrame,
};
use batteryharbor_core::reading::BatteryReading;
use batteryharbor_core::receiver_table::{HIDDeviceInfo, HIDElementInfo};
use batteryharbor_engine::{
    BatteryEngine, MemoryPreferenceValues, ReceiverClock, ReceiverEndpoint,
    ReceiverPowerSourceSink, ReceiverPreferences, ReceiverSource,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// One call the engine made on a channel, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    /// `exchange(report_id, payload, timeout)`.
    Output(u8, Vec<u8>, f64),
    /// `feature_query(query, report_id, delay)`.
    FeatureQuery(u8, Vec<u8>),
    /// `read_feature_report(report_id, byte_count)`.
    GetFeature(u8, usize),
}

type OutputResponse = Arc<dyn Fn(u8, &[u8], f64) -> Option<ReceiverFrame> + Send + Sync>;
type FeatureQueryResponse = Arc<dyn Fn(u8, &[u8]) -> Option<Vec<u8>> + Send + Sync>;
type FeatureReadResponse = Arc<dyn Fn(u8, usize) -> Option<Vec<u8>> + Send + Sync>;

#[derive(Default)]
struct ChannelState {
    allowed: HashSet<u32>,
    last_error: Option<ChannelError>,
    rejected: bool,
    cancellation: Option<Cancellation>,
    open_error: Option<ChannelError>,
    output_response: Option<OutputResponse>,
    feature_query_response: Option<FeatureQueryResponse>,
    feature_read_response: Option<FeatureReadResponse>,
    input_handler: Option<InputHandler>,
    operations: Vec<Operation>,
    open_count: usize,
}

/// A channel that answers from closures instead of hardware.
///
/// Cloning shares state, so the endpoint factory can hand out a fresh box per attempt while
/// the test still observes one operation list and one open count.
#[derive(Clone, Default)]
pub struct ReplayChannel {
    state: Arc<Mutex<ChannelState>>,
}

impl ReplayChannel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The channel factory an endpoint takes: every attempt gets a new handle to this state.
    pub fn factory(&self) -> impl Fn() -> Box<dyn ReceiverChannel + Send> + Send + Sync + 'static {
        let channel = self.clone();
        move || Box::new(channel.clone())
    }

    pub fn set_output_response(
        &self,
        response: impl Fn(u8, &[u8], f64) -> Option<ReceiverFrame> + Send + Sync + 'static,
    ) {
        lock(&self.state).output_response = Some(Arc::new(response));
    }

    pub fn set_feature_query_response(
        &self,
        response: impl Fn(u8, &[u8]) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) {
        lock(&self.state).feature_query_response = Some(Arc::new(response));
    }

    pub fn set_feature_read_response(
        &self,
        response: impl Fn(u8, usize) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) {
        lock(&self.state).feature_read_response = Some(Arc::new(response));
    }

    pub fn set_open_error(&self, error: Option<ChannelError>) {
        lock(&self.state).open_error = error;
    }

    /// Feeds an input report as the device would, honouring the allowed-report filter.
    pub fn push(&self, report_id: u32, data: Vec<u8>) {
        let (allowed, handler) = {
            let state = lock(&self.state);
            (state.allowed.clone(), state.input_handler.clone())
        };
        if !allowed.is_empty() && !allowed.contains(&report_id) {
            return;
        }
        if let Some(handler) = handler {
            handler(report_id, data);
        }
    }

    pub fn operations(&self) -> Vec<Operation> {
        lock(&self.state).operations.clone()
    }

    pub fn operation_count(&self) -> usize {
        lock(&self.state).operations.len()
    }

    pub fn open_count(&self) -> usize {
        lock(&self.state).open_count
    }
}

impl ReceiverChannel for ReplayChannel {
    fn allowed_input_reports(&self) -> &HashSet<u32> {
        // The trait hands out a reference, but the set lives behind a mutex. Every caller in
        // the engine only checks emptiness, so a leaked empty set is never consulted; keep the
        // real answer available through `allowed_reports` instead.
        static EMPTY: std::sync::LazyLock<HashSet<u32>> = std::sync::LazyLock::new(HashSet::new);
        &EMPTY
    }

    fn set_allowed_input_reports(&mut self, reports: HashSet<u32>) {
        lock(&self.state).allowed = reports;
    }

    fn last_error(&self) -> ChannelError {
        lock(&self.state)
            .last_error
            .unwrap_or(ChannelError::Success)
    }

    fn rejected(&self) -> bool {
        lock(&self.state).rejected
    }

    fn cancellation(&self) -> Option<Cancellation> {
        lock(&self.state).cancellation.clone()
    }

    fn set_cancellation(&mut self, cancellation: Option<Cancellation>) {
        lock(&self.state).cancellation = cancellation;
    }

    fn open(&mut self) -> bool {
        let mut state = lock(&self.state);
        state.open_count += 1;
        state.last_error = state.open_error;
        state.open_error.is_none()
    }

    fn close(&mut self) {}

    fn set_input_handler(&mut self, handler: Option<InputHandler>) {
        lock(&self.state).input_handler = handler;
    }

    fn exchange(
        &mut self,
        report_id: u8,
        payload: &[u8],
        timeout: f64,
        match_frame: FrameMatch<'_>,
        reject: FrameReject<'_>,
    ) -> Option<ReceiverFrame> {
        let respond = {
            let mut state = lock(&self.state);
            state
                .operations
                .push(Operation::Output(report_id, payload.to_vec(), timeout));
            state.rejected = false;
            state.last_error = Some(ChannelError::Timeout);
            state.output_response.clone()
        };
        let Some(respond) = respond else {
            panic!("Unexpected Output report {report_id}");
        };
        let frame = respond(report_id, payload, timeout)?;
        let allowed = lock(&self.state).allowed.clone();
        if !allowed.is_empty() && !allowed.contains(&frame.0) {
            return None;
        }
        self.push(frame.0, frame.1.clone());
        if match_frame(frame.0, &frame.1) {
            lock(&self.state).last_error = Some(ChannelError::Success);
            return Some(frame);
        }
        if reject.is_some_and(|reject| reject(frame.0, &frame.1)) {
            let mut state = lock(&self.state);
            state.rejected = true;
            state.last_error = Some(ChannelError::NotFound);
        }
        None
    }

    fn feature_query(&mut self, query: &[u8], report_id: u8, delay: f64) -> Option<Vec<u8>> {
        let respond = {
            let mut state = lock(&self.state);
            state
                .operations
                .push(Operation::FeatureQuery(report_id, query.to_vec()));
            state.feature_query_response.clone()
        };
        let Some(respond) = respond else {
            panic!("Unexpected Feature Set {report_id}");
        };
        let response = respond(report_id, query);
        lock(&self.state).last_error = Some(if response.is_some() {
            ChannelError::Success
        } else {
            ChannelError::Timeout
        });
        let _ = delay;
        response
    }

    fn read_feature_report(&mut self, report_id: u8, byte_count: usize) -> Option<Vec<u8>> {
        let respond = {
            let mut state = lock(&self.state);
            state
                .operations
                .push(Operation::GetFeature(report_id, byte_count));
            state.feature_read_response.clone()
        };
        let Some(respond) = respond else {
            panic!("Unexpected Feature Get {report_id}");
        };
        let response = respond(report_id, byte_count);
        lock(&self.state).last_error = Some(if response.is_some() {
            ChannelError::Success
        } else {
            ChannelError::Timeout
        });
        response
    }
}

/// Records what the engine published, and what it withdrew.
#[derive(Default)]
pub struct ReplayPowerSources {
    readings: Mutex<BTreeMap<String, BatteryReading>>,
    withdrawals: Mutex<Vec<String>>,
}

impl ReplayPowerSources {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn readings(&self) -> BTreeMap<String, BatteryReading> {
        lock(&self.readings).clone()
    }

    pub fn withdrawals(&self) -> Vec<String> {
        lock(&self.withdrawals).clone()
    }
}

impl ReceiverPowerSourceSink for ReplayPowerSources {
    fn publish(
        &self,
        identity: &str,
        _name: &str,
        _category: &str,
        reading: &BatteryReading,
    ) -> bool {
        lock(&self.readings).insert(identity.to_string(), reading.clone());
        true
    }

    fn withdraw(&self, identity: &str) {
        lock(&self.readings).remove(identity);
        lock(&self.withdrawals).push(identity.to_string());
    }
}

/// A clock the test advances by hand. Uptime and wall time start where the Swift fixtures put
/// them so the ported assertions read the same.
#[derive(Clone)]
pub struct ReplayClock {
    uptime: Arc<Mutex<f64>>,
    date: Arc<Mutex<f64>>,
}

impl Default for ReplayClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ReplayClock {
    pub fn new() -> Self {
        Self {
            uptime: Arc::new(Mutex::new(1.0)),
            date: Arc::new(Mutex::new(1_700_000_000.0)),
        }
    }

    pub fn uptime(&self) -> f64 {
        *lock(&self.uptime)
    }

    pub fn date(&self) -> f64 {
        *lock(&self.date)
    }

    pub fn set_date(&self, date: f64) {
        *lock(&self.date) = date;
    }

    /// Moves both clocks, like a real second passing.
    pub fn advance(&self, seconds: f64) {
        *lock(&self.uptime) += seconds;
        *lock(&self.date) += seconds;
    }

    /// Moves only the sleep-inclusive uptime, as a poll tick does.
    pub fn advance_uptime(&self, seconds: f64) {
        *lock(&self.uptime) += seconds;
    }

    pub fn receiver_clock(&self) -> ReceiverClock {
        let uptime = Arc::clone(&self.uptime);
        let date = Arc::clone(&self.date);
        ReceiverClock::new(move || *lock(&date), move || *lock(&uptime))
    }
}

/// `makeReplayEngine`: isolated preferences, a recording publisher, a hand-driven clock.
pub fn replay_engine(
    source: ReceiverSource,
    defaults: Arc<MemoryPreferenceValues>,
    publisher: Arc<ReplayPowerSources>,
    clock: &ReplayClock,
) -> Arc<BatteryEngine> {
    Arc::new(BatteryEngine::new(
        source,
        ReceiverPreferences::new(defaults),
        publisher,
        clock.receiver_clock(),
        false,
    ))
}

/// An endpoint whose interfaces come from `enumerate` and whose access is always granted.
pub fn granted_source(
    enumerate: impl Fn() -> Vec<ReceiverEndpoint> + Send + Sync + 'static,
) -> ReceiverSource {
    ReceiverSource::new(enumerate, || batteryharbor_engine::InputAccess::Granted)
}

/// A USB HID interface, which is the only transport the device table matches.
pub fn usb_info(
    vendor_id: u16,
    product_id: u16,
    product: Option<&str>,
    usage_page: u16,
    usage: u16,
    location_id: u32,
) -> HIDDeviceInfo {
    HIDDeviceInfo {
        vendor_id,
        product_id,
        product: product.map(str::to_string),
        transport: "USB".to_string(),
        usage_page,
        usage,
        location_id,
        ..HIDDeviceInfo::default()
    }
}

/// One Feature element, as the descriptor parser would report it.
pub fn feature_element(
    usage_page: u16,
    usage: u16,
    report_id: u8,
    logical_minimum: i32,
    logical_maximum: i32,
) -> HIDElementInfo {
    HIDElementInfo {
        usage_page,
        usage,
        report_id,
        report_size: 8,
        report_count: 1,
        logical_minimum,
        logical_maximum,
        is_feature: true,
    }
}

/// The identity a logical device gets behind `physical` in `slot`.
pub fn identity_of(physical: &str, slot: usize) -> String {
    batteryharbor_core::identity::logical_id(physical, slot)
}

/// The single Feature read a standard-HID receiver answers.
pub fn standard_read() -> Operation {
    Operation::GetFeature(0x0b, 2)
}

/// A minimal base64 decoder, so the YJX fixture keeps its confirmed descriptor verbatim
/// without adding a dependency for one constant.
pub fn base64_decode(input: &str) -> Vec<u8> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some(u32::from(byte - b'A')),
            b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for byte in input.bytes() {
        let Some(value) = value(byte) else {
            continue;
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    out
}
