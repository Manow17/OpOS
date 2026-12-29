//! What decides a thread's priority, and changing it at any moment.
//!
//! A thread runs at the highest of
//! * its own priority: the base (`set_base_priority`), 15 while it is
//!   boosted because it starved, or its multimedia priority
//!   (`set_multimedia`) while its processor still has share for it. The base
//!   itself counts for less or more while a game runs (`set_standing`);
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
use super::thread::NOWHERE;
use super::{CpuSched, State, Thread, enqueue_moved, passes_over, percpu, refresh_current};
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
/// How long a starved thread runs boosted before it is back at its own
/// priority.
const BOOST_US: u64 = 2 * super::QUANTUM_US;
/// After this time a boost also ends when the thread goes to sleep: one that
/// hardly runs would keep it for seconds. (Not at once: one that sleeps
/// between its work would get next to nothing.)
const BOOST_LASTS_US: u64 = 10 * super::QUANTUM_US;
/// `Thread::boost_until` of one that did not run since its boost.
const NOT_RUN: u64 = 0;
/// How many threads one look at the run queues may boost.
const BOOSTS_PER_SCAN: usize = 16;

/// `Thread::flags`: boosted because it starved.
pub(super) const BOOSTED: u8 = 1;
/// `Thread::flags`: running at its multimedia priority, so its time counts
/// against the processor's share.
pub(super) const MULTIMEDIA: u8 = 2;
/// `Thread::flags`: a multimedia thread whose share is used up.
const SPENT: u8 = 4;
/// `Thread::flags`: its [`Standing`], none for `Own`.
const LIGHT: u8 = 8;
const LOWERED: u8 = 16;
const LIFTED: u8 = 32;
const SOUNDS: u8 = 64;
const OPENING: u8 = 128;
const STANDINGS: u8 = LIGHT | LOWERED | LIFTED | SOUNDS | OPENING;

/// What a thread's base priority counts for while a game runs (see
/// [`Favour`](super::Favour)).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    Own,
    /// As it is, but the thread may be boosted early.
    Light,
    /// Less than any ordinary priority, in the same order.
    Lowered,
    /// At least a service's.
    Lifted,
    /// At least a boosted thread's: level with the busiest program.
    Opening,
    /// It feeds a sound: as a multimedia thread of a service's priority,
    /// with those threads' bounded share.
    Sounds,
}

impl Standing {
    fn flag(self) -> u8 {
        match self {
            Standing::Own => 0,
            Standing::Light => LIGHT,
            Standing::Lowered => LOWERED,
            Standing::Lifted => LIFTED,
            Standing::Opening => OPENING,
            Standing::Sounds => SOUNDS,
        }
    }

    fn of(self, base: u8) -> u8 {
        match self {
            Standing::Own | Standing::Light | Standing::Sounds => base,
            Standing::Lowered => match base {
                0..=4 => base.min(1),
                5..=7 => 2,
                _ => 3,
            },
            Standing::Lifted => base.max(super::SERVICE_PRIORITY),
            Standing::Opening => base.max(BOOST_PRIORITY),
        }
    }
}

/// Proof that [`KEY`] is held.
pub(super) struct Key(());
pub(super) static KEY: SpinLock<Key> = SpinLock::new(Key(()));

/// What a thread's priority is made of (behind [`KEY`]).
pub(super) struct Inputs {
    base: u8,
    /// 0: not a multimedia thread.
    multimedia: u8,
    /// It is about to end, and gets no share any more.
    ended: bool,
    /// The mutexes it holds that others wait for.
    held: Vec<*const RawMutex>,
    /// The mutex it waits for, and since when (TSC).
    waits_for: *const RawMutex,
    waits_since: u64,
}

impl Inputs {
    pub(super) fn new(base: u8) -> RacyCell<Self> {
        RacyCell::new(Self { base, multimedia: 0, ended: false, held: Vec::new(), waits_for: null(), waits_since: 0 })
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
        let base = self.standing().of(i.base);
        if self.has(SPENT) {
            base.min(SPENT_PRIORITY)
        } else if self.has(MULTIMEDIA) {
            i.multimedia.max(super::SERVICE_PRIORITY)
        } else if self.has(BOOSTED) {
            base.max(BOOST_PRIORITY)
        } else {
            base
        }
    }

    pub fn standing(&self) -> Standing {
        match self.flags.load(Ordering::SeqCst) & STANDINGS {
            0 => Standing::Own,
            LIGHT => Standing::Light,
            LOWERED => Standing::Lowered,
            SOUNDS => Standing::Sounds,
            OPENING => Standing::Opening,
            _ => Standing::Lifted,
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
    share_or_not(&mut key, t);
    tell_cpu(t);
}

/// Notes whether `t` has a part in the share, and works out its priority.
fn share_or_not(key: &mut Key, t: &Thread) {
    let i = t.inputs(key);
    let shares = !i.ended && (i.multimedia != 0 || t.standing() == Standing::Sounds);
    // A thread whose share is used up stays where it is until there is new
    // share, whatever it asks for meanwhile; leaving ends that too. No list
    // keeps it then: the timer must not drop a thread's last reference. (The
    // caller has another.)
    if !shares && t.has(SPENT) {
        set_flag(t, SPENT, false);
        percpu::online().for_each(|c| c.sched.share.spent.lock().retain(|s| !core::ptr::eq(Arc::as_ptr(s), t)));
    }
    set_flag(t, MULTIMEDIA, shares && !t.has(SPENT));
    update(key, t);
}

/// Has `t`'s base priority count for more or less from now on.
pub fn set_standing(t: &Thread, standing: Standing) {
    if t.standing() == standing {
        return;
    }
    let mut key = KEY.lock();
    let sounds = t.standing() == Standing::Sounds || standing == Standing::Sounds;
    let others = t.flags.load(Ordering::Relaxed) & !STANDINGS;
    t.flags.store(others | standing.flag(), Ordering::SeqCst);
    share_or_not(&mut key, t);
    if sounds {
        tell_cpu(t); // its time counts, or does no more
    }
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
    if !queue_again(t, false) {
        tell_cpu(t);
    }
}

/// Queues `t` again if it is queued, `elsewhere` on another CPU if there is
/// one. False if it is not.
fn queue_again(t: &Thread, elsewhere: bool) -> bool {
    while let Some(cpu) = percpu::get(t.queued_on.load(Ordering::SeqCst)) {
        let mut rq = cpu.sched.rq.lock();
        // Else it was taken from there meanwhile: look again.
        if t.queued_on.load(Ordering::Relaxed) == cpu.index {
            let moved = rq.remove(t);
            cpu.sched.publish(&rq);
            drop(rq);
            enqueue_moved(moved, if elsewhere { cpu.index } else { NOWHERE });
            return true;
        }
    }
    false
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
    let i = t.inputs(key);
    // (Woken and too late it goes on waiting.)
    if i.waits_for.is_null() {
        i.waits_since = cpu::rdtsc();
    }
    i.waits_for = m;
    // SAFETY: as in `update`.
    if let Some(owner) = unsafe { m.owner().as_ref() } {
        update(key, owner);
    }
}

/// For how long (TSC) `t` has been waiting for a mutex.
pub(super) fn waited(key: &mut Key, t: &Thread) -> u64 {
    let i = t.inputs(key);
    if i.waits_for.is_null() { 0 } else { cpu::rdtsc().saturating_sub(i.waits_since) }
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
/// above it. Those no boost can lift go to another CPU if theirs does not
/// come to them. So long may a thread wait for a mutex too: those with more
/// priority get it first, time and again.
fn boost_starved() {
    let limit = time::us_to_ticks(STARVED_MS * 1000);
    let mut starved: Vec<Arc<Thread>> = Vec::with_capacity(BOOSTS_PER_SCAN);
    let mut stuck: Vec<Arc<Thread>> = Vec::with_capacity(BOOSTS_PER_SCAN);
    for cpu in percpu::online().filter(|c| c.sched.ready_count() != 0) {
        let now = cpu::rdtsc();
        let rq = cpu.sched.rq.lock();
        let waited = |t: &&Arc<Thread>| now.saturating_sub(t.ready_since.load(Ordering::Relaxed)) >= limit;
        starved.extend(rq.below(BOOST_PRIORITY).filter(waited).take(BOOSTS_PER_SCAN - starved.len()).cloned());
        let above = rq.unpinned_from(BOOST_PRIORITY).filter(waited).filter(|t| passes_over(cpu, t.priority(), now));
        stuck.extend(above.take(BOOSTS_PER_SCAN - stuck.len()).cloned());
    }
    let shut_out = |t: &&Arc<Thread>| t.priority() < BOOST_PRIORITY && waited(&mut KEY.lock(), t) >= limit;
    super::threads().iter().filter(shut_out).take(BOOSTS_PER_SCAN).for_each(|t| boost(t, BOOST_US));
    starved.iter().for_each(|t| boost(t, BOOST_US));
    stuck.iter().for_each(|t| move_on(t));
}

/// Lifts `t` above every program until it has run for `us`, or sleeps
/// [`BOOST_LASTS_US`] after it first ran.
fn boost(t: &Thread, us: u64) {
    let mut key = KEY.lock();
    // It may have run since it was chosen; then it did not need the boost.
    t.boost_end.store(t.run_time() + time::us_to_ticks(us), Ordering::Relaxed);
    // (Many are boosted at once: it may wait for its turn longer than that.)
    t.boost_until.store(NOT_RUN, Ordering::Relaxed);
    set_flag(t, BOOSTED, true);
    update(&mut key, t);
    tell_cpu(t);
}

/// Has another CPU run `t`, if it still waits.
fn move_on(t: &Thread) {
    let _key = KEY.lock();
    queue_again(t, true);
}

/// Boosts the threads [`Favour`](super::Favour) holds back that have been
/// ready for `limit_us` without running, for one time slice each: the `most`
/// that wait longest. One that has its boost already, on a CPU that does not
/// come to it, goes to another. How many it were.
pub(super) fn boost_held_back(limit_us: u64, most: usize) -> usize {
    let limit = time::us_to_ticks(limit_us);
    let mut late: Vec<(u64, Arc<Thread>)> = Vec::with_capacity(most);
    for cpu in percpu::online().filter(|c| c.sched.ready_count() != 0) {
        let now = cpu::rdtsc();
        let mut here: Vec<(u64, &Arc<Thread>)> = Vec::with_capacity(most + 1);
        let mut kept: Vec<(u64, Arc<Thread>)> = Vec::with_capacity(most);
        {
            let rq = cpu.sched.rq.lock();
            let stuck = rq.unpinned_from(BOOST_PRIORITY).filter(|t| t.has(BOOSTED) && passes_over(cpu, t.priority(), now));
            for t in rq.below(BOOST_PRIORITY).chain(stuck).filter(|t| t.has(LIGHT | LOWERED)) {
                let since = t.ready_since.load(Ordering::Relaxed);
                let at = here.partition_point(|l| l.0 <= since);
                if now.saturating_sub(since) >= limit && at < most {
                    here.insert(at, (since, t));
                    here.truncate(most);
                }
            }
            kept.extend(here.iter().map(|&(since, t)| (since, t.clone())));
        }
        late.append(&mut kept);
    }
    // (Dropped here, with no lock held: any may be a thread's last reference.)
    late.sort_unstable_by_key(|l| l.0);
    late.truncate(most);
    for (_, t) in &late {
        if t.has(BOOSTED) { move_on(t) } else { boost(t, super::QUANTUM_US) }
    }
    late.len()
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
    /// (`u64::MAX`: none). The list changes with [`KEY`] held, and has a
    /// thread as long as that is [`SPENT`].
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

/// In how many lists of threads without share `t` is (for the self-tests).
pub fn listed(t: &Thread) -> usize {
    let _key = KEY.lock();
    percpu::online().map(|c| c.sched.share.spent.lock().iter().filter(|s| core::ptr::eq(Arc::as_ptr(s), t)).count()).sum()
}

/// The running thread `me` is about to end: it gets no share any more, and no
/// list keeps it.
pub(super) fn thread_ended(me: &Thread) {
    let mut key = KEY.lock();
    me.inputs(&mut key).ended = true;
    if me.has(MULTIMEDIA | SPENT) {
        share_or_not(&mut key, me);
        tell_cpu(me);
    }
}

/// Ends what has run out for the running thread `cur`: its boost, or its
/// processor's multimedia share.
pub(super) fn expire(cpu: &PerCpu, cur: &Arc<Thread>) {
    if !cur.has(BOOSTED | MULTIMEDIA | LOWERED) {
        return;
    }
    if cur.has(LOWERED) {
        cur.count_wait();
    }
    let now = cpu::rdtsc();
    if cur.has(BOOSTED) {
        let mut key = KEY.lock();
        if cur.boost_until.load(Ordering::Relaxed) == NOT_RUN {
            cur.boost_until.store(cur.slice_start.load(Ordering::Relaxed) + time::us_to_ticks(BOOST_LASTS_US), Ordering::Relaxed);
        }
        let sleeps = cur.state() != State::Running && cur.inputs(&mut key).waits_for.is_null();
        // (Who waits for a mutex lends the boost to its holder.)
        if boost_deadline(cur) <= now || sleeps && cur.boost_until.load(Ordering::Relaxed) <= now {
            set_flag(cur, BOOSTED, false);
            update(&mut key, cur);
        }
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
        // (see `share_or_not`).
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
