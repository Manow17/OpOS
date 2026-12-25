//! The GPU thread (priority 16, like the kernel's other service threads):
//! it ends jobs and signals their fences, starts what waited for them,
//! calls what was asked for at a fence's value, and watches engines that
//! have jobs. Without jobs it sleeps without a timer.

use super::adapter;
use super::queue::Queue;
use crate::arch::cpu;
use crate::sched::{self, WaitQueue};
use crate::sync::SpinLock;
use crate::time;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const PRIORITY: u8 = 16;
/// How often engines with jobs are looked at.
const WATCH_US: u64 = 100_000;

struct Work {
    calls: Vec<Box<dyn FnOnce() + Send>>,
    queues: Vec<Arc<Queue>>,
}

static WORK: SpinLock<Work> = SpinLock::new(Work { calls: Vec::new(), queues: Vec::new() });
static THERE: AtomicBool = AtomicBool::new(false);
static SLEEPS: WaitQueue = WaitQueue::new();

/// Jobs the engines have.
static OUT: AtomicUsize = AtomicUsize::new(0);

/// When (TSC) a job that is held back for others has waited long enough;
/// MAX: none is.
static LATE: AtomicU64 = AtomicU64::new(u64::MAX);

pub fn start() {
    sched::spawn_with("gpu", PRIORITY, None, run);
}

/// Has the thread look around. From any context.
pub fn wake() {
    THERE.store(true, Ordering::Release);
    SLEEPS.wake_all();
}

/// Has `f` called by the thread, with no lock held, after what it was given
/// before.
pub fn later(f: Box<dyn FnOnce() + Send>) {
    WORK.lock().calls.push(f);
    wake();
}

/// Has the thread go on with `queue`. From any context.
pub fn look(queue: Arc<Queue>) {
    if !queue.listed.swap(true, Ordering::AcqRel) {
        WORK.lock().queues.push(queue);
    }
    wake();
}

/// Has the thread look at the queues that are held back at `at` (TSC), if
/// not before.
pub fn look_late(at: u64) {
    if at < LATE.fetch_min(at, Ordering::AcqRel) {
        wake(); // it sets its timer
    }
}

/// An engine took a job.
pub fn job_out() {
    if OUT.fetch_add(1, Ordering::AcqRel) == 0 {
        wake(); // it sets its timer
    }
}

/// One of them has ended.
pub fn job_back() {
    OUT.fetch_sub(1, Ordering::AcqRel);
}

fn run() {
    let mut next = 0;
    loop {
        let watching = OUT.load(Ordering::Acquire) > 0 || adapter::any_probing();
        if !watching {
            next = 0;
        } else if next == 0 {
            next = cpu::rdtsc().saturating_add(time::us_to_ticks(WATCH_US));
        }
        let until = LATE.load(Ordering::Acquire).min(if watching { next } else { u64::MAX });
        SLEEPS.wait_timeout(|| THERE.swap(false, Ordering::AcqRel), (until != u64::MAX).then_some(until), || false);
        if cpu::rdtsc() >= LATE.load(Ordering::Acquire) {
            LATE.store(u64::MAX, Ordering::Release);
            adapter::gates(|g| g.look());
        }
        let work = core::mem::replace(&mut *WORK.lock(), Work { calls: Vec::new(), queues: Vec::new() });
        for q in work.queues {
            q.listed.store(false, Ordering::Release);
            q.serve();
        }
        for f in work.calls {
            f();
        }
        if watching && cpu::rdtsc() >= next {
            next = 0;
            adapter::watch_all();
        }
    }
}
