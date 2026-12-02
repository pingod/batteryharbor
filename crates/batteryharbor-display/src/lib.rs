//! Linux external-display access: DRM connector discovery, EDID identity, and DDC/CI over
//! `/dev/i2c-*`.
//!
//! macOS reached monitors through the private `IOAVService` IOKit SPI, which has no Linux
//! equivalent. The kernel's i2c-dev interface speaks the same MCCS wire protocol, so the
//! codec in [`batteryharbor_core::ddc`] is reused unchanged; only the transport is new.
//!
//! Discovery walks `/sys/class/drm/card*-*`: a connected connector has a non-empty `edid`
//! and often a `ddc` symlink to the i2c adapter that reaches the monitor. The `ddc` symlink is
//! the reliable route; NVIDIA's proprietary driver does not create one, so
//! [`probe::detect_with_ddcutil`] falls back to asking `ddcutil` which bus each connector uses.
//! `libddcutil` itself is GPL-2.0 and is never linked — the binary is only ever run.

pub mod display;
pub mod i2c;
pub mod probe;

pub use display::{Display, DisplayRow, Scan, SysfsRoot, read_displays, scan};
pub use i2c::{I2cChannel, I2cError};
pub use probe::{ddcutil_available, detect_with_ddcutil};
