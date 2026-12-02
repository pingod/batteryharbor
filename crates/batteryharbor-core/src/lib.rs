//! Platform-neutral core for BatteryHarbor.
//!
//! Everything here is pure Rust with no operating-system dependencies: the vendor frame
//! codecs, the compiled device table, the receiver-profile decision, and the policy maths
//! that the Linux backends feed. Keeping this crate OS-free is what lets the whole table be
//! tested against recorded frames on any machine.

pub mod hid;
pub mod protocols;
pub mod reading;
pub mod receiver_table;
pub mod registry;
