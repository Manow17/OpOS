//! `opos-crew`: threads that share a piece of work (`opos_gputypes::Crew`).
//! It uses kernel32 alone, so it runs in OpOS and in host tests on Windows.
//!
//! Waking a thread costs more than a small piece of work, so a run is open
//! rather than handed out:
//!
//! * a helper joins a run while it is open, and the caller works too. It
//!   closes the run when no job is left, and waits only for the helpers that
//!   are in it: one that was slow to wake finds the run closed, and delays
//!   nobody;
//! * a helper that has finished watches for the next run for a moment
//!   ([`WATCH`]) before it sleeps. The steps of a frame follow each other
//!   closely, so the first wakes the crew and the others find it awake;
//! * a run wakes no more helpers than it has jobs for, those that watch
//!   counted.
//!
//! Between frames every helper sleeps.
//!
//! Several devices of one process share one crew ([`shared`]), as more threads
//! than processors help nobody. The helpers are in one run at a time; whoever
//! comes meanwhile works alone, and has them for what is left when they are
//! free. So nobody waits for another's work, which may never end.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::arch::x86_64::_rdtsc;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use opos_gputypes::Crew;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn CreateSemaphoreW(security: usize, count: i32, most: i32, name: usize) -> usize;
    fn ReleaseSemaphore(h: usize, count: i32, before: *mut i32) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    fn GetCurrentThread() -> usize;
    fn GetThreadPriority(h: usize) -> i32;
    fn SetThreadPriority(h: usize, level: i32) -> i32;
}

const INFINITE: u32 = u32::MAX;

/// How long a thread watches for what it waits for before it sleeps, in the
/// processor's ticks: about a tenth of a millisecond.
const WATCH: u64 = 300_000;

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

/// A crew of `threads` with its caller, or as many as can be started; they
/// have the caller's priority.
pub fn start(threads: usize) -> Arc<dyn Crew> {
    let Some(shared) = Shared::new() else { return alone() };
    let mut team = Team { shared: Arc::new(shared), helpers: Vec::new() };
    team.enlist(threads.saturating_sub(1));
    if team.helpers.is_empty() { alone() } else { Arc::new(team) }
}

/// The crew of this process: started for the first who asks, whose number of
/// threads and priority it has, and ended with the last who uses it.
pub fn shared(threads: usize) -> Arc<dyn Crew> {
    static CREW: Slot = Slot { lock: UnsafeCell::new(0), crew: UnsafeCell::new(None) };
    /// The crew, while the lock is held.
    struct Slot {
        lock: UnsafeCell<usize>,
        crew: UnsafeCell<Option<Weak<dyn Crew>>>,
    }
    // SAFETY: `crew` is only touched under `lock`, below.
    unsafe impl Sync for Slot {}
    struct Unlock;
    impl Drop for Unlock {
        fn drop(&mut self) {
            // SAFETY: made where the lock is held, by the same thread.
            unsafe { ReleaseSRWLockExclusive(CREW.lock.get()) };
        }
    }
    // SAFETY: the word is an SRW lock, and nothing else touches it.
    unsafe { AcquireSRWLockExclusive(CREW.lock.get()) };
    let _unlock = Unlock;
    // SAFETY: we hold the lock.
    let crew = unsafe { &mut *CREW.crew.get() };
    if let Some(crew) = crew.as_ref().and_then(Weak::upgrade) {
        return crew;
    }
    let new = start(threads);
    *crew = Some(Arc::downgrade(&new));
    new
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

/// Watches for `seen` for a moment; whether it came.
fn watch(seen: impl Fn() -> bool) -> bool {
    // SAFETY: every x86-64 processor has the counter.
    let now = || unsafe { _rdtsc() };
    let start = now();
    while !seen() {
        if now().wrapping_sub(start) > WATCH {
            return false;
        }
        spin_loop();
    }
    true
}

type Work = *const (dyn Fn(usize) + Sync);

// The run's state, `Shared::run`: how many helpers are in it, whether it is
// open, whether its caller sleeps until the last helper leaves, and its
// number.
const INSIDE: u64 = 0xFFFF;
const OPEN: u64 = 1 << 16;
const ASLEEP: u64 = 1 << 17;
const NUMBER: u64 = 1 << 32;

/// What the crew's threads see.
struct Shared {
    run: AtomicU64,
    /// The run's work; None between runs.
    work: UnsafeCell<Option<(Work, usize)>>,
    /// The next job to take.
    next: AtomicUsize,
    /// Helpers that sleep, or are about to, and that nobody is waking.
    sleepers: AtomicUsize,
    /// One count for each of them that is woken.
    wake: Handle,
    /// One count when the last helper has left a run whose caller sleeps.
    done: Handle,
    /// Somebody has the helpers.
    taken: AtomicBool,
    quit: AtomicBool,
}

// SAFETY: `work` is written by the thread that took the helpers while the run is
// closed and nobody is in it, and read by helpers that joined after that;
// the rest is atomic or a handle.
unsafe impl Sync for Shared {}
// SAFETY: as above; the pointer in `work` is to something `Sync`.
unsafe impl Send for Shared {}

impl Shared {
    fn new() -> Option<Shared> {
        Some(Shared {
            run: AtomicU64::new(0),
            work: UnsafeCell::new(None),
            next: AtomicUsize::new(0),
            sleepers: AtomicUsize::new(0),
            wake: Handle::semaphore(0)?,
            done: Handle::semaphore(0)?,
            taken: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        })
    }

    /// Takes jobs until none is left. For who is in the run.
    fn work(&self) {
        // SAFETY: set before the run was opened, and not changed until
        // everybody has left it.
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

    /// Whether a run is open that a helper which did run `last` can join.
    fn offers(&self, last: u64) -> bool {
        let run = self.run.load(Ordering::SeqCst);
        run & OPEN != 0 && run / NUMBER != last
    }

    /// Joins the open run and works in it; returns its number (None: it was
    /// closed first).
    fn join(&self) -> Option<u64> {
        let enter = |run: u64| (run & OPEN != 0).then_some(run + 1);
        let run = self.run.try_update(Ordering::Acquire, Ordering::Relaxed, enter).ok()?;
        self.work();
        let left = self.run.fetch_sub(1, Ordering::AcqRel);
        if left & INSIDE == 1 && left & ASLEEP != 0 {
            self.done.release(1);
        }
        Some(run / NUMBER)
    }

    /// Sleeps until a run may be open that is not `last`.
    fn sleep(&self, last: u64) {
        self.sleepers.fetch_add(1, Ordering::SeqCst);
        // A run opened before it could see this sleeper: awake again, unless
        // its caller did see it, and a count is on its way.
        if self.offers(last) && self.sleepers.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
            return;
        }
        self.wake.wait();
    }

    /// Wakes so many helpers that `wanted` of `helpers` are awake.
    fn call(&self, helpers: usize, wanted: usize) {
        let missing = |sleepers: usize| wanted.saturating_sub(helpers - sleepers);
        let woken = self.sleepers.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| match missing(n) {
            0 => None,
            m => Some(n - m),
        });
        if let Ok(n) = woken {
            self.wake.release(missing(n));
        }
    }

    /// Closes the run and waits until every helper has left it.
    fn close(&self) {
        self.run.fetch_and(!OPEN, Ordering::AcqRel);
        let empty = || self.run.load(Ordering::Acquire) & INSIDE == 0;
        if !watch(empty) && self.run.fetch_or(ASLEEP, Ordering::AcqRel) & INSIDE != 0 {
            self.done.wait();
        }
    }
}

unsafe extern "system" fn helper(param: *mut c_void) -> u32 {
    // SAFETY: `start` gave this thread the reference.
    let shared = unsafe { Arc::from_raw(param.cast::<Shared>()) };
    let mut last = 0;
    loop {
        if !watch(|| shared.offers(last) || shared.quit.load(Ordering::Acquire)) {
            shared.sleep(last);
        }
        if shared.quit.load(Ordering::Acquire) {
            return 0;
        }
        last = shared.join().unwrap_or(last);
    }
}

struct Team {
    shared: Arc<Shared>,
    helpers: Vec<Handle>,
}

impl Team {
    /// Starts `n` helpers, or as many as can be.
    fn enlist(&mut self, n: usize) {
        for _ in 0..n {
            let param = Arc::into_raw(self.shared.clone());
            // SAFETY: `helper` takes the reference over.
            let h = unsafe { CreateThread(0, 0, helper, param.cast_mut().cast(), 0, core::ptr::null_mut()) };
            if h == 0 {
                // SAFETY: the thread that would have taken it does not exist.
                drop(unsafe { Arc::from_raw(param) });
                return;
            }
            // SAFETY: the thread was just made.
            unsafe { SetThreadPriority(h, GetThreadPriority(GetCurrentThread())) };
            self.helpers.push(Handle(h));
        }
    }
}

impl Crew for Team {
    fn threads(&self) -> usize {
        self.helpers.len() + 1
    }

    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        /// Ends the run, also when the caller's own work panics.
        struct Finish<'a>(&'a Shared);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                let s = self.0;
                s.next.store(usize::MAX / 2, Ordering::Relaxed); // nothing more to take
                s.close();
                // SAFETY: nobody is in the run any more, and the helpers are ours.
                unsafe { *s.work.get() = None };
                s.taken.store(false, Ordering::Release);
            }
        }
        let s = &*self.shared;
        // Alone until the helpers are free and there is something for them.
        let mut first = 0;
        while first + 1 >= jobs || self.helpers.is_empty() || s.taken.swap(true, Ordering::Acquire) {
            if first >= jobs {
                return;
            }
            work(first);
            first += 1;
        }
        // SAFETY: the pointer's lifetime is taken off; `Finish` takes it out
        // again before `work` can end. Nobody is in the run, and the helpers
        // are ours.
        unsafe { *s.work.get() = Some((core::mem::transmute::<&(dyn Fn(usize) + Sync), Work>(work), jobs)) };
        s.next.store(first, Ordering::Relaxed);
        let before = s.run.load(Ordering::Relaxed);
        s.run.store((before | (NUMBER - 1)).wrapping_add(1) | OPEN, Ordering::SeqCst);
        let finish = Finish(s);
        s.call(self.helpers.len(), self.helpers.len().min(jobs - first - 1));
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

    /// The only test that asks for the shared one.
    #[test]
    fn a_process_shares_one() {
        let crews: Vec<_> = std::thread::scope(|s| {
            let all: Vec<_> = (0..8).map(|_| s.spawn(|| shared(3))).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(crews.iter().all(|c| Arc::ptr_eq(c, &crews[0])));
        assert_eq!((crews[0].threads(), shared(7).threads()), (3, 3));
        each_once(&*shared(5), 100);
        // It ends with its last user, and the next one starts another.
        let old = Arc::downgrade(&crews[0]);
        drop(crews);
        assert!(old.upgrade().is_none());
        assert_eq!(shared(2).threads(), 2);
    }

    /// A run that does not end keeps nobody else from working.
    #[test]
    fn nobody_waits_for_another() {
        let crew = start(4);
        let (inside, over) = (AtomicUsize::new(0), AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| {
                crew.run(4, &|_| {
                    inside.fetch_add(1, Ordering::SeqCst);
                    while !over.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                })
            });
            while inside.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            each_once(&*crew, 100);
            over.store(true, Ordering::SeqCst);
        });
        each_once(&*crew, 100);
    }

    #[test]
    fn callers_share_the_helpers() {
        let crew = start(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| (0..200).for_each(|_| each_once(&*crew, 50)));
            }
        });
    }

    #[test]
    fn helpers_sleep_between_runs() {
        let crew = start(4);
        for _ in 0..50 {
            each_once(&*crew, 100);
            // Long enough for some to fall asleep, and at times for all.
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
        let asleep = |crew: &Team| crew.shared.sleepers.load(Ordering::SeqCst);
        let mut team = Team { shared: Arc::new(Shared::new().unwrap()), helpers: Vec::new() };
        team.enlist(3);
        each_once(&team, 100);
        for _ in 0..500 {
            if asleep(&team) == 3 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{} of 3 helpers sleep", asleep(&team));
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
