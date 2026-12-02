//! Vendor frame codecs.
//!
//! Each module decodes one receiver protocol into a [`BatteryReading`]. They are pure: a
//! caller hands them the bytes a device returned and they answer `Some`/`None`, so the
//! entire table can be exercised from recorded fixtures without hardware.

pub mod standard;

pub use crate::reading::BatteryReading;
