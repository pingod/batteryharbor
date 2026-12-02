//! The hidraw transport: one `ReceiverChannel` per open `/dev/hidrawN`.
//!
//! Everything here is synchronous, like the Swift `HIDChannel`: `exchange` writes an output
//! report and then waits in slices for a matching input report. A dedicated read thread turns
//! the non-blocking fd into a queue, so a cancellation predicate (shutdown, or the query
//! budget) can end a wait without sitting out the timeout.
//!
//! Three kernel details shape the code. hidraw prefixes every transfer with the report ID
//! byte, including report 0, and refuses transfers shorter than two bytes. Input reports
//! therefore arrive as `[id, payload…]` and are normalised back to the `(reportID, payload)`
//! pair IOKit used to deliver, which is what the protocol decoders were written against.
//! Feature reports travel as class control transfers with a fixed 5 s kernel timeout, so the
//! wait for one is not cancellable; only input waits are.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use batteryharbor_core::channel::{
    Cancellation, ChannelError, FrameMatch, FrameReject, InputHandler, ReceiverChannel,
    ReceiverFrame,
};
use batteryharbor_core::hid::descriptor;

use crate::sysfs::HidDevice;

/// The kernel's per-open input queue holds 64 reports; keep the same bound here so a stuck
/// consumer cannot grow memory without limit.
const BACKLOG_LIMIT: usize = 64;
/// One wait slice, matching the Swift channel's 20 ms run-loop slice.
const SLICE: Duration = Duration::from_millis(20);
/// `HID_MAX_DESCRIPTOR_SIZE`.
const MAX_DESCRIPTOR: usize = 4096;
/// The largest report either transfer type can carry.
const MAX_REPORT: usize = 1024;

/// A variable-length hidraw ioctl number, `_IOC(_IOC_READ|_IOC_WRITE, ty, nr, len)`.
///
/// libc's helpers take the size from a Rust type, and the length is only known at runtime.
/// The size field is contiguous, so its step per byte is `_IOWR::<[u8;2]> - _IOWR::<[u8;1]>`;
/// deriving it that way keeps the layout correct on every Linux architecture rather than
/// hard-coding the x86_64 one.
fn variable_ioctl(ty: u32, nr: u32, length: usize) -> libc::Ioctl {
    let one = i128::from(libc::_IOWR::<[u8; 1]>(ty, nr));
    let step = i128::from(libc::_IOWR::<[u8; 2]>(ty, nr)) - one;
    (one + (length as i128 - 1) * step) as libc::Ioctl
}

fn get_feature_ioctl(length: usize) -> libc::Ioctl {
    variable_ioctl(b'H' as u32, 0x07, length)
}

fn set_feature_ioctl(length: usize) -> libc::Ioctl {
    variable_ioctl(b'H' as u32, 0x06, length)
}

/// An open hidraw node. Shared between the caller's thread (writes, feature ioctls) and the
/// read thread; both are non-blocking.
struct Node {
    fd: OwnedFd,
}

impl Node {
    fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)?;
        Ok(Self {
            fd: OwnedFd::from(file),
        })
    }

    fn raw(&self) -> libc::c_int {
        self.fd.as_raw_fd()
    }

    fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        loop {
            // SAFETY: `bytes` is valid for `bytes.len()` bytes for the duration of the call.
            let written = unsafe { libc::write(self.raw(), bytes.as_ptr().cast(), bytes.len()) };
            if written >= 0 {
                return Ok(written as usize);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EINTR) {
                return Err(error);
            }
        }
    }

    /// One input report, report ID first.
    fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            // SAFETY: `buffer` is valid for `buffer.len()` bytes for the duration of the call.
            let read = unsafe { libc::read(self.raw(), buffer.as_mut_ptr().cast(), buffer.len()) };
            if read >= 0 {
                return Ok(read as usize);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EINTR) {
                return Err(error);
            }
        }
    }

    fn ioctl(&self, request: libc::Ioctl, buffer: &mut [u8]) -> io::Result<usize> {
        // SAFETY: `buffer` is valid for `buffer.len()` bytes; every hidraw ioctl with a
        // length reads or writes exactly that many.
        let result = unsafe { libc::ioctl(self.raw(), request, buffer.as_mut_ptr()) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(result as usize)
    }

    fn wait_readable(&self, timeout: Duration) -> io::Result<bool> {
        let mut pollfd = libc::pollfd {
            fd: self.raw(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid `pollfd` is passed with a count of one.
        let result = unsafe {
            libc::poll(
                &mut pollfd,
                1,
                timeout.as_millis().min(i32::MAX as u128) as libc::c_int,
            )
        };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EINTR) {
                return Ok(false);
            }
            return Err(error);
        }
        if result == 0 {
            return Ok(false);
        }
        if pollfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return Err(io::Error::from_raw_os_error(libc::ENODEV));
        }
        Ok(pollfd.revents & libc::POLLIN != 0)
    }
}

struct Shared {
    allowed: HashSet<u32>,
    last_error: ChannelError,
    rejected: bool,
    cancellation: Option<Cancellation>,
    handler: Option<InputHandler>,
}

/// One open hidraw interface.
pub struct HidrawChannel {
    path: PathBuf,
    numbered_reports: bool,
    /// The trait exposes this by reference, and the read thread needs to see updates, so the
    /// caller's copy is the authority and `Shared::allowed` mirrors it.
    allowed: HashSet<u32>,
    /// Declared byte length of each Feature report, keyed by report ID, from the descriptor.
    /// Used only to retry an `EINVAL` at the length the device actually declares.
    feature_lengths: Vec<(u8, usize)>,
    node: Option<Arc<Node>>,
    shared: Arc<Mutex<Shared>>,
    frames: Arc<Mutex<Vec<ReceiverFrame>>>,
    stopping: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl HidrawChannel {
    /// A channel for one interface. Opening happens in [`ReceiverChannel::open`], so a node
    /// that cannot be opened is reported rather than silently skipped.
    pub fn from_device(device: &HidDevice) -> Self {
        let descriptor = &device.info.report_descriptor;
        let mut feature_lengths: Vec<(u8, usize)> = Vec::new();
        for report_id in 0..=u8::MAX {
            if let Some(length) = descriptor::report_length(descriptor, report_id, 11) {
                feature_lengths.push((report_id, length));
            }
        }
        Self {
            path: device.node.clone(),
            numbered_reports: device.numbered_reports(),
            allowed: HashSet::new(),
            feature_lengths,
            node: None,
            shared: Arc::new(Mutex::new(Shared {
                allowed: HashSet::new(),
                last_error: ChannelError::Success,
                rejected: false,
                cancellation: None,
                handler: None,
            })),
            frames: Arc::new(Mutex::new(Vec::new())),
            stopping: Arc::new(AtomicBool::new(false)),
            reader: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn set_error(&self, error: ChannelError) {
        self.shared.lock().unwrap().last_error = error;
    }

    fn cancelled(&self) -> bool {
        let predicate = self.shared.lock().unwrap().cancellation.clone();
        predicate.is_some_and(|predicate| predicate())
    }

    fn error_for(&self, error: &io::Error) -> ChannelError {
        match error.raw_os_error() {
            Some(errno) => ChannelError::from_errno(errno),
            None => ChannelError::Io(0),
        }
    }

    /// `[report ID, payload…]`, the only form hidraw accepts.
    fn packet(&self, report_id: u8, payload: &[u8]) -> Vec<u8> {
        let mut packet = Vec::with_capacity(payload.len() + 1);
        packet.push(report_id);
        packet.extend_from_slice(payload);
        packet
    }

    fn take_frames(&self) -> Vec<ReceiverFrame> {
        std::mem::take(&mut *self.frames.lock().unwrap())
    }

    fn start_reader(&mut self, node: Arc<Node>) {
        let shared = self.shared.clone();
        let frames = self.frames.clone();
        let stopping = self.stopping.clone();
        let numbered_reports = self.numbered_reports;
        self.stopping.store(false, Ordering::SeqCst);
        self.reader = Some(std::thread::spawn(move || {
            let mut buffer = vec![0u8; MAX_REPORT + 1];
            while !stopping.load(Ordering::SeqCst) {
                match node.wait_readable(SLICE) {
                    Ok(false) => continue,
                    Ok(true) => {}
                    Err(_) => break,
                }
                let length = match node.read(&mut buffer) {
                    Ok(0) => continue,
                    Ok(length) => length.min(buffer.len()),
                    Err(error) => match error.raw_os_error() {
                        Some(libc::EAGAIN) | Some(libc::EINTR) => continue,
                        // The interface went away: stop quietly and let the next open
                        // report it.
                        _ => break,
                    },
                };
                let (report_id, payload) = if numbered_reports && length > 0 {
                    (u32::from(buffer[0]), buffer[1..length].to_vec())
                } else {
                    (0, buffer[..length].to_vec())
                };
                deliver(&shared, &frames, (report_id, payload));
            }
        }));
    }
}

/// Records one input report, exactly as the IOKit callback did: filter, log when asked,
/// notify the handler, then queue it for a pending exchange.
fn deliver(shared: &Mutex<Shared>, frames: &Mutex<Vec<ReceiverFrame>>, frame: ReceiverFrame) {
    let (handler, accepted) = {
        let shared = shared.lock().unwrap();
        (
            shared.handler.clone(),
            shared.allowed.is_empty() || shared.allowed.contains(&frame.0),
        )
    };
    if !accepted {
        return;
    }
    if raw_logging() {
        eprintln!(
            "frame id={:02x} len={} {}",
            frame.0,
            frame.1.len(),
            frame
                .1
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    if let Some(handler) = handler {
        handler(frame.0, frame.1.clone());
    }
    let mut frames = frames.lock().unwrap();
    if frames.len() < BACKLOG_LIMIT {
        frames.push(frame);
    }
}

/// Raw frame logging is opt-in and stays on stderr, as on macOS.
fn raw_logging() -> bool {
    std::env::var_os("BATTERYHARBOR_DEBUG_FRAMES").is_some()
}

impl ReceiverChannel for HidrawChannel {
    fn allowed_input_reports(&self) -> &HashSet<u32> {
        &self.allowed
    }

    fn set_allowed_input_reports(&mut self, reports: HashSet<u32>) {
        self.allowed = reports.clone();
        self.shared.lock().unwrap().allowed = reports;
    }

    fn last_error(&self) -> ChannelError {
        self.shared.lock().unwrap().last_error
    }

    fn rejected(&self) -> bool {
        self.shared.lock().unwrap().rejected
    }

    fn cancellation(&self) -> Option<Cancellation> {
        self.shared.lock().unwrap().cancellation.clone()
    }

    fn set_cancellation(&mut self, cancellation: Option<Cancellation>) {
        self.shared.lock().unwrap().cancellation = cancellation;
    }

    fn open(&mut self) -> bool {
        if self.node.is_some() {
            return true;
        }
        match Node::open(&self.path) {
            Ok(node) => {
                let node = Arc::new(node);
                self.start_reader(node.clone());
                self.node = Some(node);
                self.set_error(ChannelError::Success);
                true
            }
            Err(error) => {
                let mapped = self.error_for(&error);
                self.set_error(mapped);
                false
            }
        }
    }

    fn close(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.node = None;
        self.frames.lock().unwrap().clear();
    }

    fn set_input_handler(&mut self, handler: Option<InputHandler>) {
        self.shared.lock().unwrap().handler = handler;
    }

    fn exchange(
        &mut self,
        report_id: u8,
        payload: &[u8],
        timeout: f64,
        match_frame: FrameMatch<'_>,
        reject: FrameReject<'_>,
    ) -> Option<ReceiverFrame> {
        {
            let mut shared = self.shared.lock().unwrap();
            shared.rejected = false;
        }
        let Some(node) = self.node.clone() else {
            self.set_error(ChannelError::NotFound);
            return None;
        };
        if timeout <= 0.0 {
            self.set_error(ChannelError::BadArgument);
            return None;
        }
        if self.cancelled() {
            self.set_error(ChannelError::Aborted);
            return None;
        }

        // Drop anything already queued before the write, so a late reply to the previous
        // request cannot be mistaken for this one's.
        let _ = self.take_frames();
        let packet = self.packet(report_id, payload);
        if let Err(error) = node.write(&packet) {
            let mapped = self.error_for(&error);
            self.set_error(mapped);
            return None;
        }

        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(SLICE.min(remaining));
            if self.cancelled() {
                let _ = self.take_frames();
                self.set_error(ChannelError::Aborted);
                return None;
            }
            let frames = self.take_frames();
            if let Some(hit) = frames
                .iter()
                .find(|(id, data)| match_frame(*id, data))
                .cloned()
            {
                self.set_error(ChannelError::Success);
                return Some(hit);
            }
            if let Some(reject) = reject
                && frames.iter().any(|(id, data)| reject(*id, data))
            {
                self.shared.lock().unwrap().rejected = true;
                self.set_error(ChannelError::NotFound);
                return None;
            }
        }
        self.set_error(ChannelError::Timeout);
        None
    }

    fn feature_query(&mut self, query: &[u8], report_id: u8, delay: f64) -> Option<Vec<u8>> {
        let Some(node) = self.node.clone() else {
            self.set_error(ChannelError::NotFound);
            return None;
        };
        if query.is_empty() {
            self.set_error(ChannelError::BadArgument);
            return None;
        }
        if self.cancelled() {
            self.set_error(ChannelError::Aborted);
            return None;
        }
        let packet = self.packet(report_id, query);
        let mut write = packet.clone();
        if write.len() < 2 {
            write.push(0);
        }
        if let Err(error) = node.ioctl(set_feature_ioctl(write.len()), &mut write) {
            let mapped = self.error_for(&error);
            // The device may declare a longer Feature report than the query. Retrying at the
            // declared length is the documented remedy and changes nothing about the request.
            let declared = self.declared_feature_length(report_id);
            let retried = match (mapped, declared) {
                (ChannelError::BadArgument, Some(length)) if length > packet.len() => {
                    let mut padded = vec![0u8; length];
                    padded[..packet.len()].copy_from_slice(&packet);
                    node.ioctl(set_feature_ioctl(length), &mut padded).is_ok()
                }
                _ => false,
            };
            if !retried {
                self.set_error(mapped);
                return None;
            }
        }

        // Settle: some devices answer the next Feature read only after this delay.
        let settled = Instant::now() + Duration::from_secs_f64(delay.max(0.0));
        loop {
            if self.cancelled() {
                self.set_error(ChannelError::Aborted);
                return None;
            }
            let remaining = settled.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(SLICE.min(remaining));
        }

        self.read_feature_report(report_id, packet.len().max(2))
    }

    fn read_feature_report(&mut self, report_id: u8, byte_count: usize) -> Option<Vec<u8>> {
        let Some(node) = self.node.clone() else {
            self.set_error(ChannelError::NotFound);
            return None;
        };
        if self.cancelled() {
            self.set_error(ChannelError::Aborted);
            return None;
        }
        // hidraw refuses a transfer shorter than two bytes; a one-byte report still has to be
        // asked for as two and is truncated back below.
        let request = byte_count.clamp(2, MAX_REPORT);
        let mut buffer = vec![0u8; request];
        buffer[0] = report_id;
        match node.ioctl(get_feature_ioctl(request), &mut buffer) {
            Ok(length) => {
                let length = length.min(buffer.len());
                if length == 0 {
                    self.set_error(ChannelError::Timeout);
                    return None;
                }
                buffer.truncate(length.min(byte_count.max(1)));
                self.set_error(ChannelError::Success);
                Some(buffer)
            }
            Err(error) => {
                let mapped = self.error_for(&error);
                self.set_error(mapped);
                None
            }
        }
    }
}

impl HidrawChannel {
    fn declared_feature_length(&self, report_id: u8) -> Option<usize> {
        self.feature_lengths
            .iter()
            .find(|(id, _)| *id == report_id)
            .map(|(_, length)| *length)
    }
}

impl Drop for HidrawChannel {
    fn drop(&mut self) {
        self.close();
    }
}

/// Reads the report descriptor through `HIDIOCGRDESC`.
///
/// The sysfs copy needs no permission and is what enumeration prefers; this exists for nodes
/// whose sysfs entry is unreadable, and for tests against a real device.
pub fn read_report_descriptor(path: &Path) -> Option<Vec<u8>> {
    let node = Node::open(path).ok()?;
    let mut size: libc::c_int = 0;
    // SAFETY: the kernel writes exactly one int into `size`.
    let result = unsafe {
        libc::ioctl(
            node.raw(),
            libc::_IOR::<libc::c_int>(b'H' as u32, 0x01),
            &mut size,
        )
    };
    if result < 0 || size <= 0 {
        return None;
    }
    let size = (size as usize).min(MAX_DESCRIPTOR);
    // struct hidraw_report_descriptor { __u32 size; __u8 value[4096]; }
    let mut buffer = vec![0u8; 4 + MAX_DESCRIPTOR];
    buffer[..4].copy_from_slice(&(size as u32).to_ne_bytes());
    // SAFETY: the buffer is the full declared struct size.
    let result = unsafe {
        libc::ioctl(
            node.raw(),
            libc::_IOR::<[u8; 4 + MAX_DESCRIPTOR]>(b'H' as u32, 0x02),
            buffer.as_mut_ptr(),
        )
    };
    if result < 0 {
        return None;
    }
    let declared = u32::from_ne_bytes(buffer[..4].try_into().ok()?) as usize;
    if declared == 0 || declared > MAX_DESCRIPTOR {
        return None;
    }
    Some(buffer[4..4 + declared].to_vec())
}

/// The kernel's own copy, which needs no permission and no ioctl.
pub fn read_report_descriptor_sysfs(hid_dir: &Path) -> Option<Vec<u8>> {
    std::fs::read(hid_dir.join("report_descriptor"))
        .ok()
        .filter(|bytes| !bytes.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_ioctls_match_the_c_header() {
        // Values from `/usr/include/linux/hidraw.h` on x86_64, checked with a C program.
        assert_eq!(get_feature_ioctl(20), 0xc014_4807u64 as libc::Ioctl);
        assert_eq!(set_feature_ioctl(21), 0xc015_4806u64 as libc::Ioctl);
        assert_eq!(get_feature_ioctl(2), 0xc002_4807u64 as libc::Ioctl);
    }

    #[test]
    fn fixed_ioctls_match_the_c_header() {
        assert_eq!(
            libc::_IOR::<libc::c_int>(b'H' as u32, 0x01),
            0x8004_4801u64 as libc::Ioctl
        );
        assert_eq!(
            libc::_IOR::<[u8; 4 + MAX_DESCRIPTOR]>(b'H' as u32, 0x02),
            0x9004_4802u64 as libc::Ioctl
        );
    }
}
