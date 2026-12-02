//! Report-descriptor arithmetic. This is the only place that interprets raw HID item bytes,
//! so matching, battery-element extraction and support reports all agree.

pub mod descriptor;

pub use descriptor::{has_vendor_collection, matches_report_shape, primary_usage};
