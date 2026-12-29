//! Self-tests for thread priorities (Phase 7): changes at any moment, what a
//! mutex's holder inherits, the starved threads' boost and the multimedia
//! threads' share of each processor.
//!
//! The emulator's processors may stand still for tens of milliseconds when
//! the host is busy. So nothing here depends on one short time: a test waits
//! for a state that lasts, or counts how many of several rounds were right.

use super::{TestResult, Tests, last_cpu};
use crate::arch::cpu;
use crate::percpu;
use crate::sched::{self, Mutex, Semaphore, State, Thread, bench};
use crate::sync::SpinLock;
use crate::time;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::SeqCst};

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

pub const TESTS: Tests = &[
    ("wake_latency_under_load", wake_latency_under_load),
    ("mutex_holder_inherits_priority", mutex_holder_inherits_priority),
    ("mutex_inheritance_chains", mutex_inheritance_chains),
    ("priority_changes_take_effect", priority_changes_take_effect),
    ("priority_changes_stress", priority_changes_stress),
    ("starved_threads_are_boosted", starved_threads_are_boosted),
    ("starved_threads_change_processors", starved_threads_change_processors),
    ("starved_threads_get_a_mutex", starved_threads_get_a_mutex),
    ("mutex_is_handed_over", mutex_is_handed_over),
    ("multimedia_share_is_limited", multimedia_share_is_limited),
    ("multimedia_share_with_late_interrupts", multimedia_share_with_late_interrupts),
    ("multimedia_threads_leave_the_list", multimedia_threads_leave_the_list),
    ("multimedia_threads_light_and_alone", multimedia_threads_light_and_alone),
];

/// Where a test's own thread runs: above everything it starts.
const DRIVER: u8 = 28;
/// How long (ms) something that happens at once may take on a busy host.
const SOON: u64 = 2_000;
/// For what must already be so.
const NOW: u64 = 0;

pub(super) fn ms(n: u64) -> u64 {
    time::us_to_ticks(n * 1000)
}

/// Runs a test on a thread the hogs cannot keep from its processor.
pub(super) fn from_above(f: fn() -> TestResult) -> TestResult {
    let result = Arc::new(SpinLock::new(Ok(())));
    let r = result.clone();
    sched::spawn_with("driver", DRIVER, None, move || {
        let v = f();
        *r.lock() = v;
    })
    .join();
    core::mem::replace(&mut *result.lock(), Ok(()))
}

/// Waits until `cond` holds, at most `within` ms.
pub(super) fn eventually(within: u64, cond: impl Fn() -> bool) -> bool {
    let end = cpu::rdtsc() + ms(within);
    while cpu::rdtsc() < end {
        if cond() {
            return true;
        }
        sched::sleep_us(200);
    }
    cond()
}

pub(super) fn soon(cond: impl Fn() -> bool) -> bool {
    eventually(SOON, cond)
}

pub(super) fn runs_at(t: &Thread, priority: u8, within: u64, when: &str) -> TestResult {
    check!(eventually(within, || t.priority() == priority), "{when}: {} runs at {}, not at {priority}", t.name, t.priority());
    Ok(())
}

pub(super) fn gets_to(t: &Thread, state: State) -> TestResult {
    check!(soon(|| t.state() == state), "{} is {}, not {}", t.name, t.state().name(), state.name());
    Ok(())
}

/// Tells a test's threads when to stop: when the test says so, or when its
/// time is up.
#[derive(Clone)]
pub(super) struct Run {
    stop: Arc<AtomicBool>,
    end: u64,
}

impl Run {
    pub(super) fn going(&self) -> bool {
        !self.stop.load(SeqCst) && cpu::rdtsc() < self.end
    }

    /// Keeps the processor busy to the end.
    pub(super) fn spin(&self) {
        while self.going() {
            core::hint::spin_loop();
        }
    }

    /// Looks for `cond` again and again, which takes a processor each time,
    /// but not all of it.
    pub(super) fn wait_until(&self, cond: impl Fn() -> bool) {
        while self.going() && !cond() {
            sched::sleep_us(200);
        }
    }
}

/// The threads of one case. They are stopped and waited for when it ends,
/// also when a check fails.
pub(super) struct Crew {
    pub(super) run: Run,
    threads: Vec<Arc<Thread>>,
}

impl Crew {
    pub(super) fn new(limit_ms: u64) -> Self {
        Self { run: Run { stop: Arc::new(AtomicBool::new(false)), end: cpu::rdtsc() + ms(limit_ms) }, threads: Vec::new() }
    }

    pub(super) fn add(&mut self, name: &str, priority: u8, pin: Option<usize>, f: impl FnOnce(&Run) + Send + 'static) -> Arc<Thread> {
        let run = self.run.clone();
        let t = sched::spawn_with(name, priority, pin, move || f(&run));
        self.threads.push(t.clone());
        t
    }

    /// A thread that never gives up its processor.
    pub(super) fn hog(&mut self, priority: u8, pin: Option<usize>) -> Arc<Thread> {
        self.add("hog", priority, pin, |run| run.spin())
    }

    /// A thread that takes `locks` one after the other and lets go of one at
    /// each [`Holder::step`], in `order`, if it gets a processor for it.
    fn holder(&mut self, name: &str, priority: u8, pin: Option<usize>, locks: &[&Arc<Mutex<()>>], order: Vec<usize>) -> Holder {
        let locks: Vec<_> = locks.iter().map(|&m| m.clone()).collect();
        let (held, steps) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (h, s) = (held.clone(), steps.clone());
        let t = self.add(name, priority, pin, move |run| {
            let mut guards = Vec::new();
            for m in &locks {
                guards.push(Some(m.lock()));
                h.fetch_add(1, SeqCst);
            }
            for (i, &k) in order.iter().enumerate() {
                run.wait_until(|| s.load(SeqCst) > i);
                guards[k] = None;
                h.fetch_sub(1, SeqCst);
            }
            // Stays, so that its priority can be looked at.
            run.wait_until(|| false);
        });
        Holder { t, held, steps }
    }

    /// Stops the threads and waits for them; an error if one does not end
    /// (it is left behind then, which is better than a run that hangs).
    pub(super) fn finish(&mut self) -> TestResult {
        self.run.stop.store(true, SeqCst);
        let threads = core::mem::take(&mut self.threads);
        let alive = |t: &&Arc<Thread>| t.state() != State::Dead;
        if eventually(5_000, || !threads.iter().any(|t| alive(&t))) {
            return Ok(());
        }
        let left: Vec<String> = threads.iter().filter(alive).map(|t| format!("{} at {} ({})", t.name, t.priority(), t.state().name())).collect();
        Err(format!("threads that never ended: {left:?}"))
    }
}

impl Drop for Crew {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

struct Holder {
    t: Arc<Thread>,
    held: Arc<AtomicUsize>,
    steps: Arc<AtomicUsize>,
}

impl Holder {
    fn step(&self) {
        self.steps.fetch_add(1, SeqCst);
    }

    fn holds(&self, n: usize) -> TestResult {
        check!(soon(|| self.held.load(SeqCst) == n), "{} holds {} locks, not {n} ({})", self.t.name, self.held.load(SeqCst), self.t.state().name());
        Ok(())
    }
}

// ------------------------------------------------------------- latency ----

/// A thread at 24 runs soon after it is woken, whatever hogs at 8 and 15
/// fill every processor.
fn wake_latency_under_load() -> TestResult {
    const WAKES: usize = 200;
    from_above(|| {
        for load in ["idle", "hogs", "hogs_pinned"] {
            let mut crew = Crew::new(20_000);
            if load != "idle" {
                for priority in [15, 8] {
                    for p in percpu::online() {
                        crew.hog(priority, (load == "hogs_pinned").then_some(p.index));
                    }
                }
                check!(soon(|| percpu::online().all(|p| !p.sched.is_idle())), "{load}: a processor stays idle");
            }
            // A round the host disturbed is repeated.
            let good = |l: &bench::Latency| l.avg_ns < 2_000_000 && l.max_ns < 50_000_000;
            let measure = || bench::wake_latency_at(None, None, 24, WAKES);
            let mut l = measure();
            for _ in 0..4 {
                if good(&l) {
                    break;
                }
                l = measure();
            }
            crew.finish()?;
            let us = |ns: u64| ns as f64 / 1000.0;
            kprintln!("OPOS-METRIC wake_latency priority=24 load={load} min_us={:.1} avg_us={:.1} max_us={:.1}", us(l.min_ns), us(l.avg_ns), us(l.max_ns));
            check!(l.samples == WAKES, "{load}: {} of {WAKES} wake-ups measured", l.samples);
            check!(good(&l), "{load}: a thread at 24 ran {:.1} us after it was woken, {:.1} us at worst", us(l.avg_ns), us(l.max_ns));
        }
        Ok(())
    })
}

// --------------------------------------------------------- inheritance ----

/// A holder at 4 behind a hog at 10 on the same processor: a waiter at 20
/// (there, or on another processor) lifts it over the hog.
fn mutex_holder_inherits_priority() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        for waiter_cpu in [cpu, 0] {
            let m = Arc::new(Mutex::new(()));
            let mut crew = Crew::new(20_000);
            let low = crew.holder("low", 4, Some(cpu), &[&m], vec![0]);
            low.holds(1)?;
            let hog = crew.hog(10, Some(cpu));
            gets_to(&hog, State::Running)?;
            runs_at(&low.t, 4, NOW, "nobody waits")?;
            let high = crew.holder("high", 20, Some(waiter_cpu), &[&m], vec![0]);
            runs_at(&low.t, 20, SOON, "a thread at 20 waits")?;
            check!(low.t.base_priority() == 4, "inheriting changed the base priority to {}", low.t.base_priority());
            low.step();
            // The hog goes on for 20 s: without inheritance this fails.
            high.holds(1)?;
            runs_at(&low.t, 4, SOON, "the mutex is released")?;
            gets_to(&low.t, State::Ready)?;
            gets_to(&hog, State::Running)?;
            crew.finish()?;
        }
        Ok(())
    })
}

/// What passes along a chain of holders and through a waiter's changes, what
/// is left when one of two mutexes is released, who is woken first.
fn mutex_inheritance_chains() -> TestResult {
    from_above(|| {
        chain_of_three()?;
        for first in [0, 1] {
            two_mutexes_released(first).map_err(|e| format!("mutex {first} released first: {e}"))?;
        }
        best_waiter_first()
    })
}

/// `a` waits for `b`'s mutex, `b` for `c`'s, and `c` is behind a hog.
fn chain_of_three() -> TestResult {
    let cpu = last_cpu();
    let (outer, inner) = (Arc::new(Mutex::new(())), Arc::new(Mutex::new(())));
    let mut crew = Crew::new(30_000);
    let c = crew.holder("c", 4, Some(cpu), &[&inner], vec![0]);
    c.holds(1)?;
    crew.hog(10, Some(cpu));
    let b = crew.holder("b", 6, None, &[&outer, &inner], vec![1, 0]);
    runs_at(&c.t, 6, SOON, "b waits")?;
    let a = crew.holder("a", 20, None, &[&outer], vec![0]);
    let both = |priority, within, when: &str| {
        runs_at(&b.t, priority, within, when)?;
        runs_at(&c.t, priority, within, when)
    };
    both(20, SOON, "a waits at 20")?;
    for p in [26, 12, 20] {
        sched::set_base_priority(&a.t, p);
        runs_at(&a.t, p, NOW, "a itself")?;
        both(p, NOW, "a, waiting, moved")?;
    }
    // Below what they have themselves.
    sched::set_base_priority(&a.t, 2);
    both(6, NOW, "a, waiting, went to 2")?;
    sched::set_multimedia(&a.t, Some(25));
    both(25, NOW, "a, waiting, became a multimedia thread")?;
    sched::set_multimedia(&a.t, None);
    both(6, NOW, "a, waiting, is no multimedia thread any more")?;
    // A holder's own change, above and below what it inherits.
    sched::set_base_priority(&c.t, 22);
    runs_at(&c.t, 22, NOW, "c went to 22")?;
    runs_at(&b.t, 6, NOW, "c, for which b waits, went to 22")?;
    sched::set_base_priority(&c.t, 4);
    runs_at(&c.t, 6, NOW, "c is back at 4 while b waits")?;
    sched::set_base_priority(&a.t, 20);
    both(20, NOW, "a, waiting, is back at 20")?;
    // A wake-up that is not the mutex's (an APC's, a resume's).
    sched::wake(&a.t);
    gets_to(&a.t, State::Blocked)?;
    both(20, SOON, "a was woken and waits again")?;

    c.step();
    b.holds(2)?;
    runs_at(&c.t, 4, SOON, "c released its mutex")?;
    runs_at(&b.t, 20, NOW, "b got c's mutex")?;
    b.step();
    b.holds(1)?;
    runs_at(&b.t, 20, NOW, "b released the mutex nobody waits for")?;
    b.step();
    a.holds(1)?;
    runs_at(&b.t, 6, SOON, "b released both")?;
    runs_at(&a.t, 20, NOW, "a got its mutex")?;
    crew.finish()
}

/// A thread at 4 holds two mutexes, one wanted at 12 and one at 20, and
/// releases number `first` first.
fn two_mutexes_released(first: usize) -> TestResult {
    let cpu = last_cpu();
    let locks = [Arc::new(Mutex::new(())), Arc::new(Mutex::new(()))];
    let mut crew = Crew::new(20_000);
    let low = crew.holder("low", 4, Some(cpu), &[&locks[0], &locks[1]], vec![first, 1 - first]);
    low.holds(2)?;
    crew.hog(10, Some(cpu));
    let waiters = [crew.holder("w12", 12, None, &[&locks[0]], vec![0]), crew.holder("w20", 20, None, &[&locks[1]], vec![0])];
    for w in &waiters {
        gets_to(&w.t, State::Blocked)?;
    }
    runs_at(&low.t, 20, SOON, "both wait")?;
    low.step();
    waiters[first].holds(1)?;
    runs_at(&low.t, [20, 12][first], SOON, "one still waits")?;
    low.step();
    waiters[1 - first].holds(1)?;
    runs_at(&low.t, 4, SOON, "nobody waits any more")?;
    crew.finish()
}

/// A mutex taken by `try_lock` passes priorities on too, and goes to its
/// waiters in the order of their priorities, not of their arrival.
fn best_waiter_first() -> TestResult {
    let m = Arc::new(Mutex::new(()));
    let (got, release) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let turns = Arc::new(SpinLock::new(Vec::new()));
    let mut crew = Crew::new(20_000);
    let holder = {
        let (m, got, release) = (m.clone(), got.clone(), release.clone());
        crew.add("try-holder", 4, None, move |run| {
            let guard = m.try_lock();
            got.store(guard.is_some(), SeqCst);
            run.wait_until(|| release.load(SeqCst));
            drop(guard);
            run.wait_until(|| false);
        })
    };
    check!(soon(|| got.load(SeqCst)), "try_lock did not take a free mutex");
    for (p, holder_at) in [(9, 9), (20, 20), (14, 20)] {
        let (m, turns) = (m.clone(), turns.clone());
        let t = crew.add("waiter", p, None, move |_| {
            let _guard = m.lock();
            turns.lock().push(p);
        });
        gets_to(&t, State::Blocked)?;
        runs_at(&holder, holder_at, SOON, "one more waits for a mutex taken by try_lock")?;
    }
    release.store(true, SeqCst);
    check!(soon(|| turns.lock().len() == 3), "{} of 3 waiters got the mutex", turns.lock().len());
    let order = turns.lock().clone();
    check!(order == [20, 14, 9], "the waiters got the mutex in the order {order:?}");
    runs_at(&holder, 4, SOON, "the mutex is released")?;
    crew.finish()
}

// ------------------------------------------------------------- changes ----

/// A change takes effect at once, whatever the thread is doing.
fn priority_changes_take_effect() -> TestResult {
    from_above(|| {
        change_running_and_queued()?;
        change_order_in_queue()?;
        change_on_own_cpu()?;
        for asleep in [false, true] {
            for (from, to) in [(5, 15), (15, 5)] {
                change_waiting(asleep, from, to).map_err(|e| format!("asleep={asleep}, {from} to {to}: {e}"))?;
            }
        }
        Ok(())
    })
}

/// Two hogs on one processor: changing one of them decides who runs. Their
/// priorities differ, so no time slice helps a change that got lost.
fn change_running_and_queued() -> TestResult {
    let cpu = last_cpu();
    let mut crew = Crew::new(30_000);
    let x = crew.hog(12, Some(cpu));
    gets_to(&x, State::Running)?;
    let y = crew.hog(10, Some(cpu));
    sched::sleep_ms(10);
    check!(y.run_time() == 0, "a hog at 10 ran next to one at 12");
    for _ in 0..20 {
        for (p, runs, waits) in [(6, &y, &x), (14, &x, &y)] {
            sched::set_base_priority(&x, p);
            runs_at(&x, p, NOW, "a changed hog")?;
            gets_to(runs, State::Running)?;
            gets_to(waits, State::Ready)?;
        }
    }
    sched::set_base_priority(&x, 10);
    let (a, b) = (x.run_time(), y.run_time());
    check!(soon(|| x.run_time() > a + ms(5) && y.run_time() > b + ms(5)), "two hogs at 10 do not share their processor");
    crew.finish()?;
    // A handle may outlive its thread.
    sched::set_base_priority(&x, 9);
    Ok(())
}

/// Four threads queued at 10: one raised goes first, one that left the level
/// and came back goes last.
fn change_order_in_queue() -> TestResult {
    let cpu = last_cpu();
    let mut crew = Crew::new(20_000);
    let hog = crew.hog(20, Some(cpu));
    gets_to(&hog, State::Running)?;
    let turn = Arc::new(AtomicUsize::new(0));
    let turns: Arc<[AtomicUsize; 4]> = Arc::new([const { AtomicUsize::new(0) }; 4]);
    let queued: Vec<_> = (0..4)
        .map(|i| {
            let (turn, turns) = (turn.clone(), turns.clone());
            crew.add("queued", 10, Some(cpu), move |_| {
                let n = turn.fetch_add(1, SeqCst) + 1;
                turns[i].store(n, SeqCst);
            })
        })
        .collect();
    sched::set_base_priority(&queued[3], 12);
    sched::set_base_priority(&queued[1], 9);
    sched::set_base_priority(&queued[1], 10);
    check!(turn.load(SeqCst) == 0, "a queued thread ran next to a hog at 20");
    sched::set_base_priority(&hog, 1);
    let ran = || turns.each_ref().map(|t| t.load(SeqCst));
    check!(soon(|| !ran().contains(&0)), "not every queued thread ran: {:?}", ran());
    check!(ran() == [2, 4, 3, 1], "the queued threads had the turns {:?}, not [2, 4, 3, 1]", ran());
    crew.finish()
}

/// A thread raises one that waits for its own processor above itself, and
/// lowers itself below one.
fn change_on_own_cpu() -> TestResult {
    /// Starts a thread behind the caller, makes the change, and expects it
    /// to run then, and not before.
    fn gives_way(cpu: usize, change: impl Fn(&Thread)) -> TestResult {
        let ran = Arc::new(AtomicBool::new(false));
        let r = ran.clone();
        let t = sched::spawn_with("behind", 10, Some(cpu), move || r.store(true, SeqCst));
        let early = ran.load(SeqCst);
        change(&t);
        let end = cpu::rdtsc() + ms(500);
        while !ran.load(SeqCst) && cpu::rdtsc() < end {
            core::hint::spin_loop();
        }
        let in_time = ran.load(SeqCst);
        t.join();
        check!(!early, "a thread at 10 ran before the one at 20 let it");
        check!(in_time, "the running thread did not give way");
        Ok(())
    }
    let cpu = last_cpu();
    let result = Arc::new(SpinLock::new(None));
    let r = result.clone();
    let mut crew = Crew::new(20_000);
    crew.add("self", 20, Some(cpu), move |_| {
        let me = sched::current();
        let raised = gives_way(cpu, |t| sched::set_base_priority(t, 25)).map_err(|e| format!("another raised: {e}"));
        let lowered = gives_way(cpu, |_| sched::set_base_priority(&me, 5)).map_err(|e| format!("itself lowered: {e}"));
        *r.lock() = Some(raised.and(lowered));
    });
    check!(soon(|| result.lock().is_some()), "the thread that changes itself did not end");
    crew.finish()?;
    result.lock().take().unwrap_or(Ok(()))
}

/// A thread changed while it is blocked or asleep has its new priority when
/// it wakes next to a hog at 10.
fn change_waiting(asleep: bool, from: u8, to: u8) -> TestResult {
    let cpu = last_cpu();
    let (go, ran) = (Arc::new(Semaphore::new(0)), Arc::new(AtomicBool::new(false)));
    let mut crew = Crew::new(20_000);
    let (g, r) = (go.clone(), ran.clone());
    let t = crew.add("waiting", from, Some(cpu), move |_| {
        if asleep {
            sched::sleep_ms(300);
        } else {
            g.acquire();
        }
        r.store(true, SeqCst);
    });
    gets_to(&t, if asleep { State::Sleeping } else { State::Blocked })?;
    let hog = crew.hog(10, Some(cpu));
    sched::set_base_priority(&t, to);
    runs_at(&t, to, NOW, "changed while it waits")?;
    go.release();
    if to < 10 {
        gets_to(&t, State::Ready)?;
        sched::sleep_ms(20);
        check!(!ran.load(SeqCst), "it ran next to the hog");
        sched::set_base_priority(&hog, 3);
    }
    check!(soon(|| ran.load(SeqCst)), "it did not run");
    crew.finish()
}

/// Seeded numbers (xorshift).
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

const WORKERS: usize = 8;
const LOCKS: usize = 4;

struct Pool {
    /// Each counts how often it was taken, without atomic instructions.
    locks: [Mutex<u64>; LOCKS],
    taken: [AtomicU64; LOCKS],
    /// The workers wake each other in a ring.
    ring: [Semaphore; WORKERS],
    parked: AtomicUsize,
    gate: Semaphore,
}

impl Pool {
    /// One worker: locks (also two at once), sleeps, yields and wakes, then
    /// waits at the gate.
    fn work(&self, me: usize, run: &Run) {
        let mut rng = Rng(0x5EED_0000 + me as u64);
        while run.going() {
            match rng.below(6) {
                0..=2 => {
                    let a = rng.below(LOCKS);
                    let b = a + 1 + rng.below(LOCKS);
                    let mut first = self.locks[a].lock();
                    // Only a later one: no two threads wait for each other.
                    let second = self.locks.get(b).map(|m| m.lock());
                    let n = *first;
                    match rng.below(3) {
                        0 => sched::yield_now(),
                        1 => sched::sleep_us(50),
                        _ => time::busy_wait_us(20),
                    }
                    *first = n + 1;
                    self.taken[a].fetch_add(1, SeqCst);
                    if let Some(mut second) = second {
                        *second += 1;
                        self.taken[b].fetch_add(1, SeqCst);
                    }
                }
                3 => sched::sleep_us(20 + rng.below(200) as u64),
                4 => sched::yield_now(),
                _ => {
                    self.ring[(me + 1) % WORKERS].release();
                    self.ring[me].acquire();
                }
            }
        }
        self.parked.fetch_add(1, SeqCst);
        self.gate.acquire();
    }
}

/// Three threads change the priorities of eight that lock, sleep, yield and
/// wake each other. No thread gets lost, no lock is held twice, and no
/// priority is left over.
fn priority_changes_stress() -> TestResult {
    from_above(|| {
        let cpus = percpu::online_count();
        let pool = Arc::new(Pool {
            locks: [const { Mutex::new(0) }; LOCKS],
            taken: [const { AtomicU64::new(0) }; LOCKS],
            ring: [const { Semaphore::new(0) }; WORKERS],
            parked: AtomicUsize::new(0),
            gate: Semaphore::new(0),
        });
        let mut crew = Crew::new(10_000);
        let workers: Arc<Vec<_>> = Arc::new(
            (0..WORKERS)
                .map(|i| {
                    let pool = pool.clone();
                    crew.add(&format!("worker{i}"), 8, (i % 2 == 0).then_some(i / 2 % cpus), move |run| pool.work(i, run))
                })
                .collect(),
        );
        let changers: Vec<_> = (0..3)
            .map(|i| {
                let workers = workers.clone();
                crew.add("changer", 17, None, move |run| {
                    let mut rng = Rng(0xC4A6_0000 + i);
                    while run.going() {
                        let t = &workers[rng.below(WORKERS)];
                        match rng.below(4) {
                            0 => sched::set_multimedia(t, None),
                            1 => sched::set_multimedia(t, Some(16 + rng.below(16) as u8)),
                            _ => sched::set_base_priority(t, 1 + rng.below(15) as u8),
                        }
                        if rng.below(2) == 0 {
                            sched::sleep_us(100);
                        }
                    }
                })
            })
            .collect();
        sched::sleep_ms(300);
        crew.run.stop.store(true, SeqCst);
        for t in &changers {
            gets_to(t, State::Dead)?;
        }
        // A worker may still wait for its neighbour, which has stopped.
        let parked = eventually(5_000, || {
            pool.ring.iter().for_each(Semaphore::release);
            pool.parked.load(SeqCst) == WORKERS
        });
        let states: Vec<_> = workers.iter().map(|t| (t.state().name(), t.priority())).collect();
        check!(parked, "{} of {WORKERS} workers finished: {states:?}", pool.parked.load(SeqCst));
        for t in workers.iter() {
            sched::set_multimedia(t, None);
            check!(t.multimedia().is_none(), "{} is still a multimedia thread", t.name);
            runs_at(t, t.base_priority(), NOW, "after the stress, with no lock held")?;
            sched::set_base_priority(t, 7);
            runs_at(t, 7, NOW, "set after the stress")?;
        }
        let taken = pool.taken.each_ref().map(|n| n.load(SeqCst));
        let counted = pool.locks.each_ref().map(|m| *m.lock());
        check!(taken == counted, "locks taken {taken:?} times counted {counted:?}");
        check!(taken.iter().sum::<u64>() >= 100, "locks were taken only {taken:?} times");
        workers.iter().for_each(|_| pool.gate.release());
        crew.finish()
    })
}

// --------------------------------------------------------------- boost ----

/// Timer interrupts of `cpu` so far, and the time.
fn timer_count(cpu: usize) -> (u64, u64) {
    (percpu::get(cpu).map_or(0, |p| p.stats.timer_interrupts.load(SeqCst)), cpu::rdtsc())
}

/// A processor's timer fires for what has to happen (two looks at the share
/// in each period at most), not again and again.
fn no_timer_storm(cpu: usize, (irqs, since): (u64, u64), what: &str) -> TestResult {
    let (now_irqs, now) = timer_count(cpu);
    let (n, took) = (now_irqs - irqs, time::ticks_to_ms(now - since));
    check!(n <= took / 4 + 25, "{what}: {n} timer interrupts in {took} ms");
    Ok(())
}

/// Threads at 1 and 8 behind a hog at 15 run after about four seconds, for
/// two time slices, and are back where they were then. A thread at 15 gets
/// no such help behind a hog at 20.
fn starved_threads_are_boosted() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        let mut crew = Crew::new(20_000);
        let hog = crew.hog(15, Some(cpu));
        gets_to(&hog, State::Running)?;
        let timer = timer_count(cpu);
        let start = cpu::rdtsc();
        let starved = [1, 8].map(|base| {
            // When it first ran, and at which priority.
            let first = Arc::new((AtomicU64::new(0), AtomicU8::new(0)));
            let f = first.clone();
            let t = crew.add("starved", base, Some(cpu), move |run| {
                f.1.store(sched::current().priority(), SeqCst);
                f.0.store(cpu::rdtsc(), SeqCst);
                run.spin();
            });
            (base, t, first)
        });
        // Another processor than the first, which has the devices' work.
        let above = (cpu >= 2).then(|| {
            crew.hog(20, Some(cpu - 1));
            crew.add("no-boost", 15, Some(cpu - 1), |run| run.spin())
        });
        for (base, t, first) in &starved {
            let latest = sched::STARVED_MS + 2_500;
            check!(eventually(latest, || first.0.load(SeqCst) != 0), "a thread at {base} did not run in {latest} ms");
            let waited = time::ticks_to_ms(first.0.load(SeqCst) - start);
            check!((sched::STARVED_MS - 200..=latest).contains(&waited), "a thread at {base} ran after {waited} ms");
            let at = first.1.load(SeqCst);
            check!(at == 15, "a starved thread at {base} ran at {at}");
            runs_at(t, *base, SOON, "after the boost")?;
            gets_to(t, State::Ready)?;
            sched::sleep_ms(5); // until it is off the processor, and counted
            check!(t.base_priority() == *base, "the boost changed the base priority {base} to {}", t.base_priority());
            let ran = t.run_time();
            check!((ms(3)..=ms(200)).contains(&ran), "a boosted thread ran for {} us", time::ticks_to_us(ran));
            sched::sleep_ms(30);
            check!(t.run_time() == ran, "a thread at {base} ran on after its boost");
        }
        gets_to(&hog, State::Running)?;
        no_timer_storm(cpu, timer, "threads starved and boosted")?;
        if let Some(t) = above {
            // Past the look at the queues that would have found it.
            sched::sleep_until(start + ms(sched::STARVED_MS + 1_500));
            check!(t.run_time() == 0 && t.priority() == 15, "a thread at 15 ran for {} us behind one at 20", time::ticks_to_us(t.run_time()));
        }
        crew.finish()
    })
}

/// No boost lifts a thread at 15. Behind one at 20 that never gives up its
/// processor it gets on all the same if others run threads at 15.
fn starved_threads_change_processors() -> TestResult {
    from_above(|| {
        let cpus = percpu::online().count();
        if cpus < 2 {
            return Ok(());
        }
        let mut crew = Crew::new(20_000);
        let equals: Vec<_> = (0..3 * cpus).map(|_| crew.hog(15, None)).collect();
        for t in &equals {
            check!(soon(|| t.run_time() != 0), "a thread at 15 among equals never ran: {}", sched::whereabouts(t));
        }
        let hog = crew.hog(20, Some(last_cpu()));
        gets_to(&hog, State::Running)?;
        let before: Vec<u64> = equals.iter().map(|t| t.run_time()).collect();
        let latest = sched::STARVED_MS + 2_500;
        for (i, (t, b)) in equals.iter().zip(before).enumerate() {
            check!(eventually(latest, || t.run_time() > b + ms(1)), "thread {i} at 15 did not run in {latest} ms: {}", sched::whereabouts(t));
        }
        crew.finish()
    })
}

/// A mutex that threads at 8 hand to each other all the time: one at 1 gets
/// it all the same, again and again.
fn starved_threads_get_a_mutex() -> TestResult {
    from_above(|| {
        let mut crew = Crew::new(30_000);
        let m = Arc::new(Mutex::new(()));
        for _ in 0..3 {
            let m = m.clone();
            crew.add("holder", 8, None, move |run| {
                while run.going() {
                    let guard = m.lock();
                    let end = cpu::rdtsc() + ms(2);
                    while cpu::rdtsc() < end {
                        core::hint::spin_loop();
                    }
                    drop(guard);
                }
            });
        }
        let turns = Arc::new(AtomicUsize::new(0));
        let n = turns.clone();
        let low = crew.add("low", 1, None, move |run| {
            while run.going() {
                drop(m.lock());
                n.fetch_add(1, SeqCst);
            }
        });
        let latest = sched::STARVED_MS + 2_500;
        for turn in 0..3 {
            let had = turns.load(SeqCst);
            check!(eventually(latest, || turns.load(SeqCst) > had), "turn {turn}: a thread at 1 got no mutex in {latest} ms: {}", sched::whereabouts(&low));
        }
        crew.finish()
    })
}

/// One that lets go of a mutex and asks for it again at once has it before
/// whoever it woke runs: who waited long gets it from its hands.
fn mutex_is_handed_over() -> TestResult {
    from_above(|| {
        if percpu::online().count() < 2 {
            return Ok(());
        }
        let mut crew = Crew::new(30_000);
        let m = Arc::new(Mutex::new(()));
        let again = m.clone();
        crew.add("again", 1, None, move |run| {
            while run.going() {
                let guard = again.lock();
                let end = cpu::rdtsc() + ms(1);
                while cpu::rdtsc() < end {
                    core::hint::spin_loop();
                }
                drop(guard);
            }
        });
        let turns = Arc::new(AtomicUsize::new(0));
        let n = turns.clone();
        let waits = crew.add("waits", 8, None, move |run| {
            while run.going() {
                drop(m.lock());
                n.fetch_add(1, SeqCst);
                sched::sleep_ms(1);
            }
        });
        // (Some 15 ms each; half a second each if it only happens to be first.)
        check!(eventually(4_000, || turns.load(SeqCst) >= 20), "it had the mutex {} times in 4 s: {}", turns.load(SeqCst), sched::whereabouts(&waits));
        crew.finish()
    })
}

// --------------------------------------------------- multimedia's share ----

/// Measures what part of a processor (per mille) each thread gets, over
/// rounds of 250 ms, until every group was `good` in three of them; an error
/// if that takes more than twelve.
fn shares_hold(what: &str, groups: &[Vec<Arc<Thread>>], good: impl Fn(&[u64]) -> bool) -> TestResult {
    let times = || groups.iter().map(|g| g.iter().map(|t| t.run_time()).collect()).collect::<Vec<Vec<u64>>>();
    let mut held = vec![0; groups.len()];
    let mut seen: Vec<Vec<Vec<u64>>> = Vec::new();
    while held.iter().any(|&n| n < 3) {
        check!(seen.len() < 12, "{what}: right in {held:?} of 12 rounds; shares per mille: {seen:?}");
        let (start, before) = (cpu::rdtsc(), times());
        sched::sleep_ms(250);
        let (took, after) = (cpu::rdtsc() - start, times());
        let part = |(a, b): (&u64, &u64)| b.saturating_sub(*a) * 1000 / took;
        let round: Vec<Vec<u64>> = before.iter().zip(&after).map(|(a, b)| a.iter().zip(b).map(part).collect()).collect();
        for (n, shares) in held.iter_mut().zip(&round) {
            *n += usize::from(good(shares));
        }
        seen.push(round);
    }
    Ok(())
}

/// The shares of an ordinary thread and of the multimedia hogs next to it:
/// the hogs have 80 %, less where interrupts that give them new share come
/// late, and hardly more.
fn limited(shares: &[u64]) -> bool {
    let hogs: u64 = shares[1..].iter().sum();
    shares[0] >= 120 && (400..=880).contains(&hogs)
}

/// An ordinary thread at 8 on `cpu` that always wants to run, and `hogs`
/// multimedia ones at 23.
fn multimedia_group(crew: &mut Crew, cpu: usize, hogs: usize) -> Vec<Arc<Thread>> {
    let mut group = vec![crew.hog(8, Some(cpu))];
    for _ in 0..hogs {
        let t = crew.hog(8, Some(cpu));
        sched::set_multimedia(&t, Some(23));
        group.push(t);
    }
    group
}

/// Multimedia hogs leave a fifth of each processor to the others, however
/// many they are, and leave nothing behind when they stop being such or end.
fn multimedia_share_is_limited() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        let mut crew = Crew::new(30_000);
        let groups: Vec<_> = percpu::online().map(|p| multimedia_group(&mut crew, p.index, 1)).collect();
        shares_hold("a multimedia hog on every processor", &groups, limited)?;
        crew.finish()?;

        // It goes down and up again with each period, until it is an
        // ordinary thread again.
        let mut crew = Crew::new(30_000);
        let group = multimedia_group(&mut crew, cpu, 1);
        let hog = group[1].clone();
        for _ in 0..3 {
            runs_at(&hog, 4, SOON, "with its share used up")?;
            runs_at(&hog, 23, SOON, "in the next period")?;
        }
        sched::set_multimedia(&hog, None);
        runs_at(&hog, 8, NOW, "an ordinary thread again")?;
        check!(hog.multimedia().is_none(), "still a multimedia thread");
        shares_hold("two ordinary hogs, one of them multimedia before", &[group], |s| s.iter().all(|&part| part >= 300))?;
        crew.finish()?;

        // Some end with their share used up; the next two have theirs.
        for _ in 0..3 {
            let mut crew = Crew::new(10_000);
            let group = multimedia_group(&mut crew, cpu, 1);
            runs_at(&group[1], 4, SOON, "with its share used up")?;
            crew.finish()?;
        }
        let mut crew = Crew::new(30_000);
        let group = multimedia_group(&mut crew, cpu, 2);
        shares_hold("two multimedia hogs on one processor", &[group], |s| limited(s) && s[1] >= 100 && s[2] >= 100)?;
        crew.finish()
    })
}

/// A thread that stops being a multimedia thread while its share is used up is
/// in no list any more: if it ended then, the timer would drop it.
fn multimedia_threads_leave_the_list() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        let mut crew = Crew::new(30_000);
        let hog = multimedia_group(&mut crew, cpu, 1).remove(1);
        let mut left = 0;
        for _ in 0..100 {
            sched::set_multimedia(&hog, Some(23));
            runs_at(&hog, 4, SOON, "with its share used up")?;
            // (New share may have come since.)
            left += sched::listed(&hog);
            sched::set_multimedia(&hog, None);
            check!(sched::listed(&hog) == 0, "an ordinary thread waits for new share");
            if left >= 5 {
                break;
            }
        }
        check!(left >= 5, "it was in the list {left} times only");
        crew.finish()
    })
}

/// The share holds when the interrupt that should end it always comes late,
/// here as the hog keeps interrupts off for longer than a period.
fn multimedia_share_with_late_interrupts() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        let mut crew = Crew::new(30_000);
        let ordinary = crew.hog(8, Some(cpu));
        let late = crew.add("late", 8, Some(cpu), |run| {
            while run.going() {
                cpu::disable_interrupts();
                let start = cpu::rdtsc();
                while cpu::rdtsc() < start + ms(14) {
                    core::hint::spin_loop();
                }
                cpu::enable_interrupts();
            }
        });
        sched::set_multimedia(&late, Some(23));
        shares_hold("a multimedia hog with interrupts off", &[vec![ordinary, late]], limited)?;
        crew.finish()
    })
}

/// A multimedia thread that uses a tenth of each period never loses its
/// priority; one with a processor of its own gets nearly all of it, without
/// a storm of timer interrupts.
fn multimedia_threads_light_and_alone() -> TestResult {
    from_above(|| {
        const ENOUGH: usize = 50;
        let cpu = last_cpu();
        let mut crew = Crew::new(10_000);
        // Looks taken, and how many of them did not see 23.
        let looks = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let l = looks.clone();
        let light = crew.add("light", 8, Some(cpu), move |run| {
            let me = sched::current();
            while run.going() && me.multimedia().is_none() {
                sched::sleep_ms(1);
            }
            let mut due = cpu::rdtsc();
            let (mut calm_from, mut ran) = (due + ms(50), me.run_time());
            while run.going() && l.0.load(SeqCst) < ENOUGH {
                let start = cpu::rdtsc();
                while cpu::rdtsc() < start + ms(1) {
                    core::hint::spin_loop();
                }
                let priority = me.priority();
                let before = core::mem::replace(&mut ran, me.run_time());
                if ran - before > ms(3) {
                    // The host stood still, which counts as time used: look
                    // again when that is paid for.
                    calm_from = cpu::rdtsc() + ms(50);
                } else if start >= calm_from {
                    l.1.fetch_add(usize::from(priority != 23), SeqCst);
                    l.0.fetch_add(1, SeqCst);
                }
                due = start + ms(10);
                sched::sleep_until(due);
            }
        });
        sched::set_multimedia(&light, Some(23));
        // Not at once if the test before left the processor owing share.
        runs_at(&light, 23, SOON, "a new multimedia thread")?;
        check!(light.multimedia() == Some(23) && light.base_priority() == 8, "multimedia {:?}, base {}", light.multimedia(), light.base_priority());
        crew.hog(8, Some(cpu));
        eventually(5_000, || light.state() == State::Dead);
        let (n, wrong) = (looks.0.load(SeqCst), looks.1.load(SeqCst));
        crew.finish()?;
        check!(n >= 10, "only {n} looks at a light multimedia thread in 5 s");
        check!(wrong == 0, "a light multimedia thread had lost its priority in {wrong} of {n} looks");

        let mut crew = Crew::new(20_000);
        let hog = crew.hog(8, Some(cpu));
        sched::set_multimedia(&hog, Some(23));
        let timer = timer_count(cpu);
        shares_hold("a multimedia hog alone", &[vec![hog]], |s| s[0] >= 900)?;
        no_timer_storm(cpu, timer, "a multimedia hog alone")?;
        crew.finish()
    })
}
