//! NT mutants, semaphores and waitable timers. Their state is dispatcher
//! state (see [`super::dispatcher`]).
//!
//! Timers are kept in one list, under the dispatcher lock, and fired by the
//! kernel thread "timers": it sleeps until the earliest due time (or until
//! a timer is set), then signals every timer that is due and re-arms the
//! periodic ones.

use super::dispatcher::{self, DCell, Header, Waitable};
use crate::ntstatus::*;
use crate::sched::{self, Thread, WaitQueue};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

pub struct Mutant {
    pub(crate) header: DCell<Header>,
}

impl Mutant {
    /// A free mutant, or one owned by `owner` (recursion count 1).
    pub fn create(owner: Option<&Arc<Thread>>) -> Arc<Mutant> {
        let m = Arc::new(Mutant { header: DCell::new(Header::new(1)) });
        if let Some(t) = owner {
            let mut g = dispatcher::lock();
            let h = m.header.get(&mut g);
            h.owner = Some(t.clone());
            h.signal = 0;
            dispatcher::own(&mut g, t, &m);
        }
        m
    }

    /// Releases one level of ownership held by `t`; returns the previous
    /// signal state (0 when owned once, -1 when twice, ...).
    pub fn release(self: &Arc<Self>, t: &Arc<Thread>) -> Result<i32, NtStatus> {
        self.release_locked(&mut dispatcher::lock(), t)
    }

    /// [`release`](Self::release) with the dispatcher lock held.
    pub fn release_locked(self: &Arc<Self>, g: &mut dispatcher::Guard, t: &Arc<Thread>) -> Result<i32, NtStatus> {
        let h = self.header.get(g);
        if !h.owner.as_ref().is_some_and(|o| Arc::ptr_eq(o, t)) {
            return Err(MUTANT_NOT_OWNED);
        }
        let previous = h.signal;
        h.signal += 1;
        if h.signal == 1 {
            // The owner is `t`, the caller: not the last reference.
            h.owner = None;
            dispatcher::disown(g, t, self);
            dispatcher::wake_waiters(g, &Waitable::Mutant(self.clone()));
        }
        Ok(previous)
    }

    /// (owned by `t`, recursion count, abandoned) for the self-tests.
    pub fn state_for(&self, t: &Arc<Thread>) -> (bool, i32, bool) {
        let mut g = dispatcher::lock();
        let h = self.header.get(&mut g);
        (h.owner.as_ref().is_some_and(|o| Arc::ptr_eq(o, t)), 1 - h.signal, h.abandoned)
    }
}

pub struct Semaphore {
    pub(crate) header: DCell<Header>,
    maximum: i32,
}

impl Semaphore {
    /// Callers check 0 <= initial <= maximum and maximum > 0.
    pub fn new(initial: i32, maximum: i32) -> Self {
        Self { header: DCell::new(Header::new(initial)), maximum }
    }

    /// Adds `count` (> 0); returns the previous count.
    pub fn release(self: &Arc<Self>, count: i32) -> Result<i32, NtStatus> {
        self.release_locked(&mut dispatcher::lock(), count)
    }

    /// [`release`](Self::release) with the dispatcher lock held.
    pub fn release_locked(self: &Arc<Self>, g: &mut dispatcher::Guard, count: i32) -> Result<i32, NtStatus> {
        let h = self.header.get(g);
        let previous = h.signal;
        if i64::from(previous) + i64::from(count) > i64::from(self.maximum) {
            return Err(SEMAPHORE_LIMIT_EXCEEDED);
        }
        h.signal += count;
        dispatcher::wake_waiters(g, &Waitable::Semaphore(self.clone()));
        Ok(previous)
    }

    pub fn count(&self) -> i32 {
        let mut g = dispatcher::lock();
        self.header.get(&mut g).signal
    }
}

struct TimerState {
    /// TSC due time while set.
    due: Option<u64>,
    /// Period in TSC ticks (0 = fires once).
    period: u64,
    /// Changed by every set and cancel, so list entries of an earlier
    /// setting are recognised as stale.
    generation: u64,
    /// The completion routine of the current setting: queued as an APC to
    /// the thread that set the timer each time it fires.
    apc: Option<TimerApc>,
}

struct TimerApc {
    thread: Weak<Thread>,
    routine: u64,
    context: u64,
}

pub struct Timer {
    /// Notification (manual-reset) timer; else synchronization.
    pub(crate) manual: bool,
    /// The timer's identity in the APCs it queues: a number no other timer
    /// gets, so a new timer at the address of a closed one whose APC is
    /// still queued is not taken for it.
    id: usize,
    pub(crate) header: DCell<Header>,
    state: DCell<TimerState>,
}

/// Set timers: (due, timer, generation), in no particular order.
static ARMED: DCell<Vec<(u64, Weak<Timer>, u64)>> = DCell::new(Vec::new());
static KICK: WaitQueue = WaitQueue::new();
static KICKED: AtomicBool = AtomicBool::new(false);

impl Timer {
    pub fn new(manual: bool) -> Self {
        static NEXT_ID: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Self { manual, id, header: DCell::new(Header::new(0)), state: DCell::new(TimerState { due: None, period: 0, generation: 0, apc: None }) }
    }

    /// The timer's identity in the APCs it queues.
    fn id(&self) -> usize {
        self.id
    }

    /// Forgets the completion routine of the current setting, and takes its
    /// APC back if it is still queued. Returns the thread it was for, to be
    /// released outside the lock.
    fn drop_apc(&self, g: &mut dispatcher::Guard) -> Option<Arc<Thread>> {
        let t = self.state.get(g).apc.take()?.thread.upgrade()?;
        super::apc::remove_timer_apc(&t, self.id());
        Some(t)
    }

    /// Sets the timer to fire at TSC `due`, then every `period` ticks if
    /// not 0. The timer becomes non-signaled. With `apc` (thread, routine,
    /// context) each expiry queues `routine(context, time low, time high)`
    /// as an APC to that thread. Returns the previous state.
    pub fn set(self: &Arc<Self>, due: u64, period: u64, apc: Option<(&Arc<Thread>, u64, u64)>) -> Result<bool, NtStatus> {
        let old;
        let previous = {
            let mut g = dispatcher::lock();
            let me = Arc::downgrade(self);
            let armed = ARMED.get(&mut g);
            armed.retain(|(_, w, _)| !Weak::ptr_eq(w, &me));
            if armed.try_reserve(1).is_err() {
                return Err(INSUFFICIENT_RESOURCES);
            }
            old = self.drop_apc(&mut g);
            let st = self.state.get(&mut g);
            st.generation += 1;
            st.due = Some(due);
            st.period = period;
            st.apc = apc.map(|(t, routine, context)| TimerApc { thread: Arc::downgrade(t), routine, context });
            let generation = st.generation;
            ARMED.get(&mut g).push((due, me, generation));
            core::mem::replace(&mut self.header.get(&mut g).signal, 0) > 0
        };
        drop(old);
        KICKED.store(true, Ordering::Release);
        KICK.wake_all();
        Ok(previous)
    }

    /// Stops the timer (its signal state stays as it is); returns that state.
    /// A completion routine's APC that has not run yet is taken back.
    pub fn cancel(self: &Arc<Self>) -> bool {
        let (signaled, old) = {
            let mut g = dispatcher::lock();
            let me = Arc::downgrade(self);
            ARMED.get(&mut g).retain(|(_, w, _)| !Weak::ptr_eq(w, &me));
            let old = self.drop_apc(&mut g);
            let st = self.state.get(&mut g);
            st.generation += 1;
            st.due = None;
            (self.header.get(&mut g).signal > 0, old)
        };
        drop(old);
        signaled
    }

    pub fn is_signaled(&self) -> bool {
        let mut g = dispatcher::lock();
        self.header.get(&mut g).signal > 0
    }
}

/// Starts the thread that fires timers.
pub fn start_timer_thread() {
    sched::spawn("timers", || {
        loop {
            let next = fire_expired();
            KICK.wait_timeout(|| KICKED.swap(false, Ordering::AcqRel), next, || false);
        }
    });
}

/// Signals every due timer; returns the earliest due time left.
fn fire_expired() -> Option<u64> {
    let now = crate::arch::cpu::rdtsc();
    let mut fired: Vec<Arc<Timer>> = Vec::new();
    let mut targets: Vec<Arc<Thread>> = Vec::new();
    let next = {
        let mut g = dispatcher::lock();
        let armed = core::mem::take(ARMED.get(&mut g));
        let mut keep = Vec::with_capacity(armed.len());
        let mut next: Option<u64> = None;
        for (due, w, generation) in armed {
            let Some(t) = w.upgrade() else { continue };
            let st = t.state.get(&mut g);
            if st.generation != generation || st.due != Some(due) {
                continue;
            }
            let mut at = due;
            if due <= now {
                if st.period == 0 {
                    st.due = None;
                } else {
                    at = due.saturating_add(st.period);
                    if at <= now {
                        at = now.saturating_add(st.period);
                    }
                    st.due = Some(at);
                }
                let periodic = st.period != 0;
                let apc = st.apc.as_ref().map(|a| (a.thread.clone(), a.routine, a.context));
                // The timer is signaled first: a thread waiting alertably
                // for it (the one that set it, say) takes it, and its
                // completion routine runs at the next alertable wait, as
                // on Windows (WAIT_OBJECT_0, not WAIT_IO_COMPLETION).
                t.header.get(&mut g).signal = 1;
                dispatcher::wake_waiters(&mut g, &Waitable::Timer(t.clone()));
                if let Some((thread, routine, context)) = apc {
                    if let Some(thread) = thread.upgrade() {
                        let time = crate::time::now_filetime();
                        let a = super::apc::Apc { routine, arguments: [context, time & 0xFFFF_FFFF, time >> 32], timer: t.id() };
                        // A thread that has ended gets no more; its timer
                        // still signals.
                        let _ = super::apc::queue(&thread, a);
                        targets.push(thread);
                    }
                }
                if periodic {
                    keep.push((at, w, generation));
                    next = Some(next.map_or(at, |n| n.min(at)));
                }
            } else {
                keep.push((due, w, generation));
                next = Some(next.map_or(due, |n| n.min(due)));
            }
            fired.push(t);
        }
        *ARMED.get(&mut g) = keep;
        next
    };
    drop(fired); // outside the lock
    drop(targets);
    next
}

/// Timers set right now (for the self-tests).
pub fn armed_count() -> usize {
    let mut g = dispatcher::lock();
    ARMED.get(&mut g).len()
}
