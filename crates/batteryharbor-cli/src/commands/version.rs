//! `batteryharbor version`.

use serde_json::json;

use crate::error::CliResult;
use crate::output::{VERSION, os_description, print_json};

pub fn run(as_json: bool) -> CliResult {
    if as_json {
        print_json(&json!({
            "version": VERSION,
            "os": os_description(),
            "engine": "2.4 GHz receiver engine",
        }))?;
    } else {
        println!("batteryharbor {VERSION}（{}）", os_description());
    }
    Ok(())
}
