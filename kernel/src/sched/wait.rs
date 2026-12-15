//! Blocking synchronisation: wait queues, a sleeping mutex and a counting
//! semaphore. All of these must be used from thread context (not from
//! interrupt handlers, except for the wake operations).

use super::thread::{State, Thread};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Threads waiting for a condition.
///
/// `wait_until` checks the condition with the queue's lock held and the
/// caller enqueued before the lock is released, so a waker that changes the
/// condition and then calls `wake_*` can never be missed.
pub struct WaitQueue {
    waiters: SpinLock<VecDeque<Arc<Thread>>>,
}

impl WaitQueue {
    pub const fn new() -> Self {
        Self { waiters: SpinLock::new(VecDeque::new()) }
    }

    /// Blocks the current thread until `cond` returns true.
    pub fn wait_until(&self, mut cond: impl FnMut() -> bool) {
        loop {
            {
                let mut q = self.waiters.lock();
                if cond() {
                    return;
                }
                let me = super::current();
                me.set_state(State::Blocked);
                q.push_back(me);
            }
            super::schedule();
            // Woken by `wake_one` (which took the entry) or by someone else:
            // a queued APC, a resume, a kill. Such a wake leaves the entry
            // queued, and a stale entry would swallow a later `wake_one`
            // meant for another waiter, which would then sleep on.
            let me = super::current();
            self.waiters.lock().retain(|t| !Arc::ptr_eq(t, &me));
        }
    }

    /// Like [`wait_until`](Self::wait_until), but gives up at TSC `deadline`
    /// (None = never) or when `interrupted()` becomes true (checked after
    /// every wake-up; wake the thread with `sched::wake` to make it look).
    pub fn wait_timeout(
        &self,
        mut cond: impl FnMut() -> bool,
        deadline: Option<u64>,
        interrupted: impl Fn() -> bool,
    ) -> WaitResult {
        loop {
            {
                let mut q = self.waiters.lock();
                if cond() {
                    return WaitResult::Satisfied;
                }
                if interrupted() {
                    return WaitResult::Interrupted;
                }
                if deadline.is_some_and(|d| crate::arch::cpu::rdtsc() >= d) {
                    return WaitResult::TimedOut;
                }
                let me = super::current();
                let seq = me.begin_wait();
                me.set_state(State::Blocked);
                // A killer stores its flag and then wakes Blocked threads. The
                // check above ran before we were Blocked, so look again now:
                // either the killer sees us Blocked, or we see its flag.
                core::sync::atomic::fence(Ordering::SeqCst);
                if interrupted() {
                    if !me.transition(State::Blocked, State::Running) {
                        // The killer already made us Ready and queued us here;
                        // let the scheduler consume that run-queue entry.
                        drop(q);
                        super::schedule();
                    }
                    return WaitResult::Interrupted;
                }
                if let Some(d) = deadline {
                    super::arm_wake_timer(d, me.clone(), seq);
                }
                q.push_back(me);
            }
            super::schedule();
            // Woken by a waker, the timer or a kill: do not stay queued (a
            // stale entry would swallow a later wake_one), and drop the timer
            // entry (it would keep this thread alive until the deadline).
            let me = super::current();
            self.waiters.lock().retain(|t| !Arc::ptr_eq(t, &me));
            if deadline.is_some() {
                super::end_timed_wait(&me);
            }
        }
    }

    /// Wakes the longest-waiting thread; returns false if none was waiting.
    pub fn wake_one(&self) -> bool {
        let t = self.waiters.lock().pop_front();
        match t {
            Some(t) => {
                super::wake(&t);
                true
            }
            None => false,
        }
    }

    /// Wakes every waiting thread; returns how many there were.
    pub fn wake_all(&self) -> usize {
        let all = core::mem::take(&mut *self.waiters.lock());
        let n = all.len();
        for t in all {
            super::wake(&t);
        }
        n
    }
}

/// Puts the current thread to sleep while the caller holds `guard`, the
/// lock under which its waker will find it and call `sched::wake`. The
/// thread is marked blocked before the guard is released, so a wake-up
/// that follows the release cannot be lost. Returns after a wake-up, at
/// `deadline` (TSC; None = never), or at once if `interrupted()` is true;
/// the caller takes its lock again and re-checks why it waited.
pub fn block_releasing<T>(guard: crate::sync::SpinLockGuard<'_, T>, deadline: Option<u64>, interrupted: impl Fn() -> bool) {
    let me = super::current();
    let seq = me.begin_wait();
    me.set_state(State::Blocked);
    // Pairs with the fence in proc::kill_thread (see WaitQueue::wait_timeout).
    core::sync::atomic::fence(Ordering::SeqCst);
    if interrupted() {
        if !me.transition(State::Blocked, State::Running) {
            // Already made Ready and queued: consume that run-queue entry.
            drop(guard);
            super::schedule();
        }
        return;
    }
    if let Some(d) = deadline {
        super::arm_wake_timer(d, me.clone(), seq);
    }
    drop(guard);
    super::schedule();
    if deadline.is_some() {
        super::end_timed_wait(&me);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitResult {
    Satisfied,
    TimedOut,
    Interrupted,
}

/// A mutual-exclusion lock that puts contending threads to sleep.
pub struct Mutex<T> {
    locked: AtomicBool,
    waiters: WaitQueue,
    data: UnsafeCell<T>,
}

// SAFETY: access to `data` is serialised by `locked`.
unsafe impl<T: Send> Sync for Mutex<T> {}
unsafe impl<T: Send> Send for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self { locked: AtomicBool::new(false), waiters: WaitQueue::new(), data: UnsafeCell::new(value) }
    }

    fn try_acquire(&self) -> bool {
        self.locked.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        // Spin briefly: most critical sections are short.
        for _ in 0..64 {
            if self.try_acquire() {
                return MutexGuard { m: self, _marker: PhantomData };
            }
            core::hint::spin_loop();
        }
        self.waiters.wait_until(|| self.try_acquire());
        MutexGuard { m: self, _marker: PhantomData }
    }

    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        // Not `then_some`: that builds the guard either way, and dropping
        // it unlocks the mutex its holder still holds.
        if self.try_acquire() { Some(MutexGuard { m: self, _marker: PhantomData }) } else { None }
    }
}

pub struct MutexGuard<'a, T> {
    m: &'a Mutex<T>,
    _marker: PhantomData<*const ()>,
}

// SAFETY: the guard gives `&mut T` to its holder (needs `T: Send` to move)
// and `&T` through shared references (needs `T: Sync`).
unsafe impl<T: Send> Send for MutexGuard<'_, T> {}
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
        self.m.locked.store(false, Ordering::Release);
        self.m.waiters.wake_one();
    }
}

/// A counting semaphore.
pub struct Semaphore {
    count: AtomicUsize,
    waiters: WaitQueue,
}

impl Semaphore {
    pub const fn new(initial: usize) -> Self {
        Self { count: AtomicUsize::new(initial), waiters: WaitQueue::new() }
    }

    fn try_take(&self) -> bool {
        self.count.try_update(Ordering::Acquire, Ordering::Relaxed, |c| c.checked_sub(1)).is_ok()
    }

    pub fn acquire(&self) {
        if !self.try_take() {
            self.waiters.wait_until(|| self.try_take());
        }
    }

    pub fn try_acquire(&self) -> bool {
        self.try_take()
    }

    pub fn release(&self) {
        self.count.fetch_add(1, Ordering::Release);
        self.waiters.wake_one();
    }

    pub fn available(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }
}
