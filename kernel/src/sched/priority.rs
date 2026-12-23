//! What decides a thread's priority, and changing it at any moment.
//!
//! A thread runs at the highest of
//! * its own priority: the base (`set_base_priority`), 15 while it is
//!   boosted because it starved, or its multimedia priority
//!   (`set_multimedia`) while its processor still has share for it;
//! * the priorities of the threads that wait for a [`Mutex`](super::Mutex)
//!   it holds, along chains of holders that wait themselves.
//!
//! One lock ([`KEY`]) covers everything that goes into that, for all
//! threads: it is taken only when one of these things changes, never by a
//! plain context switch or an uncontended mutex. The result is
//! [`Thread::priority`], an atomic the scheduler reads. Whoever changes it
//! then looks where the thread is (queued on a CPU, or on one), and whoever
//! queues or runs a thread notes that first and reads the priority after:
//! one of the two always sees the other.
//!
//! Lock order: `KEY`, then a run queue. Neither is held to switch threads.

use super::mutex::RawMutex;
use super::{CpuSched, Thread, enqueue_moved, percpu, refresh_current};
use crate::arch::{apic, cpu, vectors};
use crate::percpu::PerCpu;
use crate::sync::{RacyCell, SpinLock};
use crate::time;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr::null;
use core::sync::atomic::{AtomicU64, Ordering};

/// The part of each processor all multimedia threads together may use, in
/// every [`MULTIMEDIA_PERIOD_US`]: a program that never sleeps leaves the
/// rest to everybody else.
const MULTIMEDIA_SHARE_PERCENT: u64 = 80;
const MULTIMEDIA_PERIOD_US: u64 = 10_000;
/// How many periods' share can be owed at most. The interrupt that ends a
/// thread's share may come late (tens of milliseconds, in an emulator on a
/// busy host): what it ran too long is taken from the periods that follow,
/// or late interrupts would lift the limit. After a longer standstill the
/// rest is forgiven, as a sound should not pay for that.
const MOST_OWED: u64 = 4;
/// Where a multimedia thread runs once the share is used up.
const SPENT_PRIORITY: u8 = 4;

/// A thread that was ready this long without running is boosted.
pub const STARVED_MS: u64 = 4_000;
/// The priority of a boosted thread, and the one from which on threads get
/// no boost.
const BOOST_PRIORITY: u8 = 15;
/// How long a boosted thread runs before it is back at its own priority.
const BOOST_US: u64 = 2 * super::QUANTUM_US;
/// How many threads one look at the run queues may boost.
const BOOSTS_PER_SCAN: usize = 16;

/// `Thread::flags`: boosted because it starved.
pub(super) const BOOSTED: u8 = 1;
/// `Thread::flags`: running at its multimedia priority, so its time counts
/// against the processor's share.
pub(super) const MULTIMEDIA: u8 = 2;
/// `Thread::flags`: a multimedia thread whose share is used up.
const SPENT: u8 = 4;

/// Proof that [`KEY`] is held.
pub(super) struct Key(());
pub(super) static KEY: SpinLock<Key> = SpinLock::new(Key(()));

/// What a thread's priority is made of (behind [`KEY`]).
pub(super) struct Inputs {
    base: u8,
    /// 0: not a multimedia thread.
    multimedia: u8,
    /// The mutexes it holds that others wait for.
    held: Vec<*const RawMutex>,
    /// The mutex it waits for.
    waits_for: *const RawMutex,
}

impl Inputs {
    pub(super) fn new(base: u8) -> RacyCell<Self> {
        RacyCell::new(Self { base, multimedia: 0, held: Vec::new(), waits_for: null() })
    }
}

impl Thread {
    fn inputs<'a>(&'a self, _key: &'a mut Key) -> &'a mut Inputs {
        // SAFETY: `KEY` is held, and its one token is borrowed for as long
        // as the result lives.
        unsafe { &mut *self.inputs.get() }
    }

    /// Its priority without what waiting threads lend it.
    fn own_priority(&self, key: &mut Key) -> u8 {
        let i = self.inputs(key);
        if self.has(SPENT) {
            i.base.min(SPENT_PRIORITY)
        } else if self.has(MULTIMEDIA) {
            i.multimedia
        } else if self.has(BOOSTED) {
            i.base.max(BOOST_PRIORITY)
        } else {
            i.base
        }
    }

    /// The priority it runs at now.
    pub fn priority(&self) -> u8 {
        self.priority.load(Ordering::SeqCst)
    }

    /// The priority it was given, before boosts, inheritance and avrt.
    pub fn base_priority(&self) -> u8 {
        self.inputs(&mut KEY.lock()).base
    }

    /// Its priority as a multimedia thread, if it is one.
    pub fn multimedia(&self) -> Option<u8> {
        Some(self.inputs(&mut KEY.lock()).multimedia).filter(|&p| p != 0)
    }

    pub(super) fn has(&self, flag: u8) -> bool {
        self.flags.load(Ordering::SeqCst) & flag != 0
    }
}

// ------------------------------------------------------- changing it ----

/// Gives `t` a new base priority (0-31), whatever it is doing.
pub fn set_base_priority(t: &Thread, priority: u8) {
    assert!(priority <= super::MAX_PRIORITY, "priority {priority} out of range");
    let mut key = KEY.lock();
    t.inputs(&mut key).base = priority;
    update(&mut key, t);
}

/// Makes `t` a multimedia thread of `priority` (16-31) for a bounded share
/// of its processor (see [`MULTIMEDIA_SHARE_PERCENT`]), or an ordinary one
/// again.
pub fn set_multimedia(t: &Thread, priority: Option<u8>) {
    assert!(priority.is_none_or(|p| (16..=super::MAX_PRIORITY).contains(&p)), "{priority:?} is no multimedia priority");
    let mut key = KEY.lock();
    t.inputs(&mut key).multimedia = priority.unwrap_or(0);
    // A thread whose share is used up stays where it is until there is new
    // share, whatever it asks for meanwhile; leaving ends that too.
    set_flag(t, SPENT, priority.is_some() && t.has(SPENT));
    set_flag(t, MULTIMEDIA, priority.is_some() && !t.has(SPENT));
    update(&mut key, t);
    tell_cpu(t);
}

fn set_flag(t: &Thread, flag: u8, on: bool) {
    // Only written with `KEY` held.
    let f = t.flags.load(Ordering::Relaxed);
    t.flags.store(if on { f | flag } else { f & !flag }, Ordering::SeqCst);
}

/// Works out `t`'s priority again, and those of the holders it waits for.
fn update(key: &mut Key, t: &Thread) {
    let mut t = t;
    loop {
        let mut p = t.own_priority(key);
        for i in 0..t.inputs(key).held.len() {
            let m = t.inputs(key).held[i];
            // SAFETY: a mutex on this list is held by `t`, so it exists.
            p = p.max(unsafe { &*m }.top_waiter(key));
        }
        if p == t.priority() {
            return;
        }
        apply(t, p);
        let m = t.inputs(key).waits_for;
        // SAFETY: a mutex somebody waits for exists, and so does its holder;
        // it cannot let go while there are waiters without `KEY`.
        match unsafe { m.as_ref().and_then(|m| m.owner().as_ref()) } {
            Some(owner) => t = owner,
            None => return,
        }
    }
}

/// Puts a new priority into effect.
fn apply(t: &Thread, priority: u8) {
    t.priority.store(priority, Ordering::SeqCst);
    // Queued: into the level it belongs to now, on the CPU that suits it.
    while let Some(cpu) = percpu::get(t.queued_on.load(Ordering::SeqCst)) {
        let mut rq = cpu.sched.rq.lock();
        // Else it was taken from there meanwhile: look again.
        if t.queued_on.load(Ordering::Relaxed) == cpu.index {
            let moved = rq.remove(t);
            cpu.sched.publish(&rq);
            drop(rq);
            enqueue_moved(moved);
            return;
        }
    }
    tell_cpu(t);
}

/// Has the CPU that runs `t`, if one does, look at its priority again.
fn tell_cpu(t: &Thread) {
    if !t.on_cpu.load(Ordering::SeqCst) {
        return;
    }
    let me = percpu::this();
    match percpu::get(t.last_cpu()) {
        Some(cpu) if cpu.index == me.index => {
            if refresh_current(me) {
                apic::send_self_ipi(vectors::RESCHEDULE);
            }
        }
        Some(cpu) => apic::send_ipi(cpu.apic_id, vectors::RESCHEDULE),
        None => {}
    }
}

// ------------------------------------------------------- inheritance ----

/// `t` waits for `m`: its holder runs at least at `t`'s priority from now.
pub(super) fn wait_for(key: &mut Key, t: &Thread, m: &RawMutex) {
    t.inputs(key).waits_for = m;
    // SAFETY: as in `update`.
    if let Some(owner) = unsafe { m.owner().as_ref() } {
        update(key, owner);
    }
}

/// `t` now holds `m`; `contended`: others wait for it.
pub(super) fn took(key: &mut Key, t: &Thread, m: &RawMutex, contended: bool) {
    t.inputs(key).waits_for = null();
    if contended {
        contend(key, t, m);
        update(key, t);
    }
}

/// `m`, which `t` holds, has its first waiter.
pub(super) fn contend(key: &mut Key, t: &Thread, m: &RawMutex) {
    t.inputs(key).held.push(m);
}

/// `t` no longer holds `m`, which others wait for.
pub(super) fn let_go(key: &mut Key, t: &Thread, m: &RawMutex) {
    t.inputs(key).held.retain(|&h| !core::ptr::eq(h, m));
    update(key, t);
}

// ------------------------------------------------------ starved threads ----

/// Boosts threads that have been ready for [`STARVED_MS`] without running,
/// so that one that holds something others need gets on, whatever hogs run
/// above it.
fn boost_starved() {
    let limit = time::us_to_ticks(STARVED_MS * 1000);
    let mut starved: Vec<Arc<Thread>> = Vec::with_capacity(BOOSTS_PER_SCAN);
    for cpu in percpu::online().filter(|c| c.sched.ready_count() != 0) {
        let now = cpu::rdtsc();
        let rq = cpu.sched.rq.lock();
        let waiting = rq.below(BOOST_PRIORITY).filter(|t| now.saturating_sub(t.ready_since.load(Ordering::Relaxed)) >= limit);
        starved.extend(waiting.take(BOOSTS_PER_SCAN - starved.len()).cloned());
    }
    for t in starved {
        let mut key = KEY.lock();
        // It may have run since; then the boost is only 6 ms it did not need.
        t.boost_end.store(t.run_time() + time::us_to_ticks(BOOST_US), Ordering::Relaxed);
        set_flag(&t, BOOSTED, true);
        update(&mut key, &t);
        tell_cpu(&t);
    }
}

/// The thread that looks for starved ones, above everything they starve
/// behind (as Windows's balance set manager is).
pub(super) fn start_balancer() {
    super::spawn_with("balancer", 17, None, || loop {
        super::sleep_ms(1000);
        boost_starved();
    });
}

/// TSC when the running thread's boost ends (it began to run at
/// `slice_start`); `u64::MAX` without one.
pub(super) fn boost_deadline(t: &Thread) -> u64 {
    if !t.has(BOOSTED) {
        return u64::MAX;
    }
    let left = t.boost_end.load(Ordering::Relaxed).saturating_sub(t.run_tsc.load(Ordering::Relaxed));
    t.slice_start.load(Ordering::Relaxed).saturating_add(left)
}

// ---------------------------------------------------- multimedia's share ----

/// One CPU's account of the time multimedia threads ran in this period.
/// Written by its CPU only, with interrupts off.
pub(super) struct Share {
    /// Since when a multimedia thread has been running; 0: none is.
    since: AtomicU64,
    /// Time used up to then and not paid for: each period that begins pays
    /// for one [`budget`].
    used: AtomicU64,
    period_end: AtomicU64,
    /// Threads that wait for new share, and when there is some
    /// (`u64::MAX`: none). The list changes with [`KEY`] held.
    spent: SpinLock<Vec<Arc<Thread>>>,
    refill_at: AtomicU64,
}

fn period() -> u64 {
    time::us_to_ticks(MULTIMEDIA_PERIOD_US)
}

fn budget() -> u64 {
    period() * MULTIMEDIA_SHARE_PERCENT / 100
}

impl Share {
    pub(super) const fn new() -> Self {
        Self {
            since: AtomicU64::new(0),
            used: AtomicU64::new(0),
            period_end: AtomicU64::new(0),
            spent: SpinLock::new(Vec::new()),
            refill_at: AtomicU64::new(u64::MAX),
        }
    }

    /// Counts the time up to `now`, and says whether what runs from now on
    /// is a multimedia thread.
    pub(super) fn switch(&self, multimedia: bool, now: u64) {
        let since = self.since.load(Ordering::Relaxed);
        if since == 0 && !multimedia {
            return;
        }
        let ran = if since == 0 { 0 } else { now.saturating_sub(since) };
        let (used, mut end) = self.at(now, ran);
        if since == 0 && used == 0 && now >= self.period_end.load(Ordering::Relaxed) {
            // Nothing ran and nothing is owed: a period starts now.
            end = now + period();
        }
        self.used.store(used.min(MOST_OWED * budget()), Ordering::Relaxed);
        self.period_end.store(end, Ordering::Relaxed);
        self.since.store(if multimedia { now } else { 0 }, Ordering::Relaxed);
    }

    /// What is used at `now`, with `ran` more than was counted, and when the
    /// period that `now` is in ends.
    fn at(&self, now: u64, ran: u64) -> (u64, u64) {
        let (used, end) = (self.used.load(Ordering::Relaxed) + ran, self.period_end.load(Ordering::Relaxed));
        if now < end {
            return (used, end);
        }
        let begun = (now - end) / period() + 1;
        (used.saturating_sub(begun * budget()), end + begun * period())
    }

    /// None while multimedia threads may run as such, else when they may
    /// again: at the start of the first period with some share left.
    fn spent_until(&self, now: u64) -> Option<u64> {
        let (used, end) = self.at(now, 0);
        let owed = used / budget();
        (owed != 0).then(|| end + (owed - 1) * period())
    }

    /// When the CPU has to look at the share again.
    pub(super) fn deadline(&self) -> u64 {
        let refill = self.refill_at.load(Ordering::Relaxed);
        match self.since.load(Ordering::Relaxed) {
            0 => refill,
            since => refill.min(since + budget().saturating_sub(self.used.load(Ordering::Relaxed))),
        }
    }
}

/// True if `t`, about to run on `cpu`, has to do so without its multimedia
/// priority: the share is used up. It has its lower priority then, until
/// there is share again. The CPU's own, interrupts off, no run queue locked.
pub(super) fn out_of_share(cpu: &PerCpu, t: &Arc<Thread>) -> bool {
    let s = &cpu.sched.share;
    if !t.has(MULTIMEDIA) {
        return false;
    }
    let Some(until) = s.spent_until(cpu::rdtsc()) else { return false };
    let mut key = KEY.lock();
    if !t.has(MULTIMEDIA) {
        return false;
    }
    set_flag(t, MULTIMEDIA, false);
    set_flag(t, SPENT, true);
    s.spent.lock().push(t.clone());
    s.refill_at.store(until, Ordering::Relaxed);
    update(&mut key, t);
    tell_cpu(t);
    true
}

/// The running thread `me` is about to end: no list keeps it, as its last
/// reference must not be dropped by the timer.
pub(super) fn thread_ended(me: &Thread) {
    if me.flags.load(Ordering::Relaxed) & (MULTIMEDIA | SPENT) == 0 {
        return;
    }
    set_multimedia(me, None);
    let _key = KEY.lock();
    for cpu in percpu::online() {
        cpu.sched.share.spent.lock().retain(|t| !core::ptr::eq(Arc::as_ptr(t), me));
    }
}

/// Ends what has run out for the running thread `cur`: its boost, or its
/// processor's multimedia share.
pub(super) fn expire(cpu: &PerCpu, cur: &Arc<Thread>) {
    if cur.flags.load(Ordering::Relaxed) == 0 {
        return;
    }
    let now = cpu::rdtsc();
    if boost_deadline(cur) <= now {
        let mut key = KEY.lock();
        set_flag(cur, BOOSTED, false);
        update(&mut key, cur);
    }
    if cur.has(MULTIMEDIA) {
        cpu.sched.share.switch(true, now);
        out_of_share(cpu, cur);
    }
}

/// The timer's part: new share gives the threads that wait for it their
/// priorities back; true if the running thread's time as `expire` counts it
/// is over.
pub(super) fn on_timer(s: &CpuSched, cur: &Thread, now: u64) -> bool {
    if s.share.refill_at.load(Ordering::Relaxed) <= now {
        s.share.refill_at.store(u64::MAX, Ordering::Relaxed);
        // The references go before the lock does, so none is a thread's last
        // (see `thread_ended`).
        let mut key = KEY.lock();
        let waited = core::mem::take(&mut *s.share.spent.lock());
        for t in &waited {
            if t.has(SPENT) {
                set_flag(t, SPENT, false);
                set_flag(t, MULTIMEDIA, true);
                update(&mut key, t);
                tell_cpu(t);
            }
        }
        drop(waited);
        drop(key);
    }
    if cur.has(MULTIMEDIA) {
        s.share.switch(true, now);
        if s.share.spent_until(now).is_some() {
            return true;
        }
    }
    boost_deadline(cur) <= now
}
