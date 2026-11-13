//! NT event objects: notification (manual-reset) and synchronization
//! (auto-reset) events.

use crate::sched::WaitQueue;
use core::sync::atomic::{AtomicBool, Ordering};

pub struct Event {
    signaled: AtomicBool,
    manual_reset: bool,
    pub(crate) waiters: WaitQueue,
}

impl Event {
    pub fn new(manual_reset: bool, signaled: bool) -> Self {
        Self { signaled: AtomicBool::new(signaled), manual_reset, waiters: WaitQueue::new() }
    }

    /// Signals the event; returns the previous state.
    pub fn set(&self) -> bool {
        let previous = self.signaled.swap(true, Ordering::AcqRel);
        if self.manual_reset {
            self.waiters.wake_all();
        } else {
            self.waiters.wake_one();
        }
        previous
    }

    /// Clears the event; returns the previous state.
    pub fn reset(&self) -> bool {
        self.signaled.swap(false, Ordering::AcqRel)
    }

    /// Satisfies one wait if signaled (an auto-reset event is consumed).
    pub fn try_acquire(&self) -> bool {
        if self.manual_reset {
            self.signaled.load(Ordering::Acquire)
        } else {
            self.signaled.swap(false, Ordering::AcqRel)
        }
    }
}
