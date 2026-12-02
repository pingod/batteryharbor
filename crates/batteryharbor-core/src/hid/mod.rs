//! Report-descriptor arithmetic. This is the only place that interprets raw HID item bytes,
//! so matching, battery-element extraction and support reports all agree.

pub mod descriptor;

pub use descriptor::{
    FeatureItem, feature_items, has_vendor_collection, matches_report_shape, numbered_reports,
    primary_usage, report_bits, report_length,
};
