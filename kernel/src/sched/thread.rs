//! Kernel threads.

use super::wait::WaitQueue;
use crate::mm::kstack::KernelStack;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};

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
    /// 0-31, higher runs first (16 and above are reserved for latency-critical work).
    pub priority: u8,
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
}

// SAFETY: the UnsafeCell fields are only accessed by the scheduler under its
// protocol (`rsp` by the CPU switching the thread, `entry` once at start).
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
    ) -> Self {
        Self {
            id,
            name: String::from(name),
            priority,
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
        }
    }

    pub fn state(&self) -> State {
        State::from_u8(self.state.load(Ordering::Acquire))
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

    pub(super) fn stack_top(&self) -> Option<u64> {
        self.stack.as_ref().map(KernelStack::top)
    }

    /// Blocks until the thread has exited.
    pub fn join(self: &Arc<Self>) {
        self.exited.wait_until(|| self.state() == State::Dead);
    }
}
