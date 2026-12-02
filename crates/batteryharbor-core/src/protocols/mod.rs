//! Vendor frame codecs.
//!
//! Each module decodes one receiver protocol into a [`BatteryReading`]. They are pure: a
//! caller hands them the bytes a device returned and they answer `Some`/`None`, so the
//! entire table can be exercised from recorded fixtures without hardware.

pub mod asus;
pub mod atk;
pub mod aula;
pub mod compx;
pub mod endgame;
pub mod glorious;
pub mod keychron;
pub mod logitech;
pub mod mchose;
pub mod nordic;
pub mod pmo;
pub mod qhw;
pub mod razer;
pub mod standard;
pub mod steelseries;
pub mod vaxee;
pub mod yjx;

pub use crate::reading::BatteryReading;
