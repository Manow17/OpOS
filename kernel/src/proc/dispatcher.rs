//! The dispatcher: signal state and waits for every waitable kernel object
//! (events, mutants, semaphores, timers, processes, threads, console
//! input, completion ports; file objects wait through their events).
//!
//! All signal state lives under one lock, so a wait for several objects
//! sees and takes them in one step: a wait-all is atomic. As on NT, the
//! thread that makes an object signaled also satisfies the waits it can:
//! it takes the object for the waiter (an auto-reset event is consumed, a
//! semaphore count taken, a mutant owned), records the result in the
//! waiter's wait block and wakes it. So a SetEvent on an auto-reset event
//! releases exactly one waiter, and a woken waiter never has to compete
//! for what it was woken for.
//!
//! Mutants are owned by threads. A thread that ends while owning mutants
//! abandons them: each becomes free and marked abandoned, and the next
//! thread to get it is told so (STATUS_ABANDONED_WAIT_0 + index).

use crate::ntstatus::*;
use crate::sched::{self, Thread};
use crate::sync::{SpinLock, SpinLockGuard};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;

pub const WAIT_0: NtStatus = 0;
/// Most objects one wait may name (MAXIMUM_WAIT_OBJECTS).
pub const MAX_WAIT_OBJECTS: usize = 64;

static LOCK: SpinLock<()> = SpinLock::new(());

/// Proof that the dispatcher lock is held.
pub struct Guard(SpinLockGuard<'static, ()>);

pub fn lock() -> Guard {
    Guard(LOCK.lock())
}

/// Data that only the holder of the dispatcher lock may touch.
pub struct DCell<T>(UnsafeCell<T>);

// SAFETY: every access goes through `get`, which needs the dispatcher lock.
unsafe impl<T: Send> Sync for DCell<T> {}
unsafe impl<T: Send> Send for DCell<T> {}

impl<T> DCell<T> {
    pub const fn new(v: T) -> Self {
        Self(UnsafeCell::new(v))
    }

    /// The contents. Borrowing the guard mutably makes overlapping
    /// borrows of dispatcher data impossible.
    pub fn get<'a>(&'a self, _g: &'a mut Guard) -> &'a mut T {
        // SAFETY: the dispatcher lock is held, and the guard is borrowed
        // mutably for as long as the reference lives.
        unsafe { &mut *self.0.get() }
    }
}

/// The dispatcher state every waitable object has.
pub struct Header {
    /// > 0 when signaled: 0/1 for events, timers, processes, threads and
    /// console input; the count for semaphores; for mutants 1 when free and
    /// 1 - recursion count when owned (NT's convention).
    pub signal: i32,
    /// Mutants: the owning thread.
    pub owner: Option<Arc<Thread>>,
    /// Mutants: freed by an ending thread and not taken since.
    pub abandoned: bool,
    waiters: Vec<Registration>,
}

impl Header {
    pub const fn new(signal: i32) -> Self {
        Self { signal, owner: None, abandoned: false, waiters: Vec::new() }
    }
}

/// A wait block's place in one object's list of waiters.
struct Registration {
    block: Arc<WaitBlock>,
    index: usize,
}

/// One thread's wait for one or more objects.
struct WaitBlock {
    thread: Arc<Thread>,
    objects: Vec<Waitable>,
    all: bool,
    alertable: bool,
    /// Set by the thread that satisfies the wait.
    result: DCell<Option<NtStatus>>,
}

/// What a thread has for the dispatcher: its signal state (signaled once
/// it has ended) and the mutants it owns.
pub struct ThreadState {
    pub header: DCell<Header>,
    owned: DCell<Vec<Arc<crate::proc::sync::Mutant>>>,
}

impl ThreadState {
    pub const fn new() -> Self {
        Self { header: DCell::new(Header::new(0)), owned: DCell::new(Vec::new()) }
    }
}

/// An object a thread can wait for.
#[derive(Clone)]
pub enum Waitable {
    Event(Arc<crate::proc::event::Event>),
    Mutant(Arc<crate::proc::sync::Mutant>),
    Semaphore(Arc<crate::proc::sync::Semaphore>),
    Timer(Arc<crate::proc::sync::Timer>),
    Process(Arc<crate::proc::Process>),
    Thread(Arc<Thread>),
    /// Signaled while the console has input events queued.
    ConsoleInput(Arc<crate::wincon::Console>),
    /// An I/O completion port: signaled while packets are queued (a wait
    /// takes none).
    Port(Arc<crate::io::Port>),
    /// A thread's message queue: signaled while what its thread waits for
    /// is there (a wait takes nothing).
    Queue(Arc<crate::gui::queue::Queue>),
}

impl Waitable {
    fn header(&self) -> &DCell<Header> {
        match self {
            Waitable::Event(e) => &e.header,
            Waitable::Mutant(m) => &m.header,
            Waitable::Semaphore(s) => &s.header,
            Waitable::Timer(t) => &t.header,
            Waitable::Process(p) => &p.signal,
            Waitable::Thread(t) => &t.dispatch.header,
            Waitable::ConsoleInput(c) => &c.input_signal,
            Waitable::Port(p) => &p.header,
            Waitable::Queue(q) => &q.header,
        }
    }

    /// True if both name the same object.
    pub fn same(&self, other: &Waitable) -> bool {
        core::ptr::eq(self.header(), other.header())
    }
}

/// Whether `w` would satisfy a wait by `t` now.
fn signaled(g: &mut Guard, w: &Waitable, t: &Arc<Thread>) -> bool {
    let h = w.header().get(g);
    match w {
        Waitable::Mutant(_) => h.signal > 0 || h.owner.as_ref().is_some_and(|o| Arc::ptr_eq(o, t)),
        _ => h.signal > 0,
    }
}

/// Takes `w` for `t` (which must satisfy [`signaled`]); returns true if it
/// was an abandoned mutant.
fn acquire(g: &mut Guard, w: &Waitable, t: &Arc<Thread>) -> bool {
    match w {
        Waitable::Event(e) => {
            if !e.manual {
                e.header.get(g).signal = 0;
            }
            false
        }
        Waitable::Timer(tm) => {
            if !tm.manual {
                tm.header.get(g).signal = 0;
            }
            false
        }
        Waitable::Semaphore(s) => {
            s.header.get(g).signal -= 1;
            false
        }
        Waitable::Mutant(m) => {
            let h = m.header.get(g);
            let first = h.owner.is_none();
            if first {
                h.owner = Some(t.clone());
            }
            h.signal = h.signal.saturating_sub(1);
            let abandoned = core::mem::replace(&mut h.abandoned, false);
            if first {
                t.dispatch.owned.get(g).push(m.clone());
            }
            abandoned
        }
        Waitable::Process(_) | Waitable::Thread(_) | Waitable::ConsoleInput(_) | Waitable::Port(_) | Waitable::Queue(_) => false,
    }
}

/// Satisfies the wait if it can be satisfied now; returns its status.
fn try_satisfy(g: &mut Guard, objects: &[Waitable], all: bool, t: &Arc<Thread>) -> Option<NtStatus> {
    if all {
        for o in objects {
            if !signaled(g, o, t) {
                return None;
            }
        }
        let mut abandoned = false;
        for o in objects {
            abandoned |= acquire(g, o, t);
        }
        Some(if abandoned { ABANDONED_WAIT_0 } else { WAIT_0 })
    } else {
        for (i, o) in objects.iter().enumerate() {
            if signaled(g, o, t) {
                let abandoned = acquire(g, o, t);
                return Some(if abandoned { ABANDONED_WAIT_0 } else { WAIT_0 } + i as NtStatus);
            }
        }
        None
    }
}

fn unregister(g: &mut Guard, b: &Arc<WaitBlock>) {
    for o in &b.objects {
        o.header().get(g).waiters.retain(|r| !Arc::ptr_eq(&r.block, b));
    }
}

/// Satisfies the waits that `w` (just made more signaled) allows, oldest
/// first, and wakes their threads. Call with the lock held after every
/// change that can signal an object.
pub fn wake_waiters(g: &mut Guard, w: &Waitable) {
    let mut i = 0;
    loop {
        let (block, index) = {
            let h = w.header().get(g);
            // Nothing more to give. (A wait for a mutant its own thread
            // owns never needs a wake-up: it is satisfied when it starts.)
            if h.signal <= 0 {
                return;
            }
            match h.waiters.get(i) {
                Some(r) => (r.block.clone(), r.index),
                None => return,
            }
        };
        if let Some(status) = try_block(g, &block, w, index) {
            *block.result.get(g) = Some(status);
            unregister(g, &block);
            sched::wake(&block.thread);
            // The block left this list: the next one is now at `i`.
        } else {
            i += 1;
        }
    }
}

/// Whether `block`'s thread may be given an object now. A suspended thread
/// takes nothing (on Windows its wait is set aside while it is suspended;
/// it looks again once resumed), and neither does one in an alertable wait
/// that an APC has ended (it returns STATUS_USER_APC instead).
fn may_take(block: &WaitBlock) -> bool {
    !crate::proc::is_suspended(&block.thread) && !(block.alertable && crate::proc::apc::pending_for(&block.thread))
}

/// The status if `block` can be satisfied now that `w` (its object number
/// `index`) is signaled.
fn try_block(g: &mut Guard, block: &WaitBlock, w: &Waitable, index: usize) -> Option<NtStatus> {
    if !may_take(block) {
        None
    } else if block.all {
        try_satisfy(g, &block.objects, true, &block.thread)
    } else if signaled(g, w, &block.thread) {
        let abandoned = acquire(g, w, &block.thread);
        Some(if abandoned { ABANDONED_WAIT_0 } else { WAIT_0 } + index as NtStatus)
    } else {
        None
    }
}

/// Waits for `objects` (any one, or all of them at once) with the lock
/// already held (so that NtSignalAndWaitForSingleObject's signal and wait
/// are one step). `deadline` is a TSC value (None = forever); a wait that
/// cannot be satisfied at once and whose deadline has passed returns
/// STATUS_TIMEOUT without sleeping. Returns STATUS_WAIT_0 + index (wait-any),
/// STATUS_WAIT_0 (wait-all), STATUS_ABANDONED_WAIT_0 (+ index for wait-any)
/// when an abandoned mutant was taken, STATUS_TIMEOUT, or
/// STATUS_THREAD_IS_TERMINATING when `interrupted()` became true.
///
/// An `alertable` wait returns STATUS_USER_APC when user APCs are queued to
/// the thread, or once one is (see `apc`), even if its objects are
/// signaled: Windows (10 and later) looks at the APCs first.
///
/// A thread that is suspended while it waits takes no object until it is
/// resumed, and does not time out while suspended: once resumed it looks at
/// its objects before its timeout (as on Windows, where a wait that was
/// suspended past its timeout still takes an object signaled meanwhile).
pub fn wait_locked(mut g: Guard, objects: &[Waitable], all: bool, deadline: Option<u64>, alertable: bool, interrupted: impl Fn() -> bool) -> Result<NtStatus, NtStatus> {
    let me = sched::current();
    let apc = || alertable && crate::proc::apc::pending();
    if apc() {
        return Ok(USER_APC);
    }
    let suspended = || crate::proc::is_suspended(&me);
    let expired = |d: Option<u64>| d.is_some_and(|d| crate::arch::cpu::rdtsc() >= d);
    if !suspended() {
        if let Some(s) = try_satisfy(&mut g, objects, all, &me) {
            return Ok(s);
        }
        if expired(deadline) {
            return Ok(TIMEOUT);
        }
    }
    if interrupted() {
        return Ok(THREAD_IS_TERMINATING);
    }
    let mut list = Vec::new();
    if list.try_reserve_exact(objects.len()).is_err() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    list.extend(objects.iter().cloned());
    let block = Arc::new(WaitBlock { thread: me.clone(), objects: list, all, alertable, result: DCell::new(None) });
    for (index, o) in objects.iter().enumerate() {
        let added = {
            let w = &mut o.header().get(&mut g).waiters;
            let ok = w.try_reserve(1).is_ok();
            if ok {
                w.push(Registration { block: block.clone(), index });
            }
            ok
        };
        if !added {
            unregister(&mut g, &block);
            return Err(INSUFFICIENT_RESOURCES);
        }
    }
    loop {
        if let Some(s) = *block.result.get(&mut g) {
            return Ok(s);
        }
        let status = if interrupted() {
            Some(THREAD_IS_TERMINATING)
        } else if apc() {
            Some(USER_APC)
        } else {
            None
        };
        if let Some(s) = status {
            unregister(&mut g, &block);
            return Ok(s);
        }
        // Signalers pass over a suspended thread, so once it is resumed it
        // looks at its objects itself.
        let was_suspended = suspended();
        if !was_suspended {
            if let Some(s) = try_satisfy(&mut g, objects, all, &me) {
                unregister(&mut g, &block);
                return Ok(s);
            }
            if expired(deadline) {
                unregister(&mut g, &block);
                return Ok(TIMEOUT);
            }
        }
        // Suspended: no deadline until the resume, which wakes it.
        sched::block_releasing(g.0, if was_suspended { None } else { deadline }, || interrupted() || apc() || (was_suspended && !suspended()));
        g = lock();
    }
}

/// [`wait_locked`] that takes the lock itself.
pub fn wait(objects: &[Waitable], all: bool, deadline: Option<u64>, alertable: bool, interrupted: impl Fn() -> bool) -> Result<NtStatus, NtStatus> {
    wait_locked(lock(), objects, all, deadline, alertable, interrupted)
}

/// Marks `w` signaled (signal state 1) and satisfies the waits it allows.
pub fn signal(w: &Waitable) {
    let mut g = lock();
    w.header().get(&mut g).signal = 1;
    wake_waiters(&mut g, w);
}

/// Called as thread `t` ends: its mutants are abandoned and the thread
/// object becomes signaled.
pub fn thread_ended(t: &Arc<Thread>) {
    let owned = {
        let mut g = lock();
        let owned = core::mem::take(t.dispatch.owned.get(&mut g));
        for m in &owned {
            let h = m.header.get(&mut g);
            h.owner = None;
            h.signal = 1;
            h.abandoned = true;
            wake_waiters(&mut g, &Waitable::Mutant(m.clone()));
        }
        t.dispatch.header.get(&mut g).signal = 1;
        wake_waiters(&mut g, &Waitable::Thread(t.clone()));
        owned
    };
    drop(owned); // outside the lock
}

/// Removes `m` from `t`'s owned mutants (it was released).
pub(crate) fn disown(g: &mut Guard, t: &Arc<Thread>, m: &crate::proc::sync::Mutant) {
    let owned = t.dispatch.owned.get(g);
    if let Some(i) = owned.iter().position(|x| core::ptr::eq(Arc::as_ptr(x), m)) {
        // Not the last reference: the caller holds one.
        let _ = owned.swap_remove(i);
    }
}

/// Records that `t` owns `m` (a mutant created owned).
pub(crate) fn own(g: &mut Guard, t: &Arc<Thread>, m: &Arc<crate::proc::sync::Mutant>) {
    t.dispatch.owned.get(g).push(m.clone());
}

/// Mutants `t` owns (for the self-tests).
pub fn owned_count(t: &Thread) -> usize {
    let mut g = lock();
    t.dispatch.owned.get(&mut g).len()
}
