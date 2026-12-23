//! NT mutants, semaphores and waitable timers. Their state is dispatcher
//! state (see [`super::dispatcher`]).
//!
//! Timers are kept in one list, under the dispatcher lock, and fired by the
//! kernel thread "timers": it sleeps until the earliest due time (or until
//! a timer due before that is set), then signals every timer that is due,
//! in the order of their due times, and re-arms the periodic ones.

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
    /// Period in TSC ticks (0 = fires once).
    period: u64,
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
    /// Made as a high-resolution timer. It fires no differently (every
    /// timer is as exact), but NtSetTimer refuses it some arguments.
    pub(crate) high_resolution: bool,
    /// The timer's identity in the APCs it queues: a number no other timer
    /// gets, so a new timer at the address of a closed one whose APC is
    /// still queued is not taken for it.
    id: usize,
    pub(crate) header: DCell<Header>,
    state: DCell<TimerState>,
}

/// Set timers and their TSC due times, one entry each, in the order they
/// were set.
static ARMED: DCell<Vec<(u64, Weak<Timer>)>> = DCell::new(Vec::new());
/// The due time the timers thread sleeps for (u64::MAX for none).
static WAKE_AT: DCell<u64> = DCell::new(u64::MAX);
static KICK: WaitQueue = WaitQueue::new();
static KICKED: AtomicBool = AtomicBool::new(false);

impl Timer {
    pub fn new(manual: bool, high_resolution: bool) -> Self {
        static NEXT_ID: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Self { manual, high_resolution, id, header: DCell::new(Header::new(0)), state: DCell::new(TimerState { period: 0, apc: None }) }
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
        let (previous, old, sooner) = {
            let mut g = dispatcher::lock();
            let me = Arc::downgrade(self);
            let armed = ARMED.get(&mut g);
            if armed.try_reserve(1).is_err() {
                return Err(INSUFFICIENT_RESOURCES);
            }
            // Closed timers go too: the thread may not look for a long time.
            armed.retain(|(_, w)| w.strong_count() > 0 && !Weak::ptr_eq(w, &me));
            armed.push((due, me));
            let old = self.drop_apc(&mut g);
            let st = self.state.get(&mut g);
            st.period = period;
            st.apc = apc.map(|(t, routine, context)| TimerApc { thread: Arc::downgrade(t), routine, context });
            let previous = core::mem::replace(&mut self.header.get(&mut g).signal, 0) > 0;
            (previous, old, due < *WAKE_AT.get(&mut g))
        };
        drop(old);
        if sooner {
            // If the thread is not asleep yet, it sees KICKED before it is.
            KICKED.store(true, Ordering::Release);
            KICK.wake_all();
        }
        Ok(previous)
    }

    /// Stops the timer (its signal state stays as it is); returns that state.
    /// A completion routine's APC that has not run yet is taken back.
    pub fn cancel(self: &Arc<Self>) -> bool {
        let (signaled, old) = {
            let mut g = dispatcher::lock();
            let me = Arc::downgrade(self);
            ARMED.get(&mut g).retain(|(_, w)| !Weak::ptr_eq(w, &me));
            let old = self.drop_apc(&mut g);
            (self.header.get(&mut g).signal > 0, old)
        };
        drop(old);
        signaled
    }

    pub fn is_signaled(&self) -> bool {
        let mut g = dispatcher::lock();
        self.header.get(&mut g).signal > 0
    }

    /// TSC time the timer fires next, while set (for the self-tests).
    pub fn next_due(&self) -> Option<u64> {
        let mut g = dispatcher::lock();
        ARMED.get(&mut g).iter().find(|(_, w)| core::ptr::eq(w.as_ptr(), self)).map(|(due, _)| *due)
    }
}

/// Starts the thread that fires timers.
pub fn start_timer_thread() {
    // Above every thread it wakes: user threads run at 8 (games and audio
    // threads higher), and one that keeps a CPU busy must not hold up the
    // timers of the others.
    sched::spawn_with("timers", 30, None, || {
        // Kept from pass to pass, so firing allocates nothing.
        let (mut fired, mut targets) = (Vec::new(), Vec::new());
        loop {
            let next = fire_expired(&mut fired, &mut targets);
            // Outside the dispatcher lock: these may be the last references.
            fired.clear();
            targets.clear();
            KICK.wait_timeout(|| KICKED.swap(false, Ordering::AcqRel), next, || false);
        }
    });
}

/// The first beat after `now` of a timer that was due at `due` (not after
/// `now`): whole periods from `due`, however late the timer is served.
fn next_beat(due: u64, period: u64, now: u64) -> u64 {
    now.saturating_add(period - (now - due) % period)
}

/// Signals every due timer, in the order of their due times (in the order
/// they were set for equal ones); returns the earliest due time left. The
/// timers fired (with due time and place in the list) and the threads that
/// got an APC are left in `fired` and `targets`, both empty before, for the
/// caller to release outside the lock.
fn fire_expired(fired: &mut Vec<(u64, usize, Arc<Timer>)>, targets: &mut Vec<Arc<Thread>>) -> Option<u64> {
    let mut g = dispatcher::lock();
    // Read under the lock: a pass that had to wait for it fires all that
    // came due meanwhile.
    let now = crate::arch::cpu::rdtsc();
    let mut armed = core::mem::take(ARMED.get(&mut g));
    let mut next = u64::MAX;
    armed.retain_mut(|(due, w)| {
        if *due > now {
            let open = w.strong_count() > 0;
            if open {
                next = next.min(*due);
            }
            return open;
        }
        let Some(t) = w.upgrade() else { return false };
        let period = t.state.get(&mut g).period;
        fired.push((*due, fired.len(), t));
        if period == 0 {
            return false;
        }
        *due = next_beat(*due, period, now);
        next = next.min(*due);
        true
    });
    *ARMED.get(&mut g) = armed;
    *WAKE_AT.get(&mut g) = next;
    // (The stable sort may allocate.)
    fired.sort_unstable_by_key(|(due, place, _)| (*due, *place));
    for (_, _, t) in fired.iter() {
        // The timer is signaled first: a thread waiting alertably for it
        // (the one that set it, say) takes it, and its completion routine
        // runs at the next alertable wait, as on Windows (WAIT_OBJECT_0,
        // not WAIT_IO_COMPLETION).
        t.header.get(&mut g).signal = 1;
        dispatcher::wake_waiters(&mut g, &Waitable::Timer(t.clone()));
        let apc = t.state.get(&mut g).apc.as_ref().and_then(|a| Some((a.thread.upgrade()?, a.routine, a.context)));
        if let Some((thread, routine, context)) = apc {
            let time = crate::time::now_filetime();
            let a = super::apc::Apc { routine, arguments: [context, time & 0xFFFF_FFFF, time >> 32], timer: t.id() };
            // A thread that is ending gets no more; its timer stops soon
            // (see `thread_ending`).
            let _ = super::apc::queue(&thread, a);
            targets.push(thread);
        }
    }
    (next != u64::MAX).then_some(next)
}

/// The thread `t` ends: the timers whose completion routines were for it
/// stop, as on Windows. Their signal states stay as they are.
pub fn thread_ending(t: &Arc<Thread>) {
    let mut g = dispatcher::lock();
    let mut armed = core::mem::take(ARMED.get(&mut g));
    armed.retain(|(_, w)| {
        // (Dropping a timer closed meanwhile only frees memory.)
        let Some(timer) = w.upgrade() else { return false };
        let theirs = timer.state.get(&mut g).apc.as_ref().is_some_and(|a| core::ptr::eq(a.thread.as_ptr(), Arc::as_ptr(t)));
        !theirs
    });
    *ARMED.get(&mut g) = armed;
}

/// Timers set right now (for the self-tests).
pub fn armed_count() -> usize {
    let mut g = dispatcher::lock();
    ARMED.get(&mut g).len()
}
