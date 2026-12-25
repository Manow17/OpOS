//! Kernel threads.

use super::priority::Inputs;
use super::wait::WaitQueue;
use crate::mm::kstack::KernelStack;
use crate::sync::RacyCell;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, AtomicU64, AtomicUsize, Ordering};

/// `Thread::queued_on` of a thread in no run queue.
pub(super) const NOWHERE: usize = usize::MAX;

pub type Entry = Box<dyn FnOnce() + Send + 'static>;

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// In a run queue, waiting for a CPU.
    Ready = 0,
    Running = 1,
    /// Waiting on a wait queue.
    Blocked = 2,
    /// Waiting for a timer deadline.
    Sleeping = 3,
    Dead = 4,
}

impl State {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Ready,
            1 => Self::Running,
            2 => Self::Blocked,
            3 => Self::Sleeping,
            _ => Self::Dead,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Running => "running",
            Self::Blocked => "blocked",
            Self::Sleeping => "sleeping",
            Self::Dead => "dead",
        }
    }
}

pub struct Thread {
    pub id: u64,
    pub name: String,
    /// The priority it runs at: 0-31, higher runs first (16 and above are
    /// for latency-critical work). Made of `inputs` by `priority`, the only
    /// one that writes it.
    pub(super) priority: AtomicU8,
    pub(super) inputs: RacyCell<Inputs>,
    /// `priority`'s: why it runs at another priority than its base.
    pub(super) flags: AtomicU8,
    /// `run_tsc` at which its boost ends.
    pub(super) boost_end: AtomicU64,
    /// From when (TSC) on the boost ends as soon as it goes to sleep.
    pub(super) boost_until: AtomicU64,
    /// The CPU whose run queue it is on, or `NOWHERE`, and the level there
    /// (both change under that queue's lock).
    pub(super) queued_on: AtomicUsize,
    pub(super) queued_level: AtomicU8,
    /// TSC when it last became ready.
    pub(super) ready_since: AtomicU64,
    /// TSC ticks it was ready without running, counted only while it is
    /// held back (`Standing::Lowered`).
    pub(super) waited: AtomicU64,
    /// Its level within the process's priority class (SetThreadPriority's
    /// value; the class and it make the base priority).
    pub level: AtomicI8,
    /// SetThreadPriorityBoost's flag, kept for GetThreadPriorityBoost.
    pub no_boost: AtomicBool,
    /// CPU index this thread is pinned to.
    pub affinity: Option<usize>,
    pub(super) is_idle: bool,
    pub(super) state: AtomicU8,
    /// True from the moment a CPU picks this thread until that CPU has
    /// finished switching away from it. Another CPU must not resume the
    /// thread before its registers are saved.
    pub(super) on_cpu: AtomicBool,
    pub(super) last_cpu: AtomicUsize,
    /// Saved stack pointer while switched out.
    pub(super) rsp: UnsafeCell<u64>,
    stack: Option<KernelStack>,
    pub(super) entry: UnsafeCell<Option<Entry>>,
    pub(super) exited: WaitQueue,
    /// TSC ticks spent running.
    pub run_tsc: AtomicU64,
    pub(super) slice_start: AtomicU64,
    pub switches: AtomicU64,
    /// TSC ticks spent in user mode (the rest of `run_tsc` is kernel
    /// time), counted when the thread enters the kernel from user mode.
    pub user_tsc: AtomicU64,
    /// TSC when the thread last went to user mode, 0 while it is in the
    /// kernel.
    pub user_since: AtomicU64,
    /// When the thread was made (a UTC FILETIME; 0 for the boot threads,
    /// made before the clock).
    pub created: u64,
    /// When it ended (a UTC FILETIME; 0 while it runs).
    pub exit_time: AtomicU64,
    /// Incremented at the start of every timed wait or sleep; a timer entry
    /// only wakes the thread if its sequence number is still current.
    pub(super) wait_seq: AtomicU64,
    /// CPU whose timer list holds this thread's current timed wait
    /// (usize::MAX if none).
    pub(super) timer_cpu: AtomicUsize,
    /// User-mode state, for threads that run user code.
    pub user: Option<crate::proc::UserThread>,
    /// Dispatcher state: signaled once the thread has ended; the mutants
    /// it owns.
    pub dispatch: crate::proc::dispatcher::ThreadState,
}

// SAFETY: the UnsafeCell fields are only accessed by the scheduler under its
// protocol (`rsp` by the CPU switching the thread, `entry` once at start);
// `inputs` only behind `priority::KEY`, also the raw pointers in it.
unsafe impl Sync for Thread {}
unsafe impl Send for Thread {}

impl Thread {
    pub(super) fn new(
        id: u64,
        name: &str,
        priority: u8,
        affinity: Option<usize>,
        is_idle: bool,
        stack: Option<KernelStack>,
        entry: Option<Entry>,
        user: Option<crate::proc::UserThread>,
    ) -> Self {
        Self {
            id,
            name: String::from(name),
            priority: AtomicU8::new(priority),
            inputs: Inputs::new(priority),
            flags: AtomicU8::new(0),
            boost_end: AtomicU64::new(0),
            boost_until: AtomicU64::new(0),
            queued_on: AtomicUsize::new(NOWHERE),
            queued_level: AtomicU8::new(0),
            ready_since: AtomicU64::new(0),
            waited: AtomicU64::new(0),
            level: AtomicI8::new(0),
            no_boost: AtomicBool::new(false),
            affinity,
            is_idle,
            state: AtomicU8::new(State::Ready as u8),
            on_cpu: AtomicBool::new(false),
            last_cpu: AtomicUsize::new(0),
            rsp: UnsafeCell::new(0),
            stack,
            entry: UnsafeCell::new(entry),
            exited: WaitQueue::new(),
            run_tsc: AtomicU64::new(0),
            slice_start: AtomicU64::new(0),
            switches: AtomicU64::new(0),
            user_tsc: AtomicU64::new(0),
            user_since: AtomicU64::new(0),
            created: if crate::time::tsc_hz() == 0 { 0 } else { crate::time::now_filetime() },
            exit_time: AtomicU64::new(0),
            wait_seq: AtomicU64::new(0),
            timer_cpu: AtomicUsize::new(usize::MAX),
            user,
            dispatch: crate::proc::dispatcher::ThreadState::new(),
        }
    }

    /// Starts a new wait; returns its sequence number.
    pub(super) fn begin_wait(&self) -> u64 {
        self.wait_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn is_user(&self) -> bool {
        self.user.is_some()
    }

    /// True for a CPU's idle thread.
    pub fn is_idle(&self) -> bool {
        self.is_idle
    }

    pub fn state(&self) -> State {
        State::from_u8(self.state.load(Ordering::Acquire))
    }

    /// True while no CPU runs it or is still switching away from it: its
    /// registers are saved.
    pub fn is_switched_out(&self) -> bool {
        !self.on_cpu.load(Ordering::Acquire)
    }

    pub(super) fn set_state(&self, s: State) {
        self.state.store(s as u8, Ordering::Release);
    }

    pub(super) fn transition(&self, from: State, to: State) -> bool {
        self.state.compare_exchange(from as u8, to as u8, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    pub fn last_cpu(&self) -> usize {
        self.last_cpu.load(Ordering::Relaxed)
    }

    /// (lowest, highest) addresses of the thread's kernel stack, if it owns one.
    pub fn stack_bounds(&self) -> Option<(u64, u64)> {
        self.stack.as_ref().map(|s| (s.bottom(), s.top()))
    }

    pub fn stack_top(&self) -> Option<u64> {
        self.stack.as_ref().map(KernelStack::top)
    }

    /// TSC ticks spent running, including the current time slice.
    pub fn run_time(&self) -> u64 {
        let done = self.run_tsc.load(Ordering::Relaxed);
        if self.state() == State::Running {
            done + crate::arch::cpu::rdtsc().saturating_sub(self.slice_start.load(Ordering::Relaxed))
        } else {
            done
        }
    }

    /// `waited`, including the wait that is going on.
    pub(super) fn wait_time(&self) -> u64 {
        let done = self.waited.load(Ordering::Relaxed);
        match self.state() {
            State::Ready => done + crate::arch::cpu::rdtsc().saturating_sub(self.ready_since.load(Ordering::Relaxed)),
            State::Running => done + self.last_wait(),
            _ => done,
        }
    }

    /// How long it was ready before it began to run, if not yet in `waited`.
    fn last_wait(&self) -> u64 {
        self.slice_start.load(Ordering::Relaxed).saturating_sub(self.ready_since.load(Ordering::Relaxed))
    }

    /// Adds the wait before the time slice that is ending to `waited`. (Its
    /// CPU's own; again in the same slice it adds nothing.)
    pub(super) fn count_wait(&self) {
        self.waited.fetch_add(self.last_wait(), Ordering::Relaxed);
        self.ready_since.store(self.slice_start.load(Ordering::Relaxed), Ordering::Relaxed);
    }

    /// TSC ticks spent in user mode, including a stretch in user mode that
    /// is still going on.
    pub fn user_time(&self) -> u64 {
        let done = self.user_tsc.load(Ordering::Relaxed);
        let since = self.user_since.load(Ordering::Relaxed);
        if since != 0 && self.state() == State::Running {
            done + crate::arch::cpu::rdtsc().saturating_sub(since)
        } else {
            done
        }
    }

    /// (kernel, user) TSC ticks: the time spent running, split by mode.
    pub fn times(&self) -> (u64, u64) {
        let user = self.user_time();
        (self.run_time().saturating_sub(user), user)
    }

    /// Blocks until the thread has exited.
    pub fn join(self: &Arc<Self>) {
        self.exited.wait_until(|| self.state() == State::Dead);
    }

    /// [`join`](Self::join) that gives up (false) once `interrupted` says so.
    pub fn join_interruptible(self: &Arc<Self>, interrupted: impl Fn() -> bool) -> bool {
        self.exited.wait_timeout(|| self.state() == State::Dead, None, interrupted) == super::WaitResult::Satisfied
    }
}
