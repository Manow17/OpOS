//! A sleeping mutex whose holder inherits the priorities of those who wait.

use super::priority::{self, KEY, Key};
use super::thread::{State, Thread};
use crate::sync::RacyCell;
use crate::time;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicUsize, Ordering};

/// Set in `RawMutex::state` while threads wait. The holder then lets go
/// under [`KEY`], as everything about a mutex with waiters happens.
const WAITERS: usize = 1;
/// Who waited this long and comes next is given the lock. Others are only
/// woken: until they run, whoever asks first has it, which saves a switch
/// each time, but one that lets go and asks again at once is always first.
const HAND_OVER_US: u64 = 10_000;

/// The lock without its data.
pub(super) struct RawMutex {
    /// The holder's address (0: free) and [`WAITERS`].
    state: AtomicUsize,
    /// Behind [`KEY`]. A thread stays listed until it has the lock, however
    /// often it is woken before.
    waiters: RacyCell<Vec<Arc<Thread>>>,
}

fn me() -> usize {
    super::with_current(|t| t as *const Thread as usize)
}

impl RawMutex {
    const fn new() -> Self {
        Self { state: AtomicUsize::new(0), waiters: RacyCell::new(Vec::new()) }
    }

    pub(super) fn owner(&self) -> *const Thread {
        (self.state.load(Ordering::Relaxed) & !WAITERS) as *const Thread
    }

    fn waiters<'a>(&'a self, _key: &'a mut Key) -> &'a mut Vec<Arc<Thread>> {
        // SAFETY: `KEY` is held, and its one token is borrowed for as long
        // as the result lives.
        unsafe { &mut *self.waiters.get() }
    }

    /// The highest priority among those who wait (0: nobody).
    pub(super) fn top_waiter(&self, key: &mut Key) -> u8 {
        self.waiters(key).iter().map(|t| t.priority()).max().unwrap_or(0)
    }

    fn try_acquire(&self) -> bool {
        match self.state.compare_exchange(0, me(), Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => true,
            // Free, but others wait: they lend the new holder their priority.
            Err(WAITERS) => super::with_current(|t| self.take_over(&mut KEY.lock(), t)),
            Err(_) => false,
        }
    }

    /// Takes the lock if it is free, waiters or not.
    fn take_over(&self, key: &mut Key, t: &Thread) -> bool {
        let old = self.state.load(Ordering::Relaxed);
        if old & !WAITERS != 0 {
            return false;
        }
        let waiters = self.waiters(key);
        waiters.retain(|w| !core::ptr::eq(Arc::as_ptr(w), t));
        let contended = !waiters.is_empty();
        let new = t as *const Thread as usize | if contended { WAITERS } else { 0 };
        // Fails only if someone took a free lock nobody waits for meanwhile.
        if self.state.compare_exchange(old, new, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return false;
        }
        priority::took(key, t, self, contended);
        true
    }

    #[cold]
    fn lock_slow(&self) {
        let t = super::current();
        let mut listed = false;
        loop {
            {
                let mut key = KEY.lock();
                if listed && core::ptr::eq(self.owner(), &*t) {
                    return; // it was handed over
                }
                loop {
                    if self.take_over(&mut key, &t) {
                        return;
                    }
                    let old = self.state.load(Ordering::Relaxed);
                    if old & !WAITERS == 0 {
                        continue; // let go in this moment
                    }
                    if old & WAITERS != 0 {
                        break;
                    }
                    // From here on the holder needs `KEY` to let go.
                    if self.state.compare_exchange(old, old | WAITERS, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                        // SAFETY: it holds the lock, so it lives.
                        priority::contend(&mut key, unsafe { &*self.owner() }, self);
                        break;
                    }
                }
                if !listed {
                    self.waiters(&mut key).push(t.clone());
                    listed = true;
                }
                priority::wait_for(&mut key, &t, self);
                t.set_state(State::Blocked);
            }
            super::schedule();
        }
    }

    fn release(&self) {
        let me = me();
        if self.state.compare_exchange(me, 0, Ordering::Release, Ordering::Relaxed).is_ok() {
            return;
        }
        // Until the next holder is awake nothing may take this CPU, or it
        // would wait behind whatever runs above our own priority.
        super::without_interrupts(|| {
            let next = {
                let mut key = KEY.lock();
                // The first of those with the highest priority.
                let next = self.waiters(&mut key).iter().rev().max_by_key(|t| t.priority()).cloned();
                let late = next.as_ref().filter(|t| priority::waited(&mut key, t) >= time::us_to_ticks(HAND_OVER_US));
                let holder = late.map_or(0, |t| Arc::as_ptr(t) as usize);
                let waiters = self.waiters(&mut key);
                waiters.retain(|w| Arc::as_ptr(w) as usize != holder);
                let contended = !waiters.is_empty();
                self.state.store(holder | if contended { WAITERS } else { 0 }, Ordering::Release);
                super::with_current(|t| priority::let_go(&mut key, t, self));
                if let Some(t) = late {
                    priority::took(&mut key, t, self, contended);
                }
                next
            };
            if let Some(t) = next {
                super::wake(&t);
            }
        });
    }
}

/// A mutual-exclusion lock that puts contending threads to sleep. While a
/// thread waits, the holder runs at least at its priority.
pub struct Mutex<T> {
    raw: RawMutex,
    data: UnsafeCell<T>,
}

// SAFETY: access to `data` is serialised by `raw`, whose own fields are
// atomic or behind `KEY`.
unsafe impl<T: Send> Sync for Mutex<T> {}
// SAFETY: as above; nobody holds or waits for a mutex that is moved.
unsafe impl<T: Send> Send for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self { raw: RawMutex::new(), data: UnsafeCell::new(value) }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        // Spin briefly: most critical sections are short.
        for _ in 0..64 {
            if self.raw.try_acquire() {
                return MutexGuard { m: self, _not_send: PhantomData };
            }
            core::hint::spin_loop();
        }
        self.raw.lock_slow();
        MutexGuard { m: self, _not_send: PhantomData }
    }

    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        // Not `then_some`: that builds the guard either way, and dropping
        // it unlocks the mutex its holder still holds.
        if self.raw.try_acquire() { Some(MutexGuard { m: self, _not_send: PhantomData }) } else { None }
    }
}

pub struct MutexGuard<'a, T> {
    m: &'a Mutex<T>,
    /// The thread that locked must unlock: it is the one that inherits.
    _not_send: PhantomData<*const ()>,
}

// SAFETY: `&MutexGuard` only hands out `&T`.
unsafe impl<T: Sync> Sync for MutexGuard<'_, T> {}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: we hold the lock.
        unsafe { &*self.m.data.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: we hold the lock.
        unsafe { &mut *self.m.data.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.m.raw.release();
    }
}
