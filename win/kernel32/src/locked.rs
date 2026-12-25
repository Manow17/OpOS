//! A value that one thread at a time may use.

use crate::nt;
use core::cell::UnsafeCell;
use core::sync::atomic::AtomicUsize;

pub(crate) struct Locked<T> {
    /// An SRW lock.
    lock: AtomicUsize,
    value: UnsafeCell<T>,
}

// SAFETY: `value` is only touched with the lock held.
unsafe impl<T: Send> Sync for Locked<T> {}

impl<T> Locked<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self { lock: AtomicUsize::new(0), value: UnsafeCell::new(value) }
    }

    /// Calls `f` with the value, which must not come here again.
    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        // SAFETY: an SRW lock, held while the value is used.
        unsafe {
            nt::RtlAcquireSRWLockExclusive(self.lock.as_ptr() as usize);
            let r = f(&mut *self.value.get());
            nt::RtlReleaseSRWLockExclusive(self.lock.as_ptr() as usize);
            r
        }
    }
}
