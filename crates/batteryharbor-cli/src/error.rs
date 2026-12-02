//! The CLI contract: one error type, six exit codes.
//!
//! `0` success, `1` runtime error, `2` usage, `3` permission, `4` not found, `5` timeout.
//! Every subcommand returns [`CliResult`]; `main` prints the message to stderr and exits with
//! the code, so no command has to call `process::exit` itself.

use std::fmt;

/// `Success` is never built as an error: `main` returns it for `Ok(())`. `Timeout` is reserved
/// for a command whose own wait expires; no command treats an honest "no reading" as one, so
/// today nothing constructs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ExitCode {
    Success = 0,
    Failure = 1,
    Usage = 2,
    Permission = 3,
    NotFound = 4,
    Timeout = 5,
}

impl ExitCode {
    pub fn code(self) -> i32 {
        self as i32
    }
}

#[derive(Debug)]
pub struct CliError {
    pub code: ExitCode,
    pub message: String,
}

impl CliError {
    pub fn new(code: ExitCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn failure(message: impl Into<String>) -> Self {
        Self::new(ExitCode::Failure, message)
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ExitCode::Usage, message)
    }

    pub fn permission(message: impl Into<String>) -> Self {
        Self::new(ExitCode::Permission, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ExitCode::NotFound, message)
    }

    /// An exit code with nothing left to say: the command already printed its own report.
    pub fn silent(code: ExitCode) -> Self {
        Self::new(code, "")
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

pub type CliResult<T = ()> = Result<T, CliError>;
