//! Synchronisation primitives.

use crate::arch::cpu;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, Ordering};

/// A cell whose synchronisation is the caller's job (for example data that
/// is written once during single-threaded boot and only read afterwards).
pub struct RacyCell<T>(UnsafeCell<T>);

// SAFETY: users of `get` uphold the synchronisation contract themselves.
unsafe impl<T> Sync for RacyCell<T> {}

impl<T> RacyCell<T> {
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    pub fn get(&self) -> *mut T {
        self.0.get()
    }
}

/// A value set once (or never) and then only read, without a lock: a
/// thread's message queue, which `current` hands out on every message call.
pub struct SetOnce<T> {
    ptr: core::sync::atomic::AtomicPtr<T>,
}

// SAFETY: the value is shared by reference only (as with `&T`).
unsafe impl<T: Send + Sync> Sync for SetOnce<T> {}
// SAFETY: as above.
unsafe impl<T: Send> Send for SetOnce<T> {}

impl<T> SetOnce<T> {
    pub const fn new() -> Self {
        Self { ptr: core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()) }
    }

    pub fn get(&self) -> Option<&T> {
        // SAFETY: null, or a value set once and freed only with `self`.
        unsafe { self.ptr.load(Ordering::Acquire).as_ref() }
    }

    /// The value, set to `make()` first if there is none.
    pub fn get_or_set(&self, make: impl FnOnce() -> T) -> &T {
        if let Some(v) = self.get() {
            return v;
        }
        let new = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(make()));
        match self.ptr.compare_exchange(core::ptr::null_mut(), new, Ordering::AcqRel, Ordering::Acquire) {
            // SAFETY: just stored; freed only with `self`.
            Ok(_) => unsafe { &*new },
            Err(old) => {
                // SAFETY: ours, never shared.
                drop(unsafe { alloc::boxed::Box::from_raw(new) });
                // SAFETY: as in `get`.
                unsafe { &*old }
            }
        }
    }
}

impl<T> Drop for SetOnce<T> {
    fn drop(&mut self) {
        let p = *self.ptr.get_mut();
        if !p.is_null() {
            // SAFETY: set by `get_or_set`, not shared any more.
            drop(unsafe { alloc::boxed::Box::from_raw(p) });
        }
    }
}

/// A fair ticket spinlock.
///
/// Locking disables interrupts on the current CPU until the guard is dropped
/// (and restores the previous state), so a lock may be shared with interrupt
/// handlers without deadlocking.
pub struct SpinLock<T> {
    next: AtomicU32,
    serving: AtomicU32,
    data: UnsafeCell<T>,
}

// SAFETY: access to `data` is serialised by the lock.
unsafe impl<T: Send> Sync for SpinLock<T> {}
unsafe impl<T: Send> Send for SpinLock<T> {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self { next: AtomicU32::new(0), serving: AtomicU32::new(0), data: UnsafeCell::new(value) }
    }

    pub fn lock(&self) -> SpinLockGuard<'_, T> {
        let irq = cpu::interrupts_enabled();
        cpu::disable_interrupts();
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        while self.serving.load(Ordering::Acquire) != ticket {
            core::hint::spin_loop();
        }
        SpinLockGuard { lock: self, irq, _not_send: PhantomData }
    }

    pub fn try_lock(&self) -> Option<SpinLockGuard<'_, T>> {
        let irq = cpu::interrupts_enabled();
        cpu::disable_interrupts();
        let serving = self.serving.load(Ordering::Relaxed);
        if self
            .next
            .compare_exchange(serving, serving.wrapping_add(1), Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            Some(SpinLockGuard { lock: self, irq, _not_send: PhantomData })
        } else {
            if irq {
                cpu::enable_interrupts();
            }
            None
        }
    }

    pub fn is_locked(&self) -> bool {
        self.next.load(Ordering::Relaxed) != self.serving.load(Ordering::Relaxed)
    }

    /// Releases the lock regardless of who holds it.
    ///
    /// # Safety
    /// Only for the panic path, where the holder will never run again.
    pub unsafe fn force_unlock(&self) {
        self.serving.store(self.next.load(Ordering::Relaxed), Ordering::Release);
    }
}

pub struct SpinLockGuard<'a, T> {
    lock: &'a SpinLock<T>,
    irq: bool,
    /// The guard restores this CPU's interrupt flag, so it must stay on the
    /// CPU (not Send); shared access to it needs `T: Sync`.
    _not_send: PhantomData<*const ()>,
}

// SAFETY: `&SpinLockGuard` only hands out `&T`.
unsafe impl<T: Sync> Sync for SpinLockGuard<'_, T> {}

impl<T> Deref for SpinLockGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: we hold the lock.
        unsafe { &*self.lock.data.get() }
    }
}

impl<T> DerefMut for SpinLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: we hold the lock.
        unsafe { &mut *self.lock.data.get() }
    }
}

impl<T> Drop for SpinLockGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.serving.fetch_add(1, Ordering::Release);
        if self.irq {
            cpu::enable_interrupts();
        }
    }
}
