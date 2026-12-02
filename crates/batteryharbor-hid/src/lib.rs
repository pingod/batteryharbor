//! Linux hardware access: sysfs enumeration of hidraw nodes and a hidraw transport.
//!
//! This crate is the only place that knows about `/sys`, `/dev/hidraw*` and `ioctl`. It hands
//! the engine a [`batteryharbor_core::channel::ReceiverChannel`] and the same
//! [`batteryharbor_core::receiver_table::HIDDeviceInfo`] the device table matches on, so the
//! engine and its replay tests stay free of OS calls.

pub mod doctor;
pub mod hidraw;
pub mod sysfs;

pub use hidraw::HidrawChannel;
pub use sysfs::{SysfsRoot, enumerate};
