//! Platform-neutral core for BatteryHarbor.
//!
//! Everything here is pure Rust with no operating-system dependencies: the vendor frame
//! codecs, the compiled device table, the receiver-profile decision, and the policy maths
//! that the Linux backends feed. Keeping this crate OS-free is what lets the whole table be
//! tested against recorded frames on any machine.

pub mod budget;
pub mod channel;
pub mod ddc;
pub mod deletion;
pub mod discharge;
pub mod hid;
pub mod identity;
pub mod policy;
pub mod protocols;
pub mod reading;
pub mod receiver_table;
pub mod registry;
pub mod reminder;
pub mod support;
pub mod time_status;
pub mod update;
pub mod wireless;
