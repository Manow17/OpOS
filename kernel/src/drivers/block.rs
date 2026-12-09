//! Block devices: the interface every disk driver implements, and the list
//! of disks found at boot.
//!
//! Requests are synchronous for the caller: it sleeps until the device's
//! interrupt reports completion. Each driver keeps one request in flight per
//! queue for now.

use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{arch::cpu, time};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoError {
    /// The device reported an error.
    Device,
    /// The request reaches past the end of the device.
    OutOfRange,
    /// The buffer is not a whole number of sectors, or badly aligned.
    Unaligned,
    /// No memory for the request's bookkeeping.
    NoMemory,
    /// The device did not answer in time.
    Timeout,
}

pub trait BlockDevice: Send + Sync {
    /// Controller type and model, for logs.
    fn describe(&self) -> String;
    fn sector_size(&self) -> u32;
    fn sectors(&self) -> u64;
    /// Reads `buf.len() / sector_size()` sectors starting at `lba`.
    fn read(&self, lba: u64, buf: &mut [u8]) -> Result<(), IoError>;
    /// Writes `buf.len() / sector_size()` sectors starting at `lba`.
    fn write(&self, lba: u64, buf: &[u8]) -> Result<(), IoError>;
    /// Makes every completed write durable (flushes the device's cache).
    fn flush(&self) -> Result<(), IoError>;
}

/// Checks a request against the device's geometry; returns the number of
/// sectors.
pub fn check(dev: &dyn BlockDevice, lba: u64, len: usize) -> Result<u64, IoError> {
    let ss = dev.sector_size() as usize;
    if ss == 0 || len == 0 || len % ss != 0 {
        return Err(IoError::Unaligned);
    }
    let n = (len / ss) as u64;
    if lba.checked_add(n).is_none_or(|end| end > dev.sectors()) {
        return Err(IoError::OutOfRange);
    }
    Ok(n)
}

/// How long a single request may take before the device is given up on.
pub const TIMEOUT_MS: u64 = 30_000;

/// One request's completion: the interrupt handler calls [`complete`], the
/// requesting thread sleeps in [`wait`].
///
/// [`complete`]: Completion::complete
/// [`wait`]: Completion::wait
pub struct Completion {
    done: AtomicBool,
    status: AtomicU32,
    waiters: WaitQueue,
}

impl Completion {
    pub const fn new() -> Self {
        Self { done: AtomicBool::new(false), status: AtomicU32::new(0), waiters: WaitQueue::new() }
    }

    /// Arms the completion for a new request.
    pub fn reset(&self) {
        self.status.store(0, Ordering::Relaxed);
        self.done.store(false, Ordering::Release);
    }

    /// Marks the request finished, adding the driver-specific `status` bits
    /// to those of earlier interrupts (an error bit is never lost). Safe in
    /// interrupt context.
    pub fn complete(&self, status: u32) {
        self.status.fetch_or(status, Ordering::Relaxed);
        self.done.store(true, Ordering::Release);
        self.waiters.wake_all();
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    /// Sleeps until the request completes; returns its status.
    pub fn wait(&self) -> Result<u32, IoError> {
        let deadline = cpu::rdtsc().saturating_add(time::us_to_ticks(TIMEOUT_MS * 1000));
        match self.waiters.wait_timeout(|| self.is_done(), Some(deadline), || false) {
            WaitResult::Satisfied => Ok(self.status.load(Ordering::Relaxed)),
            _ => Err(IoError::Timeout),
        }
    }

    /// Sleeps until the request completes or TSC `deadline` passes;
    /// returns whether it completed.
    pub fn wait_deadline(&self, deadline: u64) -> bool {
        self.waiters.wait_timeout(|| self.is_done(), Some(deadline), || false) == WaitResult::Satisfied
    }
}

static DISKS: SpinLock<Vec<Arc<dyn BlockDevice>>> = SpinLock::new(Vec::new());

/// Adds a disk; returns its index (`disk0`, `disk1`, ...).
pub fn register(dev: Arc<dyn BlockDevice>) -> usize {
    let mut d = DISKS.lock();
    d.push(dev);
    d.len() - 1
}

pub fn disks() -> Vec<Arc<dyn BlockDevice>> {
    DISKS.lock().clone()
}

/// Puts `dev` in the place of disk `index` (a USB disk plugged back in:
/// the object that went away stays dead for whoever still holds it).
pub fn replace(index: usize, dev: Arc<dyn BlockDevice>) -> bool {
    match DISKS.lock().get_mut(index) {
        Some(slot) => {
            *slot = dev;
            true
        }
        None => false,
    }
}

/// Polls `cond` for up to `ms` milliseconds (device start-up handshakes).
pub fn poll_until(ms: u64, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = cpu::rdtsc().saturating_add(time::us_to_ticks(ms * 1000));
    loop {
        if cond() {
            return true;
        }
        if cpu::rdtsc() > deadline {
            return false;
        }
        core::hint::spin_loop();
    }
}
