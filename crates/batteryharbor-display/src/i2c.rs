//! The `/dev/i2c-*` transport for DDC/CI.
//!
//! One exchange is: write the MCCS request to address 0x37, wait for the monitor, then read
//! the 11-byte reply back from 0x37. Both halves go through `I2C_RDWR`; a plain `write()`
//! cannot express "send then read" as one transaction, and splitting it across two ioctls
//! without the inter-message delay makes real monitors drop the answer.
//!
//! Every attempt writes twice: slow panels swallow the first OUT report (the same reason
//! ddcutil repeats its write cycles), so a single write is not evidence the monitor was asked.

use std::os::unix::io::RawFd;
use std::time::{Duration, Instant};

use batteryharbor_core::ddc::{self, ParsedReply, Reply, RequestChecksum, SOURCE};

/// The kernel's `i2c_msg` (`include/uapi/linux/i2c.h`). libc does not export it, and it is
/// fixed ABI, so it is declared here exactly as the header does.
#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

/// The kernel's `i2c_rdwr_ioctl_data`.
#[repr(C)]
struct I2cRdwrData {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

/// `I2C_RDWR` from the same header: `_IOWR(0x07, 0x07, struct i2c_rdwr_ioctl_data)`.
const I2C_RDWR: libc::c_ulong = 0x0707;
/// `I2C_M_RD`: the message reads from the device.
const I2C_M_RD: u16 = 0x0001;

/// The minimum spacing between two operations on the same bus, as MCCS asks.
const OPERATION_GAP: Duration = Duration::from_millis(50);
/// How long the monitor is given to answer before the reply is read.
const REPLY_DELAY: Duration = Duration::from_millis(50);
/// Backoff between read attempts; slow panels drop the first several.
const ATTEMPT_BACKOFF: [Duration; 4] = [
    Duration::from_millis(20),
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
];
const MAX_ATTEMPTS: usize = 5;

#[derive(Debug)]
pub enum I2cError {
    /// `open` was refused: the user is not in the `i2c` group and no udev rule granted it.
    NotPermitted,
    /// The ioctl failed; the errno string is kept for the report.
    Io(String),
}

impl I2cError {
    pub fn is_permission(&self) -> bool {
        matches!(self, Self::NotPermitted)
    }
}

impl std::fmt::Display for I2cError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPermitted => formatter.write_str("not-permitted"),
            Self::Io(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for I2cError {}

/// One open i2c adapter. Reads and writes are serialised by `&mut self`, so one channel is
/// one monitor and no two threads ever share a bus by accident.
pub struct I2cChannel {
    fd: RawFd,
    path: String,
    last_operation: Option<Instant>,
}

impl I2cChannel {
    /// Opens the adapter read-write. `EACCES`/`EPERM` become [`I2cError::NotPermitted`], which
    /// the CLI turns into exit code 3 and the udev remedy.
    pub fn open(path: &str) -> Result<Self, I2cError> {
        let c_path = std::ffi::CString::new(path).map_err(|_| I2cError::Io("bad path".into()))?;
        // SAFETY: the path is a valid NUL-terminated string and the flags are the documented
        // open(2) ones. The returned descriptor is owned by this struct.
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if fd < 0 {
            let error = std::io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::EACCES) | Some(libc::EPERM) => Err(I2cError::NotPermitted),
                _ => Err(I2cError::Io(format!("{path}: {error}"))),
            };
        }
        Ok(Self {
            fd,
            path: path.to_string(),
            last_operation: None,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// Reads one VCP code with the graded parser. A `checksumWaived` reading is only trusted
    /// when an immediate repeat returns the same value: without a working checksum, two
    /// agreeing reads are the only evidence the value is not noise.
    pub fn read(&mut self, code: u8) -> Option<ParsedReply> {
        let packet = ddc::request(code, None, RequestChecksum::Standard);
        let mut waived = None;
        for attempt in 0..MAX_ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(ATTEMPT_BACKOFF[(attempt - 1).min(ATTEMPT_BACKOFF.len() - 1)]);
            }
            // The first OUT is frequently swallowed; a second one makes the monitor answer.
            let _ = self.send(&packet);
            let Some(bytes) = self.receive() else {
                continue;
            };
            let Some(parsed) = ddc::parse(Some(&bytes), code) else {
                continue;
            };
            if parsed.is_trusted() {
                return Some(parsed);
            }
            if waived == Some(parsed.reply) {
                return Some(parsed);
            }
            waived = Some(parsed.reply);
        }
        None
    }

    /// A plain read of a VCP code, for callers that do not need the strictness tier.
    pub fn read_reply(&mut self, code: u8) -> Option<Reply> {
        self.read(code).map(|parsed| parsed.reply)
    }

    /// Sets a VCP value and confirms it by reading back. `false` when the write or the
    /// confirmation failed; a caller must never report success it did not observe.
    pub fn write(&mut self, code: u8, value: u16, before: Reply) -> bool {
        let packet = ddc::request(code, Some(value), RequestChecksum::Standard);
        let sent = self.send(&packet) || self.send(&packet);
        if !sent {
            return false;
        }
        if ddc::confirms(self.read_reply(code), value, before) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
        ddc::confirms(self.read_reply(code), value, before)
    }

    fn gap(&mut self) {
        if let Some(last) = self.last_operation {
            let elapsed = last.elapsed();
            if elapsed < OPERATION_GAP {
                std::thread::sleep(OPERATION_GAP - elapsed);
            }
        }
        self.last_operation = Some(Instant::now());
    }

    fn send(&mut self, packet: &[u8]) -> bool {
        self.gap();
        let mut message = I2cMsg {
            addr: ddc::DESTINATION,
            flags: 0,
            len: packet.len() as u16,
            buf: packet.as_ptr() as *mut u8,
        };
        let mut transaction = I2cRdwrData {
            msgs: &mut message,
            nmsgs: 1,
        };
        // SAFETY: the message points at `packet` for the duration of the call, which is
        // exactly what I2C_RDWR expects.
        let result = unsafe { libc::ioctl(self.fd, I2C_RDWR, &mut transaction) };
        result >= 0
    }

    fn receive(&mut self) -> Option<Vec<u8>> {
        self.gap();
        std::thread::sleep(REPLY_DELAY);
        let mut buffer = [0u8; 11];
        let mut message = I2cMsg {
            addr: ddc::DESTINATION,
            flags: I2C_M_RD,
            len: buffer.len() as u16,
            buf: buffer.as_mut_ptr(),
        };
        let mut transaction = I2cRdwrData {
            msgs: &mut message,
            nmsgs: 1,
        };
        // SAFETY: the message points at `buffer` for the duration of the call.
        let result = unsafe { libc::ioctl(self.fd, I2C_RDWR, &mut transaction) };
        (result >= 0).then_some(buffer.to_vec())
    }
}

impl Drop for I2cChannel {
    fn drop(&mut self) {
        // SAFETY: the descriptor was opened by `open` and is closed exactly once here.
        unsafe {
            libc::close(self.fd);
        }
    }
}

/// The source address a monitor expects in a request. Exposed so a diagnostic can show it.
pub const fn source_address() -> u8 {
    SOURCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_missing_node_is_an_io_error_not_a_panic() {
        let error = match I2cChannel::open("/dev/does-not-exist-i2c") {
            Ok(_) => panic!("a missing node must not open"),
            Err(error) => error,
        };
        assert!(matches!(error, I2cError::Io(_)));
        assert!(!error.is_permission());
    }

    #[test]
    fn the_source_address_is_the_mccs_one() {
        assert_eq!(source_address(), 0x51);
    }
}
