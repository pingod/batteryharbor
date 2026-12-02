//! One module per subcommand family; `main` only parses arguments and maps errors to exit codes.

pub mod apple;
pub mod ble;
pub mod config;
pub mod display;
pub mod doctor;
pub mod hid;
pub mod notify;
pub mod probe;
pub mod read;
pub mod setup;
pub mod support;
pub mod version;
