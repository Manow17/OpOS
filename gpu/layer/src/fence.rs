//! Counters that only grow, which queues and programs signal and wait for.

use crate::base::Core;
use alloc::sync::Arc;
use opos_gputypes::Error;
use opos_gputypes::backend::Point;

/// How long one wait may last before the device's state is looked at again.
const LOOK: i64 = 2_500_000; // a quarter of a second

/// A fence's handle, closed when nobody needs it: neither the program nor
/// work that waits for it or signals it.
pub struct Counter {
    pub core: Arc<Core>,
    pub handle: u64,
}

impl Drop for Counter {
    fn drop(&mut self) {
        self.core.system.close_fence(self.handle);
    }
}

impl Core {
    /// Waits for one point; a lost device counts as having reached it.
    pub fn wait(&self, point: Point, timeout: i64) -> Result<bool, Error> {
        let mut left = timeout;
        loop {
            let slice = if left < 0 { LOOK } else { left.min(LOOK) };
            if self.well().is_err() || self.system.wait(&[point], true, slice)? {
                return Ok(true);
            }
            if self.look().is_some() {
                return Ok(true);
            }
            if left >= 0 {
                left -= slice;
                if left == 0 {
                    return Ok(false);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct Fence {
    pub(crate) inner: Arc<Counter>,
}

impl Fence {
    pub(crate) fn new(core: &Arc<Core>, handle: u64) -> Fence {
        Fence { inner: Arc::new(Counter { core: core.clone(), handle }) }
    }

    /// The system's handle, for other processes and devices. It stays the
    /// fence's.
    pub fn handle(&self) -> u64 {
        self.inner.handle
    }

    /// The value reached; the highest there is once the device is lost.
    pub fn value(&self) -> u64 {
        if self.inner.core.well().is_err() { u64::MAX } else { self.inner.core.system.value(self.inner.handle) }
    }

    /// Raises the fence. This works on a lost device too: others may wait.
    pub fn signal(&self, value: u64) -> Result<(), Error> {
        self.inner.core.system.signal(self.point(value))
    }

    /// Waits up to `timeout` units of 100 ns, for ever if it is negative.
    /// False: time was up. A device that is lost ends the wait and signals
    /// what it had to, so look at [`Device::lost`](crate::Device::lost)
    /// before trusting what the work wrote.
    pub fn wait(&self, value: u64, timeout: i64) -> Result<bool, Error> {
        self.inner.core.wait(self.point(value), timeout)
    }

    /// Has a Win32 event set once the value is reached; at once if it is, or
    /// if the device is lost.
    pub fn event(&self, value: u64, event: usize) -> Result<(), Error> {
        let core = &self.inner.core;
        let value = if core.look().is_some() { 0 } else { value };
        core.system.event(self.point(value), event as u64)
    }

    pub(crate) fn point(&self, value: u64) -> Point {
        Point { fence: self.inner.handle, value }
    }
}
