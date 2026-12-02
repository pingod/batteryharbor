//! The 2.4 GHz receiver engine and its replay seams.
//!
//! The engine is platform-neutral: it discovers receivers through [`seam::ReceiverSource`],
//! talks to them through [`batteryharbor_core::channel::ReceiverChannel`], and reports
//! through [`seam::ReceiverPowerSourceSink`]. The CLI supplies a live sysfs source and the
//! replay tests supply scripted endpoints, so the scheduler is exercised without hardware.

pub mod engine;
pub mod seam;

pub use engine::{
    BatteryEngine, ENUMERATE_INTERVAL, ERROR_GRACE, PASS_BUDGET, SupportReading, TICK_INTERVAL,
    WirelessRow,
};
pub use seam::{
    InputAccess, JsonPreferenceValues, MemoryPreferenceValues, NoopSink, PreferenceValues,
    ReceiverClock, ReceiverEndpoint, ReceiverPowerSourceSink, ReceiverPreferences, ReceiverSource,
    keys,
};
