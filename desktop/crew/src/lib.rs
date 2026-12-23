//! `opos-crew`: threads that share a piece of work (`opos_gputypes::Crew`).
//! It uses kernel32 alone, so it runs in OpOS and in host tests on Windows.
//!
//! A run gives each helper one waking; the caller works too, and whoever
//! finishes last wakes it.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use opos_gputypes::Crew;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn CreateSemaphoreW(security: usize, count: i32, most: i32, name: usize) -> usize;
    fn ReleaseSemaphore(h: usize, count: i32, before: *mut i32) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
}

const INFINITE: u32 = u32::MAX;

/// A crew of one: the caller.
pub fn alone() -> Arc<dyn Crew> {
    struct Alone;
    impl Crew for Alone {
        fn threads(&self) -> usize {
            1
        }
        fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
            (0..jobs).for_each(work);
        }
    }
    Arc::new(Alone)
}

/// A crew of `threads` with its caller, or as many as can be started.
pub fn start(threads: usize) -> Arc<dyn Crew> {
    let Some(shared) = Shared::new() else { return alone() };
    let shared = Arc::new(shared);
    let mut team = Team { shared, helpers: Vec::new() };
    for _ in 1..threads {
        let param = Arc::into_raw(team.shared.clone());
        // SAFETY: `helper` takes the reference over.
        let h = unsafe { CreateThread(0, 0, helper, param.cast_mut().cast(), 0, core::ptr::null_mut()) };
        if h == 0 {
            // SAFETY: the thread that would have taken it does not exist.
            drop(unsafe { Arc::from_raw(param) });
            break;
        }
        team.helpers.push(Handle(h));
    }
    if team.helpers.is_empty() { alone() } else { Arc::new(team) }
}

/// A handle of ours, closed when dropped.
struct Handle(usize);

impl Handle {
    fn semaphore(count: i32) -> Option<Handle> {
        // SAFETY: a plain call.
        let h = unsafe { CreateSemaphoreW(0, count, i32::MAX, 0) };
        (h != 0).then_some(Handle(h))
    }
    fn release(&self, count: usize) {
        // SAFETY: our semaphore.
        unsafe { ReleaseSemaphore(self.0, count as i32, core::ptr::null_mut()) };
    }
    fn wait(&self) {
        // SAFETY: our semaphore or thread.
        unsafe { WaitForSingleObject(self.0, INFINITE) };
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

type Work = *const (dyn Fn(usize) + Sync);

/// What the crew's threads see.
struct Shared {
    /// One count for each helper to wake.
    wake: Handle,
    /// One count when the last helper has finished.
    done: Handle,
    /// One count while nobody runs anything.
    turn: Handle,
    quit: AtomicBool,
    /// The work under way; None between runs.
    work: UnsafeCell<Option<(Work, usize)>>,
    next: AtomicUsize,
    busy: AtomicUsize,
}

// SAFETY: `work` is written by the thread that has the turn while no helper
// is awake, and read by helpers it woke after that; the rest is atomic or a
// handle.
unsafe impl Sync for Shared {}
// SAFETY: as above; the pointer in `work` is to something `Sync`.
unsafe impl Send for Shared {}

impl Shared {
    fn new() -> Option<Shared> {
        Some(Shared {
            wake: Handle::semaphore(0)?,
            done: Handle::semaphore(0)?,
            turn: Handle::semaphore(1)?,
            quit: AtomicBool::new(false),
            work: UnsafeCell::new(None),
            next: AtomicUsize::new(0),
            busy: AtomicUsize::new(0),
        })
    }

    /// Takes jobs until none is left.
    fn work(&self) {
        // SAFETY: set before this thread was woken, and not changed until
        // every thread woken has finished.
        let Some((work, jobs)) = (unsafe { *self.work.get() }) else { return };
        // SAFETY: `run` holds what it points to until then too.
        let work = unsafe { &*work };
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= jobs {
                return;
            }
            work(i);
        }
    }
}

unsafe extern "system" fn helper(param: *mut c_void) -> u32 {
    // SAFETY: `start` gave this thread the reference.
    let shared = unsafe { Arc::from_raw(param.cast::<Shared>()) };
    loop {
        shared.wake.wait();
        if shared.quit.load(Ordering::Acquire) {
            return 0;
        }
        shared.work();
        if shared.busy.fetch_sub(1, Ordering::AcqRel) == 1 {
            shared.done.release(1);
        }
    }
}

struct Team {
    shared: Arc<Shared>,
    helpers: Vec<Handle>,
}

impl Crew for Team {
    fn threads(&self) -> usize {
        self.helpers.len() + 1
    }

    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        let helpers = self.helpers.len().min(jobs.saturating_sub(1));
        if helpers == 0 {
            return (0..jobs).for_each(work);
        }
        /// Waits for the helpers, also when the caller's own work panics.
        struct Finish<'a>(&'a Shared);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                self.0.next.store(usize::MAX / 2, Ordering::Relaxed); // nothing more to take
                self.0.done.wait();
                // SAFETY: no helper is awake any more, and the turn is ours.
                unsafe { *self.0.work.get() = None };
                self.0.turn.release(1);
            }
        }
        let s = &*self.shared;
        s.turn.wait();
        // SAFETY: the pointer's lifetime is taken off; `Finish` takes it out
        // again before `work` can end. No helper is awake, and the turn is ours.
        unsafe { *s.work.get() = Some((core::mem::transmute::<&(dyn Fn(usize) + Sync), Work>(work), jobs)) };
        s.next.store(0, Ordering::Relaxed);
        s.busy.store(helpers, Ordering::Release);
        let finish = Finish(s);
        s.wake.release(helpers);
        s.work();
        drop(finish);
    }
}

impl Drop for Team {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        self.shared.wake.release(self.helpers.len());
        for h in &self.helpers {
            h.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn each_once(crew: &dyn Crew, jobs: usize) {
        let seen: Vec<AtomicUsize> = (0..jobs).map(|_| AtomicUsize::new(0)).collect();
        crew.run(jobs, &|i| {
            seen[i].fetch_add(1, Ordering::Relaxed);
        });
        assert!(seen.iter().all(|s| s.load(Ordering::Relaxed) == 1), "{jobs} jobs on {} threads", crew.threads());
    }

    #[test]
    fn every_job_runs_once() {
        for threads in [0, 1, 2, 3, 8] {
            let crew = start(threads);
            assert_eq!(crew.threads(), threads.max(1));
            for jobs in [0, 1, 2, 3, 7, 100, 1000] {
                for _ in 0..20 {
                    each_once(&*crew, jobs);
                }
            }
        }
        each_once(&*alone(), 10);
    }

    #[test]
    fn callers_take_turns() {
        let crew = start(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| (0..200).for_each(|_| each_once(&*crew, 50)));
            }
        });
    }

    #[test]
    fn a_panic_leaves_the_crew_usable() {
        let crew = start(3);
        let me = std::thread::current().id();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crew.run(1000, &|_| {
                if std::thread::current().id() == me {
                    panic!("the caller's own work");
                }
            });
        }));
        drop(r); // the helpers may have taken every job before the caller
        each_once(&*crew, 100);
    }
}
