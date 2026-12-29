//! Preemptive, priority-based SMP scheduler.
//!
//! * Each CPU has a run queue with 32 priority levels and picks the highest
//!   ready thread (round-robin within a level, 3 ms time slices).
//! * Wake-ups prefer an idle CPU and interrupt it with a reschedule IPI; a
//!   woken thread with a higher priority than the running one preempts it
//!   immediately.
//! * The timer is tickless: it is only armed for the next sleeper deadline
//!   or when another thread is waiting for the CPU.
//! * An idle CPU steals unpinned threads from busy CPUs before halting, and
//!   a queued thread moves to a CPU that runs something less important.
//! * Priorities change at any moment and pass from those who wait for a
//!   mutex to its holder; starved threads get a boost; multimedia threads
//!   have a bounded share of each CPU (all in `priority`). While a game
//!   runs, what programs in the background do counts for less (`favour`).
//!
//! Context switches happen with interrupts disabled. A thread is preemptible
//! exactly when its interrupt flag is set (holding a spinlock clears it).
//! Never block or call `schedule` while holding a spinlock.

pub mod bench;
pub mod class;
pub mod favour;
mod mutex;
mod priority;
mod runqueue;
pub mod thread;
pub mod wait;

pub use mutex::{Mutex, MutexGuard};
pub use priority::{STARVED_MS, Standing, listed, set_base_priority, set_multimedia, set_standing};
pub use thread::{State, Thread};
pub use wait::{Semaphore, WaitQueue, WaitResult, block_releasing};

use crate::arch::{apic, cpu, vectors};
use crate::mm::kstack;
use crate::percpu::{self, PerCpu};
use crate::sync::{RacyCell, SpinLock};
use crate::{time, timer};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use runqueue::RunQueue;
use thread::NOWHERE;

pub const DEFAULT_PRIORITY: u8 = 8;
/// Kernel threads that serve devices and timers: above every program (15 at
/// most without avrt), below the audio mixer (24).
pub const SERVICE_PRIORITY: u8 = 16;
pub const MAX_PRIORITY: u8 = (runqueue::LEVELS - 1) as u8;
pub const QUANTUM_US: u64 = 3_000;
const NO_PRIORITY: u8 = u8::MAX;

global_asm!(
    r#"
    .pushsection .text.opos_sched, "ax", @progbits
    .balign 16
    .global opos_switch_context
opos_switch_context:
    pushfq
    pushq %rbp
    pushq %rbx
    pushq %r12
    pushq %r13
    pushq %r14
    pushq %r15
    movq %rsp, (%rdi)
    movq %rsi, %rsp
    popq %r15
    popq %r14
    popq %r13
    popq %r12
    popq %rbx
    popq %rbp
    popfq
    ret

    .balign 16
    .global opos_thread_trampoline
opos_thread_trampoline:
    movq %r15, %rdi
    jmp opos_thread_start
    .popsection
"#,
    options(att_syntax)
);

unsafe extern "C" {
    /// Saves RFLAGS, callee-saved registers and the stack pointer to `*save_rsp`,
    /// then resumes the context whose stack pointer is `load_rsp`.
    fn opos_switch_context(save_rsp: *mut u64, load_rsp: u64);
    fn opos_thread_trampoline();
}

/// Scheduler state of one CPU.
pub struct CpuSched {
    rq: SpinLock<RunQueue>,
    nr_ready: AtomicUsize,
    /// Highest priority waiting in `rq`, or `NO_PRIORITY`.
    top_priority: AtomicU8,
    // The cells below are only touched by the owning CPU with interrupts off.
    current: RacyCell<Option<Arc<Thread>>>,
    prev: RacyCell<Option<Arc<Thread>>>,
    idle: RacyCell<Option<Arc<Thread>>>,
    /// Timed waits armed on this CPU: (deadline, thread, wait sequence),
    /// sorted by deadline. A wait removes its own entry when it ends, so the
    /// list only holds threads that are still waiting.
    sleepers: SpinLock<Vec<(u64, Arc<Thread>, u64)>>,
    /// Deadline of the first entry in `sleepers` (u64::MAX if none).
    next_wake: AtomicU64,
    /// The user address space whose page tables this CPU has loaded.
    active_aspace: RacyCell<Option<Arc<crate::mm::aspace::AddressSpace>>>,
    share: priority::Share,
    need_resched: AtomicBool,
    timeslice_end: AtomicU64,
    current_priority: AtomicU8,
    current_is_idle: AtomicBool,
    ready: AtomicBool,
}

impl CpuSched {
    pub const fn new() -> Self {
        Self {
            rq: SpinLock::new(RunQueue::new()),
            nr_ready: AtomicUsize::new(0),
            top_priority: AtomicU8::new(NO_PRIORITY),
            current: RacyCell::new(None),
            prev: RacyCell::new(None),
            idle: RacyCell::new(None),
            sleepers: SpinLock::new(Vec::new()),
            next_wake: AtomicU64::new(u64::MAX),
            active_aspace: RacyCell::new(None),
            share: priority::Share::new(),
            need_resched: AtomicBool::new(false),
            timeslice_end: AtomicU64::new(0),
            current_priority: AtomicU8::new(0),
            current_is_idle: AtomicBool::new(true),
            ready: AtomicBool::new(false),
        }
    }

    /// Threads waiting in this CPU's run queue.
    pub fn ready_count(&self) -> usize {
        self.nr_ready.load(Ordering::Relaxed)
    }

    /// True while the CPU runs its idle thread.
    pub fn is_idle(&self) -> bool {
        self.current_is_idle.load(Ordering::Relaxed)
    }

    pub fn need_resched(&self) -> bool {
        self.need_resched.load(Ordering::Relaxed)
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// Mirrors the run queue's length and top priority into atomics so other
    /// CPUs (and the timer code) can read them without taking the lock.
    fn publish(&self, rq: &RunQueue) {
        self.nr_ready.store(rq.len(), Ordering::Relaxed);
        self.top_priority.store(rq.highest_priority().unwrap_or(NO_PRIORITY), Ordering::Relaxed);
    }

    /// True if a queued thread may take the CPU when the current time slice
    /// ends (one with the same or a higher priority than the running thread).
    fn slice_contended(&self) -> bool {
        let top = self.top_priority.load(Ordering::Relaxed);
        !self.is_idle() && top != NO_PRIORITY && top >= self.current_priority.load(Ordering::Relaxed)
    }
}

/// Thread and process ids come from one counter, in steps of 4, as
/// Windows hands out both from one table: an id names a process or a
/// thread, never both. 0 is the idle process and 4 the System process.
static NEXT_ID: AtomicU64 = AtomicU64::new(8);

/// A new thread or process id (a multiple of 4, never 0 or 4).
pub fn new_client_id() -> u64 {
    NEXT_ID.fetch_add(4, Ordering::Relaxed)
}
static THREADS: SpinLock<Vec<Weak<Thread>>> = SpinLock::new(Vec::new());

/// Dead threads waiting for the reaper (see [`finish_switch`]).
static GRAVEYARD: SpinLock<Vec<Arc<Thread>>> = SpinLock::new(Vec::new());
static REAPER_WAIT: WaitQueue = WaitQueue::new();
static REAPER_STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the scheduler's own threads.
pub fn start_threads() {
    start_reaper();
    priority::start_balancer();
}

/// Starts the thread that releases dead threads. Dropping the last
/// reference to a dead user thread can release its process, the image the
/// process ran and that image's file, and closing a file may sleep (on its
/// volume's lock). That must not happen where a thread is switched out
/// (interrupts off, possibly on the idle thread), so it happens here.
fn start_reaper() {
    spawn("reaper", || loop {
        REAPER_WAIT.wait_until(|| !GRAVEYARD.lock().is_empty());
        let dead = core::mem::take(&mut *GRAVEYARD.lock());
        drop(dead);
    });
    REAPER_STARTED.store(true, Ordering::Release);
}

fn quantum_ticks() -> u64 {
    time::tsc_hz() * QUANTUM_US / 1_000_000
}

/// Runs `f` with interrupts disabled, restoring the previous state.
pub fn without_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let irq = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    let r = f();
    if irq {
        cpu::enable_interrupts();
    }
    r
}

fn register(t: &Arc<Thread>) {
    let mut all = THREADS.lock();
    all.retain(|w| w.strong_count() > 0);
    all.push(Arc::downgrade(t));
}

/// Every live thread.
pub fn threads() -> Vec<Arc<Thread>> {
    THREADS.lock().iter().filter_map(Weak::upgrade).collect()
}

/// What a thread is and where it waits (for the self-tests).
pub fn whereabouts(t: &Thread) -> String {
    let ago = |then: &AtomicU64| time::ticks_to_ms(cpu::rdtsc().saturating_sub(then.load(Ordering::Relaxed)));
    let queue = match percpu::get(t.queued_on.load(Ordering::SeqCst)) {
        Some(c) => format!("queue {} at {} behind {}", c.index, t.queued_level.load(Ordering::Relaxed), c.sched.current_priority.load(Ordering::Relaxed)),
        None => format!("no queue, last CPU {}", t.last_cpu()),
    };
    let left = t.boost_end.load(Ordering::Relaxed).saturating_sub(t.run_tsc.load(Ordering::Relaxed));
    format!("{} at {} in {queue}, flags {:#x}, ready since {} ms, on a CPU {} ms ago, {} us of a boost left", t.state().name(), t.priority(), t.flags.load(Ordering::SeqCst), ago(&t.ready_since), ago(&t.slice_start), time::ticks_to_us(left))
}

/// Index of the CPU the caller is running on (may change right after).
pub fn cpu_index() -> usize {
    without_interrupts(|| percpu::this().index)
}

/// The running thread.
pub fn current() -> Arc<Thread> {
    without_interrupts(|| {
        // SAFETY: own CPU, interrupts disabled.
        unsafe { (*percpu::this().sched.current.get()).clone().expect("scheduler not initialised") }
    })
}

/// Runs `f` on the running thread without taking a reference to it (no
/// atomic counting, for hot paths).
pub fn with_current<R>(f: impl FnOnce(&Thread) -> R) -> R {
    let t: *const Thread = without_interrupts(|| {
        // SAFETY: own CPU, interrupts disabled.
        unsafe { (*percpu::this().sched.current.get()).as_deref().expect("scheduler not initialised") as *const Thread }
    });
    // SAFETY: the running thread lives at least as long as it runs, even
    // if it moves to another CPU meanwhile.
    f(unsafe { &*t })
}

/// Writes the initial frame that `opos_switch_context` "returns" into: six
/// callee-saved registers (r15 = thread pointer), RFLAGS and the trampoline.
fn prepare_stack(t: &Arc<Thread>) {
    let top = t.stack_top().expect("thread without a stack");
    // SAFETY: the stack is mapped, owned by `t` and not running yet.
    unsafe {
        let frame = (top - 72) as *mut u64;
        frame.write(Arc::as_ptr(t) as u64); // r15
        for i in 1..6 {
            frame.add(i).write(0); // r14, r13, r12, rbx, rbp
        }
        frame.add(6).write(0x2); // RFLAGS: interrupts off until the thread starts
        frame.add(7).write(opos_thread_trampoline as *const () as usize as u64);
        frame.add(8).write(0); // fake return address of the trampoline
        *t.rsp.get() = top - 72;
    }
}

/// Starts a kernel thread with the default priority on any CPU.
pub fn spawn<F: FnOnce() + Send + 'static>(name: &str, f: F) -> Arc<Thread> {
    spawn_with(name, DEFAULT_PRIORITY, None, f)
}

/// Starts a kernel thread with `priority` (0-31), optionally pinned to a CPU.
pub fn spawn_with<F: FnOnce() + Send + 'static>(name: &str, priority: u8, pin: Option<usize>, f: F) -> Arc<Thread> {
    assert!(priority <= MAX_PRIORITY, "priority {priority} out of range");
    if let Some(c) = pin {
        assert!(percpu::get(c).is_some_and(|p| p.online.load(Ordering::Acquire)), "CPU {c} is not online");
    }
    let stack = kstack::alloc().expect("out of memory for a kernel stack");
    let id = new_client_id();
    let t = Arc::new(Thread::new(id, name, priority, pin, false, Some(stack), Some(Box::new(f)), None));
    t.last_cpu.store(cpu_index(), Ordering::Relaxed);
    prepare_stack(&t);
    register(&t);
    enqueue(t.clone());
    t
}

/// Creates a user thread (not started yet; see [`start`]). When it first
/// runs it calls `proc::start_user_thread` on its kernel stack. None if
/// there is no memory for a kernel stack.
pub fn new_user_thread(name: &str, priority: u8, user: crate::proc::UserThread) -> Option<Arc<Thread>> {
    let stack = kstack::alloc()?;
    let id = new_client_id();
    let t = Arc::new(Thread::new(id, name, priority, None, false, Some(stack), None, Some(user)));
    t.last_cpu.store(cpu_index(), Ordering::Relaxed);
    prepare_stack(&t);
    register(&t);
    Some(t)
}

/// Makes a thread created with [`new_user_thread`] runnable.
pub fn start(t: Arc<Thread>) {
    t.set_state(State::Ready);
    enqueue(t);
}

/// If `t` is running on another CPU, interrupts that CPU so it passes
/// through the kernel (and notices a pending kill) soon.
pub fn kick(t: &Thread) {
    let c = t.last_cpu();
    if t.on_cpu.load(Ordering::Acquire) && c != cpu_index() {
        if let Some(p) = percpu::get(c) {
            apic::send_ipi(p.apic_id, vectors::RESCHEDULE);
        }
    }
}

/// Turns the boot context into thread `kmain` and creates CPU 0's idle thread.
pub fn init_bsp() {
    let cpu = percpu::this();
    let s = &cpu.sched;
    let kmain = Arc::new(Thread::new(
        new_client_id(),
        "kmain",
        DEFAULT_PRIORITY,
        None,
        false,
        None,
        None,
        None,
    ));
    kmain.set_state(State::Running);
    kmain.on_cpu.store(true, Ordering::Relaxed);
    kmain.last_cpu.store(cpu.index, Ordering::Relaxed);
    kmain.slice_start.store(cpu::rdtsc(), Ordering::Relaxed);
    register(&kmain);

    let idle_stack = kstack::alloc().expect("out of memory for the idle stack");
    let idle = Arc::new(Thread::new(
        new_client_id(),
        "idle0",
        0,
        Some(cpu.index),
        true,
        Some(idle_stack),
        Some(Box::new(|| {
            idle_loop();
        })),
        None,
    ));
    prepare_stack(&idle);
    register(&idle);
    // SAFETY: own CPU during single-threaded boot.
    unsafe {
        *s.current.get() = Some(kmain);
        *s.idle.get() = Some(idle);
    }
    s.current_priority.store(DEFAULT_PRIORITY, Ordering::Relaxed);
    s.current_is_idle.store(false, Ordering::Relaxed);
    s.ready.store(true, Ordering::Release);
}

/// Turns an application processor's start-up context into its idle thread.
pub fn init_ap(cpu: &'static PerCpu) {
    let s = &cpu.sched;
    // SAFETY: own CPU, interrupts disabled.
    let stack = unsafe { (*cpu.boot_stack.get()).take() };
    let idle = Arc::new(Thread::new(
        new_client_id(),
        &format!("idle{}", cpu.index),
        0,
        Some(cpu.index),
        true,
        stack,
        None,
        None,
    ));
    idle.set_state(State::Running);
    idle.on_cpu.store(true, Ordering::Relaxed);
    idle.last_cpu.store(cpu.index, Ordering::Relaxed);
    register(&idle);
    // SAFETY: as above.
    unsafe {
        *s.current.get() = Some(idle.clone());
        *s.idle.get() = Some(idle);
    }
    s.current_priority.store(0, Ordering::Relaxed);
    s.current_is_idle.store(true, Ordering::Relaxed);
    s.ready.store(true, Ordering::Release);
}

/// Picks a CPU for a thread that became ready: its last CPU if that is idle,
/// any idle CPU, the CPU running the lowest-priority thread it can preempt,
/// and finally the least loaded CPU, before those that run something more
/// important: they may do so for long. Not CPU `but` (`NOWHERE`: any), if there
/// is another.
fn choose_cpu(t: &Thread, but: usize) -> usize {
    if let Some(c) = t.affinity {
        return c;
    }
    let last = t.last_cpu();
    // A thread woken while its CPU is still switching away from it goes back
    // to that CPU. Only an idle CPU ever waits for another CPU to finish a
    // switch, which rules out two CPUs waiting on each other.
    if t.on_cpu.load(Ordering::SeqCst) {
        return last;
    }
    let usable = |p: &PerCpu| p.online.load(Ordering::Acquire) && p.sched.is_ready() && p.index != but;
    let idle = |p: &PerCpu| usable(p) && p.sched.is_idle() && p.sched.ready_count() == 0;
    if percpu::get(last).is_some_and(idle) {
        return last;
    }
    if let Some(p) = percpu::online().find(|p| idle(p)) {
        return p.index;
    }
    let prio = |p: &PerCpu| p.sched.current_priority.load(Ordering::Relaxed);
    let priority = t.priority();
    if let Some(p) = percpu::online()
        .filter(|p| usable(p) && prio(p) < priority)
        .min_by_key(|p| (prio(p), p.index != last))
    {
        return p.index;
    }
    const ABOVE: usize = 1 << 32;
    let load = |p: &PerCpu| p.sched.ready_count() + usize::from(!p.sched.is_idle()) + if prio(p) > priority { ABOVE } else { 0 };
    let mut best = (usize::MAX, last);
    if let Some(p) = percpu::get(last).filter(|p| usable(p)) {
        best = (load(p), last);
    }
    for p in percpu::online().filter(|p| usable(p)) {
        if load(p) < best.0 {
            best = (load(p), p.index);
        }
    }
    best.1
}

fn preempts(cpu: &PerCpu, priority: u8) -> bool {
    cpu.sched.is_idle() || priority > cpu.sched.current_priority.load(Ordering::Relaxed)
}

/// Makes a ready thread runnable on some CPU.
pub(crate) fn enqueue(t: Arc<Thread>) {
    t.ready_since.store(cpu::rdtsc(), Ordering::Relaxed);
    enqueue_moved(t, NOWHERE);
}

/// [`enqueue`] for a thread that was ready before, on another queue or
/// level; not on CPU `but`.
fn enqueue_moved(t: Arc<Thread>, but: usize) {
    without_interrupts(|| {
        let target = choose_cpu(&t, but);
        let cpu = percpu::get(target).expect("enqueue on a CPU that does not exist");
        let unpinned = t.affinity.is_none();
        let priority = {
            let mut rq = cpu.sched.rq.lock();
            let priority = rq.push(t, target);
            cpu.sched.publish(&rq);
            priority
        };
        let preempt = preempts(cpu, priority);
        let me = percpu::this();
        if target == me.index {
            if preempt {
                // Switch as soon as interrupts are enabled again.
                me.sched.need_resched.store(true, Ordering::Relaxed);
                apic::send_self_ipi(vectors::RESCHEDULE);
            } else {
                rearm(me);
            }
        } else if preempt || priority >= cpu.sched.current_priority.load(Ordering::Relaxed) {
            // Preempt the target, or let it arm its time-slice timer.
            apic::send_ipi(cpu.apic_id, vectors::RESCHEDULE);
        }
        if !preempt && unpinned {
            // Queued behind a running thread: let an idle CPU take it. The
            // fence pairs with the one in idle_loop, so either we see the
            // CPU as idle or it sees our thread in the queue.
            core::sync::atomic::fence(Ordering::SeqCst);
            kick_idle_cpu(cpu);
        }
    });
}

/// Wakes a blocked or sleeping thread. Returns false if it was not waiting.
pub fn wake(t: &Arc<Thread>) -> bool {
    let woke = t.transition(State::Blocked, State::Ready) || t.transition(State::Sleeping, State::Ready);
    if woke {
        enqueue(t.clone());
    }
    woke
}

/// Takes the best unpinned ready thread of at least priority `min` from
/// another CPU's queue. A busy CPU (`from_idle == false`) skips threads that
/// are still being switched out, so it never has to wait for another CPU.
fn steal(cpu: &PerCpu, from_idle: bool, min: u8) -> Option<Arc<Thread>> {
    let top = |p: &PerCpu| Some(p.sched.top_priority.load(Ordering::Relaxed)).filter(|&t| t != NO_PRIORITY && t >= min);
    let take = |other: &PerCpu| {
        // Never called with a run-queue lock held, so this cannot deadlock.
        let mut rq = other.sched.rq.lock();
        let t = rq.take_unpinned(min, |t| from_idle || !t.on_cpu.load(Ordering::Acquire));
        other.sched.publish(&rq);
        t
    };
    let others = || percpu::online().filter(|p| p.index != cpu.index && top(p).is_some());
    // The queue with the best thread first; its best may be pinned.
    let best = others().max_by_key(|p| top(p))?;
    take(best).or_else(|| others().filter(|p| p.index != best.index).find_map(take))
}

/// Sends the best thread queued on `cpu` to a CPU that runs a less
/// important one, if there is one. Interrupts must be disabled.
fn spread(cpu: &PerCpu) {
    let top = cpu.sched.top_priority.load(Ordering::Relaxed);
    if top == NO_PRIORITY {
        return;
    }
    let lowest = percpu::online()
        .filter(|p| p.index != cpu.index && p.sched.is_ready() && !p.sched.is_idle())
        .map(|p| p.sched.current_priority.load(Ordering::Relaxed))
        .min();
    if let Some(lowest) = lowest.filter(|&l| l < top) {
        let moved = {
            let mut rq = cpu.sched.rq.lock();
            let t = rq.take_unpinned(lowest + 1, |t| !t.on_cpu.load(Ordering::Acquire));
            cpu.sched.publish(&rq);
            t
        };
        if let Some(t) = moved {
            enqueue_moved(t, NOWHERE);
        }
    }
}

/// True if `cpu` does not come to a thread of `priority` in its queue: it
/// runs something more important, or its time slice is long over.
fn passes_over(cpu: &PerCpu, priority: u8, now: u64) -> bool {
    let s = &cpu.sched;
    s.current_priority.load(Ordering::Relaxed) > priority || s.timeslice_end.load(Ordering::Relaxed) + 2 * quantum_ticks() < now
}

/// Asks one idle CPU (other than `cpu`) to look for work to steal.
fn kick_idle_cpu(cpu: &PerCpu) {
    if let Some(p) = percpu::online()
        .find(|p| p.index != cpu.index && p.sched.is_ready() && p.sched.is_idle() && p.sched.ready_count() == 0)
    {
        apic::send_ipi(p.apic_id, vectors::RESCHEDULE);
    }
}

/// Chooses what runs next on `cpu`. `None` means "keep running `cur`".
fn pick_next(cpu: &PerCpu, cur: &Arc<Thread>) -> Option<Arc<Thread>> {
    loop {
        let next = pick_candidate(cpu, cur)?;
        if !priority::out_of_share(cpu, &next) {
            return Some(next);
        }
        // It has a lower priority until there is new share: choose again.
        let mut rq = cpu.sched.rq.lock();
        rq.push(next, cpu.index);
        cpu.sched.publish(&rq);
    }
}

fn pick_candidate(cpu: &PerCpu, cur: &Arc<Thread>) -> Option<Arc<Thread>> {
    let s = &cpu.sched;
    let runs_on = !cur.is_idle && cur.state() == State::Running;
    if !runs_on && !cur.is_idle {
        // What waits here may be less important than what waits elsewhere.
        let top = s.top_priority.load(Ordering::Relaxed);
        if top != NO_PRIORITY && top < cur.priority() {
            if let Some(t) = steal(cpu, false, top + 1) {
                return Some(t);
            }
        }
    }
    let mut requeued_unpinned = false;
    let next = {
        let mut rq = s.rq.lock();
        if runs_on {
            // Preemption or yield: only switch to an equal or better thread.
            if !rq.highest_priority().is_some_and(|p| p >= cur.priority()) {
                return None;
            }
            cur.set_state(State::Ready);
            cur.ready_since.store(cpu::rdtsc(), Ordering::Relaxed);
            rq.push(cur.clone(), cpu.index);
            requeued_unpinned = cur.affinity.is_none();
        }
        let next = rq.pop_highest();
        s.publish(&rq);
        next
    };
    if requeued_unpinned {
        // The preempted thread now waits here; an idle CPU can take it.
        core::sync::atomic::fence(Ordering::SeqCst);
        kick_idle_cpu(cpu);
    }
    if next.is_some() {
        return next;
    }
    if let Some(t) = steal(cpu, cur.is_idle, 0) {
        return Some(t);
    }
    if cur.is_idle {
        None
    } else {
        // SAFETY: own CPU, interrupts disabled.
        unsafe { (*s.idle.get()).clone() }
    }
}

/// Gives up the CPU if something else should run. Safe to call from thread
/// context (voluntary) and from the interrupt-return path (preemption).
pub fn schedule() {
    let irq = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    let cpu = percpu::this();
    let s = &cpu.sched;
    // SAFETY: own CPU, interrupts disabled.
    let cur = unsafe { (*s.current.get()).as_ref().expect("scheduler not initialised") };
    priority::expire(cpu, cur);
    s.need_resched.store(false, Ordering::Relaxed);
    let cur_ptr = Arc::as_ptr(cur);
    match pick_next(cpu, cur) {
        Some(next) if Arc::as_ptr(&next) != cur_ptr => {
            switch_to(cpu, next);
            // Back in this thread, possibly on another CPU.
            finish_switch();
        }
        Some(next) => {
            // Woken again before it switched out: keep running.
            next.set_state(State::Running);
            drop(next);
            rearm(cpu);
        }
        None => rearm(cpu),
    }
    if irq {
        cpu::enable_interrupts();
    }
}

/// Lets other threads of the same or higher priority run.
pub fn yield_now() {
    schedule();
}

fn switch_to(cpu: &'static PerCpu, next: Arc<Thread>) {
    let s = &cpu.sched;
    // If another CPU is still switching away from `next`, wait until its
    // registers are saved. Only an idle CPU can get here with on_cpu set
    // (see choose_cpu and steal), and its own outgoing thread is its idle
    // thread, which nobody else waits for, so this wait always ends.
    while next.on_cpu.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
    next.last_cpu.store(cpu.index, Ordering::Relaxed);
    // First that it is here, then its priority: see `priority`.
    next.on_cpu.store(true, Ordering::SeqCst);
    let now = cpu::rdtsc();
    // Before the state, by which others know that this slice counts.
    next.slice_start.store(now, Ordering::Relaxed);
    next.set_state(State::Running);
    next.switches.fetch_add(1, Ordering::Relaxed);
    s.current_priority.store(next.priority(), Ordering::Relaxed);
    s.share.switch(next.has(priority::MULTIMEDIA), now);
    s.current_is_idle.store(next.is_idle, Ordering::Relaxed);
    s.timeslice_end.store(now + quantum_ticks(), Ordering::Relaxed);
    cpu.stats.context_switches.fetch_add(1, Ordering::Relaxed);
    // SAFETY: `next` is not running anywhere (on_cpu was false).
    let next_rsp = unsafe { *next.rsp.get() };
    // SAFETY: own CPU, interrupts disabled. No Arc stays in a local across
    // the switch: the previous thread moves to `prev` and is released by
    // whichever thread runs next on this CPU.
    let prev_rsp = unsafe {
        let prev = (*s.current.get()).replace(next).expect("no current thread");
        prev.run_tsc.fetch_add(now.saturating_sub(prev.slice_start.load(Ordering::Relaxed)), Ordering::Relaxed);
        let p = prev.rsp.get();
        switch_user_context(cpu, &prev, (*s.current.get()).as_ref().unwrap());
        *s.prev.get() = Some(prev);
        p
    };
    rearm(cpu);
    // SAFETY: both stacks are valid kernel stacks.
    unsafe { opos_switch_context(prev_rsp, next_rsp) };
}

/// Saves the outgoing thread's user state and installs the incoming one's:
/// FPU registers, user GS base, page tables and the kernel entry stack.
/// Kernel threads keep whatever page tables are loaded (the kernel half is
/// the same everywhere).
fn switch_user_context(cpu: &PerCpu, prev: &Thread, next: &Thread) {
    // SAFETY: own CPU, interrupts disabled.
    unsafe {
        if let Some(u) = prev.user.as_ref() {
            u.fpu.save();
        }
        if let Some(u) = next.user.as_ref() {
            u.fpu.restore();
            cpu::wrmsr(cpu::MSR_KERNEL_GS_BASE, u.teb);
            let aspace = &u.process.aspace;
            let slot = &mut *cpu.sched.active_aspace.get();
            if !slot.as_ref().is_some_and(|a| Arc::ptr_eq(a, aspace)) {
                aspace.active_cpus.fetch_or(1 << cpu.index, Ordering::AcqRel);
                cpu::write_cr3(aspace.pml4());
                if let Some(old) = slot.replace(aspace.clone()) {
                    old.active_cpus.fetch_and(!(1 << cpu.index), Ordering::AcqRel);
                }
            }
        }
    }
    if let Some(top) = next.stack_top() {
        cpu.set_kernel_stack(top);
    }
}

/// Runs on the new thread right after a switch: releases the previous one.
fn finish_switch() {
    let cpu = percpu::this();
    // SAFETY: own CPU, interrupts disabled.
    let prev = unsafe { (*cpu.sched.prev.get()).take() };
    if let Some(prev) = prev {
        prev.on_cpu.store(false, Ordering::Release);
        if prev.state() == State::Dead && REAPER_STARTED.load(Ordering::Acquire) {
            // Its last reference may release things that sleep: the reaper
            // drops it (and so frees its stack, which we no longer run on).
            GRAVEYARD.lock().push(prev);
            REAPER_WAIT.wake_all();
        } else {
            drop(prev);
        }
    }
    spread(cpu);
}

/// Takes over the running thread's priority after a change; true if
/// something else should run now. Interrupts must be disabled.
fn refresh_current(cpu: &PerCpu) -> bool {
    let s = &cpu.sched;
    // SAFETY: own CPU, interrupts disabled.
    let Some(cur) = (unsafe { (*s.current.get()).as_deref() }) else { return false };
    let priority = cur.priority();
    s.current_priority.store(priority, Ordering::Relaxed);
    s.share.switch(cur.has(priority::MULTIMEDIA), cpu::rdtsc());
    let top = s.top_priority.load(Ordering::Relaxed);
    let better = top != NO_PRIORITY && (s.is_idle() || top > priority);
    if better {
        s.need_resched.store(true, Ordering::Relaxed);
    }
    rearm(cpu);
    better
}

#[unsafe(no_mangle)]
extern "C" fn opos_thread_start(t: *const Thread) -> ! {
    finish_switch();
    // SAFETY: the current-thread slot keeps the thread alive while it runs.
    let t = unsafe { &*t };
    let entry = unsafe { (*t.entry.get()).take() };
    let user = t.user.is_some();
    cpu::enable_interrupts();
    if user {
        crate::proc::start_user_thread();
    }
    if let Some(f) = entry {
        f();
    }
    exit_current();
}

/// Ends the current thread.
pub fn exit_current() -> ! {
    cpu::disable_interrupts();
    let cpu = percpu::this();
    // SAFETY: own CPU, interrupts disabled.
    let me = unsafe { (*cpu.sched.current.get()).as_ref().expect("no current thread") };
    assert!(!me.is_idle, "the idle thread cannot exit");
    // Abandons its mutants and satisfies waits for the thread.
    crate::proc::dispatcher::thread_ended(me);
    priority::thread_ended(me);
    me.set_state(State::Dead);
    me.exited.wake_all();
    schedule();
    unreachable!("a dead thread was scheduled again");
}

/// Sleeps until the TSC reaches `deadline`.
pub fn sleep_until(deadline: u64) {
    if cpu::rdtsc() >= deadline {
        return;
    }
    while cpu::rdtsc() < deadline {
        without_interrupts(|| {
            let cpu = percpu::this();
            // SAFETY: own CPU, interrupts disabled.
            let me = unsafe { (*cpu.sched.current.get()).clone().expect("no current thread") };
            assert!(!me.is_idle, "the idle thread cannot sleep");
            let seq = me.begin_wait();
            me.set_state(State::Sleeping);
            arm_wake_timer(deadline, me.clone(), seq);
            schedule();
            end_timed_wait(&me);
        });
    }
}

/// Wakes `t` at `deadline` if it is still in wait `seq` then. Interrupts
/// must be disabled; the entry goes on this CPU's timer list. The waiter
/// must call [`end_timed_wait`] once its wait is over.
pub(crate) fn arm_wake_timer(deadline: u64, t: Arc<Thread>, seq: u64) {
    let cpu = percpu::this();
    t.timer_cpu.store(cpu.index, Ordering::Relaxed);
    {
        let mut sleepers = cpu.sched.sleepers.lock();
        let pos = sleepers.partition_point(|(d, _, _)| *d <= deadline);
        sleepers.insert(pos, (deadline, t, seq));
        cpu.sched.next_wake.store(sleepers[0].0, Ordering::Relaxed);
    }
    rearm(cpu);
}

/// Ends the running thread's timed wait: its timer entry, if the timer has
/// not fired, is removed (it would otherwise keep the thread alive until the
/// deadline, which user programs choose), and an entry the timer is handling
/// right now no longer matches the wait.
pub(crate) fn end_timed_wait(me: &Thread) {
    me.begin_wait();
    let c = me.timer_cpu.swap(usize::MAX, Ordering::AcqRel);
    let Some(cpu) = percpu::get(c) else { return };
    let removed = {
        let mut sleepers = cpu.sched.sleepers.lock();
        let entry = sleepers.iter().position(|(_, t, _)| core::ptr::eq(Arc::as_ptr(t), me));
        let removed = entry.map(|i| sleepers.remove(i));
        cpu.sched.next_wake.store(sleepers.first().map_or(u64::MAX, |e| e.0), Ordering::Relaxed);
        removed
    };
    // Not the last reference: the caller is this thread.
    drop(removed);
}

/// Timer entries armed on CPU `index` (for the self-tests).
pub fn timer_entries(index: usize) -> usize {
    percpu::get(index).map_or(0, |c| c.sched.sleepers.lock().len())
}

pub fn sleep_us(us: u64) {
    sleep_until(cpu::rdtsc().saturating_add(time::us_to_ticks(us)));
}

pub fn sleep_ms(ms: u64) {
    sleep_us(ms.saturating_mul(1000));
}

/// Programs this CPU's timer for its next event, or stops it (tickless).
/// Must be called with interrupts disabled.
fn rearm(cpu: &PerCpu) {
    let s = &cpu.sched;
    let mut deadline = s.next_wake.load(Ordering::Relaxed).min(s.share.deadline());
    // SAFETY: own CPU, interrupts disabled.
    if let Some(cur) = unsafe { (*s.current.get()).as_deref() } {
        deadline = deadline.min(priority::boost_deadline(cur));
    }
    // Only a waiting thread that could actually take over needs a time slice;
    // arming for lower-priority waiters would fire again and again.
    if s.slice_contended() {
        deadline = deadline.min(s.timeslice_end.load(Ordering::Relaxed));
    }
    if deadline == u64::MAX {
        timer::disarm();
    } else {
        timer::arm(deadline);
    }
}

/// Local timer interrupt: wake expired sleepers, end time slices.
pub(crate) fn on_timer() {
    let cpu = percpu::this();
    let s = &cpu.sched;
    if !s.is_ready() {
        return;
    }
    let now = cpu::rdtsc();
    loop {
        let due = {
            let mut sleepers = s.sleepers.lock();
            let due = if sleepers.first().is_some_and(|(d, _, _)| *d <= now) { Some(sleepers.remove(0)) } else { None };
            s.next_wake.store(sleepers.first().map_or(u64::MAX, |e| e.0), Ordering::Relaxed);
            due
        };
        match due {
            Some((_, t, seq)) => {
                // Stale entries (the wait already ended) are ignored.
                if t.wait_seq.load(Ordering::Acquire) == seq {
                    wake(&t);
                }
            }
            None => break,
        }
    }
    // SAFETY: own CPU, interrupts disabled.
    let over = unsafe { (*s.current.get()).as_deref() }.is_some_and(|cur| priority::on_timer(s, cur, now));
    if over || s.slice_contended() && now >= s.timeslice_end.load(Ordering::Relaxed) {
        s.need_resched.store(true, Ordering::Relaxed);
    }
    rearm(cpu);
}

/// Reschedule IPI: another CPU queued work here, or changed the priority of
/// the running thread.
pub(crate) fn on_reschedule_ipi() {
    let cpu = percpu::this();
    let s = &cpu.sched;
    if !s.is_ready() {
        return;
    }
    refresh_current(cpu);
}

/// Called with interrupts off on every entry to the kernel from user mode
/// (system calls, interrupts and exceptions): the stretch in user mode
/// that ends here goes to the running thread's and this CPU's user time.
#[inline]
pub fn enter_from_user() {
    // Only this CPU writes its counters, and the running thread's, and
    // only with interrupts off: plain loads and stores, no locked
    // instructions (this runs on every system call). Other CPUs only read
    // them.
    let cpu = percpu::this();
    let since = cpu.stats.user_since.load(Ordering::Relaxed);
    if since == 0 {
        return;
    }
    cpu.stats.user_since.store(0, Ordering::Relaxed);
    let spent = cpu::rdtsc().saturating_sub(since);
    let add = |c: &core::sync::atomic::AtomicU64| c.store(c.load(Ordering::Relaxed).wrapping_add(spent), Ordering::Relaxed);
    add(&cpu.stats.user_tsc);
    // SAFETY: own CPU, interrupts disabled.
    if let Some(t) = unsafe { (*cpu.sched.current.get()).as_deref() } {
        add(&t.user_tsc);
        t.user_since.store(0, Ordering::Relaxed);
    }
}

/// Called with interrupts off right before the running thread returns to
/// user mode: its user time starts counting.
#[inline]
pub fn leave_to_user() {
    let cpu = percpu::this();
    let now = cpu::rdtsc();
    cpu.stats.user_since.store(now, Ordering::Relaxed);
    // SAFETY: own CPU, interrupts disabled.
    if let Some(t) = unsafe { (*cpu.sched.current.get()).as_deref() } {
        t.user_since.store(now, Ordering::Relaxed);
    }
}

/// Accounts the end of a halt period (called on interrupt entry and after `hlt`).
pub(crate) fn end_idle(cpu: &PerCpu) {
    let since = cpu.stats.idle_since.swap(0, Ordering::Relaxed);
    if since != 0 {
        cpu.stats.idle_tsc.fetch_add(cpu::rdtsc().saturating_sub(since), Ordering::Relaxed);
    }
}

/// The idle thread: run whatever is ready, else halt until an interrupt.
pub fn idle_loop() -> ! {
    loop {
        cpu::disable_interrupts();
        let cpu = percpu::this();
        let s = &cpu.sched;
        // Pairs with the fence in enqueue: we are marked idle before we look
        // at other queues, so a thread queued elsewhere is either seen here
        // or the enqueuing CPU sees us idle and kicks us.
        core::sync::atomic::fence(Ordering::SeqCst);
        if s.ready_count() == 0 && !s.need_resched() {
            if let Some(t) = steal(cpu, true, 0) {
                let mut rq = s.rq.lock();
                rq.push(t, cpu.index);
                s.publish(&rq);
            }
        }
        if s.ready_count() > 0 || s.need_resched() {
            schedule();
            continue;
        }
        rearm(cpu);
        cpu.stats.idle_since.store(cpu::rdtsc(), Ordering::Relaxed);
        cpu::enable_interrupts_and_halt();
        end_idle(cpu);
    }
}
