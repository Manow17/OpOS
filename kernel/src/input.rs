//! Keyboard and serial input, merged into one byte stream for the shell.

use crate::sched::WaitQueue;
use crate::sync::SpinLock;
use alloc::collections::VecDeque;

const CAPACITY: usize = 4096;

static BUFFER: SpinLock<VecDeque<u8>> = SpinLock::new(VecDeque::new());
static READERS: WaitQueue = WaitQueue::new();

/// Reserves the buffer up front so interrupt handlers never allocate.
pub fn init() {
    BUFFER.lock().reserve(CAPACITY);
}

/// Adds a byte (called from interrupt handlers).
pub fn push(byte: u8) {
    {
        let mut b = BUFFER.lock();
        if b.len() >= CAPACITY {
            b.pop_front();
        }
        b.push_back(byte);
    }
    READERS.wake_one();
}

/// Takes a byte if one is waiting (for the self-tests).
pub fn try_read_byte() -> Option<u8> {
    BUFFER.lock().pop_front()
}

/// Blocks until a byte is available.
pub fn read_byte() -> u8 {
    loop {
        if let Some(b) = BUFFER.lock().pop_front() {
            return b;
        }
        READERS.wait_until(|| !BUFFER.lock().is_empty());
    }
}

/// Blocks until a byte is available or `stop` is set (then None).
pub fn read_byte_or_stop(stop: &core::sync::atomic::AtomicBool) -> Option<u8> {
    use core::sync::atomic::Ordering;
    loop {
        if let Some(b) = BUFFER.lock().pop_front() {
            return Some(b);
        }
        if stop.load(Ordering::Acquire) {
            return None;
        }
        READERS.wait_until(|| !BUFFER.lock().is_empty() || stop.load(Ordering::Acquire));
    }
}

/// Wakes every reader (after setting a `stop` flag).
pub fn wake_readers() {
    READERS.wake_all();
}
