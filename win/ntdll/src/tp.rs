//! The Windows thread pool, in user mode: the `Tp*` functions kernel32's
//! `CreateThreadpoolWork`, `SetThreadpoolTimer`, `CreateThreadpoolWait`,
//! `CreateThreadpoolCleanupGroup` and the rest are built on, and
//! `RtlQueueWorkItem` (`QueueUserWorkItem`).
//!
//! * A **pool** has worker threads that take callbacks from three queues
//!   (high, normal and low priority). A work object is queued once however
//!   often it was submitted and goes back to the tail of its queue when a
//!   callback of it starts and more are pending, so work objects take turns
//!   (`A B C A` for A submitted twice) as on Windows. Workers are started
//!   on demand, one per processor at once, then one more whenever the queue
//!   has made no progress for a while (the callbacks that are running may be
//!   waiting for each other), up to the pool's maximum (500 by default). An
//!   idle worker above the minimum leaves after ten seconds. The default
//!   pool is made at its first use.
//! * **Timers** are kept by one thread that sleeps until the next due time
//!   and queues the callback of every timer that is due. **Waits** are kept
//!   by threads that each wait on up to 63 handles and an event that tells
//!   them the set changed; a wait that is signaled or times out queues its
//!   callback and is not waiting any more (it has to be set again).
//! * **I/O objects** get a callback for every overlapped operation of a
//!   file (see [`io`]).
//! * **Cleanup groups** hold the objects made with them until they are
//!   freed (an object the application closed stays while callbacks of it
//!   are queued or running): closing the members closes every object that
//!   was not closed yet, calls the group's cancel callback for each,
//!   optionally cancels callbacks that have not started and waits for the
//!   ones that have.
//! * A callback may ask the pool to do something when it returns (set an
//!   event, release a semaphore or a mutex, leave a critical section, free
//!   a library), tell it it may run long (a thread is added for the queue
//!   behind it) or let go of the object it was called for.
//!
//! When the process shuts down (its DLLs get their process detach) the
//! threads of the pools are gone, whatever their callbacks were doing: the
//! calls that wait for callbacks then do nothing, as on Windows.
//!
//! One lock guards everything; user callbacks and the loader are never
//! called with it held. Services of other processes are not involved: a pool
//! serves its own process only.

use crate::ldr::{LdrAddRefDll, LdrUnloadDll};
use crate::nt::{NtClose, NtCreateEvent, NtCreateThreadEx, NtQuerySystemTime, NtReleaseMutant, NtReleaseSemaphore, NtSetEvent, NtTestAlert, NtWaitForMultipleObjects};
use crate::sync::{CondVar, RtlLeaveCriticalSection, SrwLock};
use crate::teb;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ptr;
use opos_winabi::peb as P;

mod io;

const STATUS_SUCCESS: i32 = 0;
const STATUS_TIMEOUT: i32 = 0x102;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
const STATUS_TOO_MANY_THREADS: i32 = 0xC000_0129u32 as i32;

const WAIT_OBJECT_0: u32 = 0;
const WAIT_ABANDONED_0: u32 = 0x80;
const WAIT_TIMEOUT: u32 = 258;

const CURRENT_PROCESS: usize = usize::MAX;
const CURRENT_THREAD: usize = usize::MAX - 1;
const THREAD_ALL_ACCESS: usize = 0x1F_FFFF;
const EVENT_ALL_ACCESS: usize = 0x1F_0003;
/// NtWaitForMultipleObjects: wait for all at once, or for any.
const WAIT_ALL: usize = 0;
const WAIT_ANY: usize = 1;

/// Threads a pool may have unless told otherwise.
const DEFAULT_MAX_THREADS: u32 = 500;
/// Handles one wait thread takes (MAXIMUM_WAIT_OBJECTS less its own event).
const MAX_WAITS_PER_THREAD: usize = 63;
/// An idle worker above the pool's minimum leaves after this long (10 s).
const IDLE_TIME: i64 = 100_000_000;
/// A queue with no progress this long (40 ms) gets one more worker.
const STARVATION: i64 = 400_000;
/// No sleep is longer than an hour (the threads look at the clock again).
const LONGEST_SLEEP: i64 = 36_000_000_000;

const PRIORITY_COUNT: usize = 3;
/// TP_CALLBACK_PRIORITY_NORMAL.
const PRIORITY_NORMAL: usize = 1;

/// WT_EXECUTELONGFUNCTION, a flag of `QueueUserWorkItem`.
const WT_EXECUTELONGFUNCTION: u32 = 0x10;

// ------------------------------------------------------------ the state ----

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Work,
    Timer,
    Wait,
    Io,
    /// `TrySubmitThreadpoolCallback`: one callback, no handle.
    Simple,
}

/// A TP_WORK, TP_TIMER, TP_WAIT or TP_IO (or the object of one simple callback).
/// Its fields are guarded by [`LOCK`].
struct Object {
    kind: Kind,
    pool: *mut Pool,
    callback: usize,
    context: usize,
    priority: usize,
    long: bool,
    group: *mut Group,
    group_index: usize,
    cancel_callback: usize,
    /// A library the environment keeps loaded while the object exists.
    library: usize,
    /// Callbacks queued and not started.
    pending: u32,
    /// Callbacks running and still associated with the object: what
    /// waiting for its callbacks waits for.
    running: u32,
    /// Callbacks running, associated or not (one that called
    /// `TpDisassociateCallback` too): what closing its cleanup group's
    /// members waits for.
    executing: u32,
    in_queue: bool,
    closed: bool,
    /// The handle held by the application, each pending callback and each
    /// running one (until it returns, associated or not), and the
    /// registration of a timer or a wait.
    refs: u32,
    /// Waits for the callbacks of this timer or wait that cancel the ones
    /// not started, under way: setting the timer or the wait does nothing
    /// meanwhile.
    cancelling: u32,
    /// Set and not stopped (a one-shot timer that fired stays set).
    timer_set: bool,
    /// In the timer list: due to fire.
    timer_linked: bool,
    /// Absolute NT time (100 ns since 1601).
    due: i64,
    period_ms: u32,
    wait_set: bool,
    wait_handle: usize,
    wait_deadline: i64,
    wait_group: *mut WaitGroup,
    /// The number of its latest setting (see `State::settings`).
    wait_setting: u64,
    /// The first setting whose signals still count: those before it were
    /// cancelled, or another object's at this address.
    wait_since: u64,
    /// What the pending callbacks of a wait are called with, oldest first.
    results: Vec<u32>,
    /// What an I/O object's callbacks are called with.
    io: io::Operations,
}

struct Pool {
    cv: CondVar,
    queue: [VecDeque<*mut Object>; PRIORITY_COUNT],
    /// Objects in the queues.
    queued: usize,
    threads: u32,
    /// Workers asleep waiting for the queue.
    idle: u32,
    min: u32,
    max: u32,
    stack_reserve: usize,
    stack_commit: usize,
    /// The application's handle and every object.
    refs: usize,
    shutdown: bool,
    /// Callbacks started so far, to see whether the queue moves.
    dequeued: u64,
    starve_mark: u64,
    starve_due: i64,
}

struct Group {
    members: Vec<*mut Object>,
}

struct WaitGroup {
    /// Set to make the thread look at `waits` again.
    event: usize,
    waits: Vec<*mut Object>,
}

struct State {
    timers: Vec<*mut Object>,
    timer_thread: bool,
    wait_groups: Vec<*mut WaitGroup>,
    /// How often a wait was set: every setting gets a number of its own,
    /// which tells it from others of the same object and the same handle
    /// value (both come back soon after they were freed).
    settings: u64,
    /// Pools that watch their queue for progress.
    watched: Vec<*mut Pool>,
    default_pool: *mut Pool,
    /// Libraries to free once the lock is released.
    unloads: Vec<usize>,
}

struct Global {
    lock: SrwLock,
    /// Some callback finished or was cancelled.
    done: CondVar,
    /// The timer thread has to look at the timers again.
    timer_cv: CondVar,
    state: UnsafeCell<State>,
}

// SAFETY: `state` is only touched with `lock` held; the condition variables
// are made for sharing.
unsafe impl Sync for Global {}

static LOCK: Global = Global {
    lock: SrwLock::new(),
    done: CondVar::new(),
    timer_cv: CondVar::new(),
    state: UnsafeCell::new(State { timers: Vec::new(), timer_thread: false, wait_groups: Vec::new(), settings: 0, watched: Vec::new(), default_pool: ptr::null_mut(), unloads: Vec::new() }),
};

fn lock() {
    LOCK.lock.exclusive();
}

/// Releases the lock, then frees the libraries callbacks asked to have freed
/// (the loader is not called with the lock held).
fn unlock() {
    // SAFETY: the caller holds the lock.
    let unloads = unsafe { core::mem::take(&mut st().unloads) };
    LOCK.lock.release_exclusive();
    for m in unloads {
        let _ = LdrUnloadDll(m);
    }
}

/// The state; the lock must be held, and the reference must not outlive the
/// statement it is used in.
///
/// # Safety
/// The caller holds the lock.
#[allow(clippy::mut_from_ref)]
unsafe fn st() -> &'static mut State {
    // SAFETY: the caller's contract.
    unsafe { &mut *LOCK.state.get() }
}

/// Sleeps on `cv` with the lock released, for `timeout` (NT units, relative
/// when negative) or forever. False if the time passed.
fn sleep_on(cv: &CondVar, timeout: Option<i64>) -> bool {
    cv.sleep_exclusive(&LOCK.lock, timeout)
}

fn now() -> i64 {
    let mut t = 0u64;
    // SAFETY: a valid out pointer.
    unsafe { NtQuerySystemTime(&raw mut t as usize) };
    t as i64
}

/// The absolute time a due time of the API stands for: negative values are
/// relative to now, others absolute.
fn absolute(due: i64, now: i64) -> i64 {
    if due < 0 { now.saturating_sub(due) } else { due }
}

/// Whether ExitProcess has ended the other threads and the DLLs get their
/// process detach.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDllShutdownInProgress() -> u8 {
    /// PEB_LDR_DATA.ShutdownInProgress.
    const SHUTDOWN_IN_PROGRESS: usize = 0x48;
    // SAFETY: the PEB, and the loader's data it points at from the start.
    unsafe { teb::get::<u8>(teb::get::<*mut u8>(teb::peb(), P::LDR), SHUTDOWN_IN_PROGRESS) }
}

fn processors() -> u32 {
    // SAFETY: a PEB field.
    unsafe { teb::get::<u32>(teb::peb(), P::NUMBER_OF_PROCESSORS) }.clamp(1, 64)
}

/// Starts a thread of this process that runs `start(argument)`.
fn create_thread(start: unsafe extern "system" fn(usize) -> u32, argument: usize, commit: usize, reserve: usize) -> bool {
    // OBJECT_ATTRIBUTES with nothing in it.
    let mut attributes = [0u64; 6];
    attributes[0] = 48;
    let mut h = 0usize;
    // SAFETY: valid pointers; `start` is a thread start routine.
    let s = unsafe { NtCreateThreadEx(&raw mut h as usize, THREAD_ALL_ACCESS, attributes.as_mut_ptr() as usize, CURRENT_PROCESS, start as usize, argument, 0, 0, commit, reserve, 0) };
    if s < 0 {
        return false;
    }
    // SAFETY: the handle just made.
    unsafe { NtClose(h) };
    true
}

// ------------------------------------------------------------ lifetimes ----

/// Drops `n` references of `o`; the last one frees it.
///
/// # Safety
/// The lock is held and `o` has at least `n` references.
unsafe fn unref(o: *mut Object, n: u32) {
    // SAFETY: the caller's contract.
    unsafe {
        (*o).refs -= n;
        if (*o).refs == 0 {
            destroy(o);
        }
    }
}

/// # Safety
/// The lock is held; nothing refers to `o` any more.
unsafe fn destroy(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        leave_group(o);
        let pool = (*o).pool;
        if (*o).library != 0 {
            st().unloads.push((*o).library);
        }
        drop(Box::from_raw(o));
        (*pool).refs -= 1;
        retire(pool);
    }
}

/// A pool nothing refers to any more has its workers leave and is freed with
/// the last of them.
///
/// # Safety
/// The lock is held.
unsafe fn retire(p: *mut Pool) {
    // SAFETY: the caller's contract.
    unsafe {
        if (*p).refs != 0 {
            return;
        }
        (*p).shutdown = true;
        if (*p).threads == 0 {
            free_pool(p);
        } else {
            (*p).cv.wake_all();
        }
    }
}

/// # Safety
/// The lock is held; no thread uses the pool.
unsafe fn free_pool(p: *mut Pool) {
    // SAFETY: the caller's contract.
    unsafe {
        st().watched.retain(|&w| w != p);
        drop(Box::from_raw(p));
    }
}

/// Takes `o` out of its cleanup group.
///
/// # Safety
/// The lock is held.
unsafe fn leave_group(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        let g = (*o).group;
        if g.is_null() {
            return;
        }
        let i = (*o).group_index;
        let members = &mut (*g).members;
        members.swap_remove(i);
        if let Some(&moved) = members.get(i) {
            (*moved).group_index = i;
        }
        (*o).group = ptr::null_mut();
    }
}

// ----------------------------------------------------------- the queue ----

/// Starts a worker of `p`.
///
/// # Safety
/// The lock is held.
unsafe fn spawn_worker(p: *mut Pool) -> bool {
    // SAFETY: the caller's contract.
    unsafe {
        (*p).threads += 1;
        if create_thread(worker, p as usize, (*p).stack_commit, (*p).stack_reserve) {
            true
        } else {
            (*p).threads -= 1;
            false
        }
    }
}

/// Makes sure the timer thread runs.
///
/// # Safety
/// The lock is held.
unsafe fn ensure_timer_thread() {
    // SAFETY: the caller's contract.
    unsafe {
        if !st().timer_thread && create_thread(timer_main, 0, 0, 0) {
            st().timer_thread = true;
        }
    }
}

/// Something is waiting in the queue of `p`: wake a worker, and start one if
/// the queue is longer than the workers asleep.
///
/// # Safety
/// The lock is held.
unsafe fn kick(p: *mut Pool, long: bool) {
    // SAFETY: the caller's contract.
    unsafe {
        (*p).cv.wake_one();
        if (*p).queued <= (*p).idle as usize || (*p).threads >= (*p).max {
            return;
        }
        if long || (*p).threads < processors().max((*p).min) {
            spawn_worker(p);
        } else if (*p).starve_due == 0 {
            // Callbacks that wait for each other need more threads: look
            // again soon, and add one if nothing was taken from the queue.
            (*p).starve_due = now() + STARVATION;
            (*p).starve_mark = (*p).dequeued;
            st().watched.push(p);
            ensure_timer_thread();
            LOCK.timer_cv.wake_all();
        }
    }
}

/// Queues one callback of `o` (with `result` for a wait).
///
/// # Safety
/// The lock is held.
unsafe fn post(o: *mut Object, result: u32) {
    // SAFETY: the caller's contract.
    unsafe {
        (*o).pending += 1;
        (*o).refs += 1;
        if (*o).kind == Kind::Wait {
            (*o).results.push(result);
        }
        if !(*o).in_queue {
            enqueue(o);
        }
    }
}

/// # Safety
/// The lock is held; `o` is not queued.
unsafe fn enqueue(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        let p = (*o).pool;
        (*p).queue[(*o).priority].push_back(o);
        (*p).queued += 1;
        (*o).in_queue = true;
        kick(p, (*o).long);
    }
}

/// Takes `o`'s callbacks that have not started out of the queue.
///
/// # Safety
/// The lock is held.
unsafe fn cancel_pending(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        if (*o).pending == 0 {
            return;
        }
        let p = (*o).pool;
        (*p).queue[(*o).priority].retain(|&q| q != o);
        (*p).queued -= 1;
        (*o).in_queue = false;
        let n = (*o).pending;
        (*o).pending = 0;
        (*o).results.clear();
        (*o).io.clear();
        LOCK.done.wake_all();
        unref(o, n);
    }
}

/// Waits until no callback of `o` is queued or running (callbacks that let
/// go of the object are not waited for).
///
/// # Safety
/// The lock is held; `o` does not go away meanwhile.
unsafe fn wait_idle(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        while (*o).pending > 0 || (*o).running > 0 {
            sleep_on(&LOCK.done, None);
        }
    }
}

/// Waits until no callback of `o` is queued or running, those that let go
/// of the object included.
///
/// # Safety
/// The lock is held; `o` does not go away meanwhile.
unsafe fn wait_over(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        while (*o).pending > 0 || (*o).executing > 0 {
            sleep_on(&LOCK.done, None);
        }
    }
}

// ----------------------------------------------------------- the workers ----

/// What a callback can ask for, and what its pool thread is doing.
struct Instance {
    pool: *mut Pool,
    object: *mut Object,
    /// The object still counts this callback as running.
    associated: bool,
    critical_section: usize,
    mutex: usize,
    semaphore: usize,
    semaphore_count: i32,
    event: usize,
    library: usize,
}

type SimpleFn = unsafe extern "system" fn(usize, usize);
type ObjectFn = unsafe extern "system" fn(usize, usize, usize);
type WaitFn = unsafe extern "system" fn(usize, usize, usize, u32);

unsafe extern "system" fn worker(pool: usize) -> u32 {
    let p = pool as *mut Pool;
    lock();
    // SAFETY: the pool lives while it has threads; its state is read and
    // written with the lock held.
    unsafe {
        loop {
            let o = take(p);
            if o.is_null() {
                if (*p).shutdown || (*p).threads > (*p).max {
                    break;
                }
                (*p).idle += 1;
                let woken = sleep_on(&(*p).cv, Some(-IDLE_TIME));
                (*p).idle -= 1;
                if !woken && (*p).queued == 0 && (*p).threads > (*p).min {
                    break;
                }
                continue;
            }
            // One callback of `o` starts; the reference it held is now the
            // running callback's.
            (*o).pending -= 1;
            (*o).running += 1;
            (*o).executing += 1;
            let result = if (*o).kind == Kind::Wait && !(*o).results.is_empty() { (*o).results.remove(0) } else { WAIT_OBJECT_0 };
            let operation = io::next(o);
            if (*o).pending > 0 {
                enqueue(o);
            } else if (*o).long && (*p).queued > 0 && (*p).idle == 0 && (*p).threads < (*p).max {
                spawn_worker(p);
            }
            let (kind, callback, context) = ((*o).kind, (*o).callback, (*o).context);
            unlock();
            let mut inst = Instance { pool: p, object: o, associated: true, critical_section: 0, mutex: 0, semaphore: 0, semaphore_count: 0, event: 0, library: 0 };
            let ip = &raw mut inst as usize;
            match kind {
                // SAFETY: the callback the application gave, with the
                // arguments of its kind.
                Kind::Simple => core::mem::transmute::<usize, SimpleFn>(callback)(ip, context),
                Kind::Work | Kind::Timer => core::mem::transmute::<usize, ObjectFn>(callback)(ip, context, o as usize),
                Kind::Wait => core::mem::transmute::<usize, WaitFn>(callback)(ip, context, o as usize, result),
                Kind::Io => io::call(callback, ip, context, o as usize, operation),
            }
            finish(&mut inst);
            // The APCs the callback queued to its own thread.
            NtTestAlert();
            lock();
        }
        (*p).threads -= 1;
        if (*p).shutdown && (*p).threads == 0 {
            free_pool(p);
        }
    }
    unlock();
    0
}

/// The next object to run, from the highest priority queue; null if none.
///
/// # Safety
/// The lock is held.
unsafe fn take(p: *mut Pool) -> *mut Object {
    // SAFETY: the caller's contract.
    unsafe {
        for q in 0..PRIORITY_COUNT {
            if let Some(o) = (*p).queue[q].pop_front() {
                (*p).queued -= 1;
                (*p).dequeued += 1;
                (*o).in_queue = false;
                return o;
            }
        }
        ptr::null_mut()
    }
}

/// A callback returned: what it asked to be done on return, then the
/// bookkeeping.
fn finish(inst: &mut Instance) {
    // SAFETY: the handles and the critical section are the application's,
    // given to the pool for this purpose.
    unsafe {
        if inst.critical_section != 0 {
            RtlLeaveCriticalSection(inst.critical_section as *mut _);
        }
        if inst.mutex != 0 {
            NtReleaseMutant(inst.mutex, 0);
        }
        if inst.semaphore != 0 {
            NtReleaseSemaphore(inst.semaphore, inst.semaphore_count as usize, 0);
        }
        if inst.event != 0 {
            NtSetEvent(inst.event, 0);
        }
    }
    lock();
    // SAFETY: the running callback holds a reference on the object until
    // now, associated or not.
    unsafe {
        if inst.associated {
            (*inst.object).running -= 1;
        }
        (*inst.object).executing -= 1;
        unref(inst.object, 1);
    }
    LOCK.done.wake_all();
    unlock();
    if inst.library != 0 {
        let _ = LdrUnloadDll(inst.library);
    }
}

// ---------------------------------------------------------- the timers ----

unsafe extern "system" fn timer_main(_: usize) -> u32 {
    lock();
    // SAFETY: the state and the objects are used with the lock held.
    unsafe {
        loop {
            let t = now();
            let mut next = i64::MAX;
            // Those due at once are queued in the order of their times,
            // however late this thread is.
            st().timers.sort_by_key(|&o| (*o).due);
            let mut i = 0;
            while i < st().timers.len() {
                let o = st().timers[i];
                if (*o).due > t {
                    next = next.min((*o).due);
                    i += 1;
                    continue;
                }
                let period = i64::from((*o).period_ms) * 10_000;
                if period > 0 {
                    // Keep the rhythm; the beats missed are skipped.
                    let behind = (t - (*o).due) / period + 1;
                    (*o).due += behind * period;
                    next = next.min((*o).due);
                    i += 1;
                    if (*o).pending == 0 {
                        post(o, 0);
                    }
                } else {
                    st().timers.remove(i);
                    (*o).timer_linked = false;
                    post(o, 0);
                    unref(o, 1);
                }
            }
            // Pools whose queue has to move.
            let mut j = 0;
            while j < st().watched.len() {
                let p = st().watched[j];
                if (*p).starve_due > t {
                    next = next.min((*p).starve_due);
                    j += 1;
                    continue;
                }
                if (*p).queued > 0 && (*p).dequeued == (*p).starve_mark && (*p).threads < (*p).max {
                    spawn_worker(p);
                }
                if (*p).queued > 0 {
                    (*p).starve_mark = (*p).dequeued;
                    (*p).starve_due = t + STARVATION;
                    next = next.min((*p).starve_due);
                    j += 1;
                } else {
                    (*p).starve_due = 0;
                    st().watched.swap_remove(j);
                }
            }
            let timeout = (next != i64::MAX).then(|| -(next - now()).clamp(1, LONGEST_SLEEP));
            sleep_on(&LOCK.timer_cv, timeout);
        }
    }
}

// ------------------------------------------------------------ the waits ----

unsafe extern "system" fn wait_main(group: usize) -> u32 {
    let g = group as *mut WaitGroup;
    lock();
    // SAFETY: the group lives as long as the process; its list and the
    // objects are used with the lock held.
    unsafe {
        loop {
            let mut handles = [0usize; MAX_WAITS_PER_THREAD + 1];
            let mut objects = [ptr::null_mut::<Object>(); MAX_WAITS_PER_THREAD + 1];
            let mut settings = [0u64; MAX_WAITS_PER_THREAD + 1];
            handles[0] = (*g).event;
            let mut n = 1;
            let mut next = i64::MAX;
            for &w in &(*g).waits {
                handles[n] = (*w).wait_handle;
                objects[n] = w;
                settings[n] = (*w).wait_setting;
                n += 1;
                next = next.min((*w).wait_deadline);
            }
            let known = st().settings;
            let timeout = if next == i64::MAX { 0 } else { -(next - now()).clamp(0, LONGEST_SLEEP) };
            unlock();
            let status = NtWaitForMultipleObjects(n, handles.as_ptr() as usize, WAIT_ANY, 0, if next == i64::MAX { 0 } else { &raw const timeout as usize });
            lock();
            if status == STATUS_TIMEOUT {
                let t = now();
                let mut i = 0;
                while i < (&(*g).waits).len() {
                    let w = (&(*g).waits)[i];
                    // (Of one set meanwhile the handle was not looked at.)
                    if (*w).wait_deadline <= t && (*w).wait_setting <= known {
                        finish_wait(g, i, WAIT_TIMEOUT);
                    } else {
                        i += 1;
                    }
                }
            } else if (1..n as i32).contains(&status) || (WAIT_ABANDONED_0 as i32 + 1..WAIT_ABANDONED_0 as i32 + n as i32).contains(&status) {
                let (index, result) = if status < WAIT_ABANDONED_0 as i32 { (status as usize, WAIT_OBJECT_0) } else { (status as usize - WAIT_ABANDONED_0 as usize, WAIT_ABANDONED_0) };
                // The set may have changed while the lock was not held.
                if let Some(i) = (*g).waits.iter().position(|&w| w == objects[index]) {
                    let w = objects[index];
                    if (*w).wait_setting == settings[index] {
                        finish_wait(g, i, result);
                    } else if (*w).wait_since <= settings[index] {
                        // Set again after the signal: that one still gets
                        // its callback, and the new setting goes on.
                        post(w, result);
                    }
                }
            } else if status < 0 {
                // A handle that cannot be waited on (closed meanwhile):
                // those waits end without a callback. The others stay as
                // they are (if none is bad, the set is just made again).
                let mut i = 0;
                while i < (&(*g).waits).len() {
                    let w = (&(*g).waits)[i];
                    if !can_wait_on((*w).wait_handle) {
                        remove_wait(g, i);
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }
}

static ZERO: i64 = 0;

/// Whether `handle` can be waited on, found without taking anything from
/// the object (a wait for it alone would reset an auto-reset event, take a
/// semaphore's count or a mutex, which the wait set on it would then miss).
/// It is waited for together with the running thread itself, all of them
/// at once and with no time to wait: the thread is not signaled while it
/// runs, so the wait cannot be satisfied and gives STATUS_TIMEOUT for a
/// handle that can be waited on, an error for one that cannot.
fn can_wait_on(handle: usize) -> bool {
    let handles = [handle, CURRENT_THREAD];
    // SAFETY: two handles and a zero timeout, all valid memory.
    unsafe { NtWaitForMultipleObjects(2, handles.as_ptr() as usize, WAIT_ALL, 0, &raw const ZERO as usize) >= 0 }
}

/// The wait at `i` of `g` is over: its callback is queued with `result`.
///
/// # Safety
/// The lock is held.
unsafe fn finish_wait(g: *mut WaitGroup, i: usize, result: u32) {
    // SAFETY: the caller's contract.
    unsafe {
        let w = (&(*g).waits)[i];
        post(w, result);
        remove_wait(g, i);
    }
}

/// Takes the wait at `i` out of `g` (it stops waiting).
///
/// # Safety
/// The lock is held.
unsafe fn remove_wait(g: *mut WaitGroup, i: usize) {
    // SAFETY: the caller's contract.
    unsafe {
        let w = (*g).waits.remove(i);
        (*w).wait_set = false;
        (*w).wait_group = ptr::null_mut();
        unref(w, 1);
    }
}

/// Stops `o` from waiting.
///
/// # Safety
/// The lock is held.
unsafe fn unset_wait(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        let g = (*o).wait_group;
        if !(*o).wait_set || g.is_null() {
            return;
        }
        if let Some(i) = (*g).waits.iter().position(|&w| w == o) {
            remove_wait(g, i);
            NtSetEvent((*g).event, 0);
        }
    }
}

/// Stops `o` from counting down.
///
/// # Safety
/// The lock is held.
unsafe fn unset_timer(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        (*o).timer_set = false;
        if (*o).timer_linked {
            st().timers.retain(|&t| t != o);
            (*o).timer_linked = false;
            unref(o, 1);
        }
    }
}

// ---------------------------------------------------------- the objects ----

/// TP_CALLBACK_ENVIRON, version 3 (version 1 stops before `priority`).
#[repr(C)]
#[allow(dead_code)]
struct CallbackEnviron {
    version: u32,
    pool: usize,
    cleanup_group: usize,
    cancel_callback: usize,
    race_dll: usize,
    activation_context: usize,
    finalization_callback: usize,
    flags: u32,
    priority: i32,
    size: u32,
}

/// What a callback environment says (or the defaults for none).
struct Settings {
    pool: *mut Pool,
    group: *mut Group,
    cancel_callback: usize,
    library: usize,
    priority: usize,
    long: bool,
}

/// # Safety
/// `env` is 0 or a TP_CALLBACK_ENVIRON.
unsafe fn settings(env: usize) -> Result<Settings, i32> {
    let mut s = Settings { pool: ptr::null_mut(), group: ptr::null_mut(), cancel_callback: 0, library: 0, priority: PRIORITY_NORMAL, long: false };
    if env == 0 {
        return Ok(s);
    }
    // SAFETY: the caller's environment.
    unsafe {
        let e = &*(env as *const CallbackEnviron);
        if e.version == 0 || e.version > 3 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        s.pool = e.pool as *mut Pool;
        s.group = e.cleanup_group as *mut Group;
        s.cancel_callback = e.cancel_callback;
        s.library = e.race_dll;
        s.long = e.flags & 1 != 0;
        if e.version >= 3 {
            if !(0..PRIORITY_COUNT as i32).contains(&e.priority) {
                return Err(STATUS_INVALID_PARAMETER);
            }
            s.priority = e.priority as usize;
        }
    }
    Ok(s)
}

/// The default pool, made at its first use.
///
/// # Safety
/// The lock is held.
unsafe fn default_pool() -> *mut Pool {
    // SAFETY: the caller's contract.
    unsafe {
        if st().default_pool.is_null() {
            let p = new_pool();
            // Never closed.
            (*p).refs += 1;
            st().default_pool = p;
        }
        st().default_pool
    }
}

fn new_pool() -> *mut Pool {
    Box::into_raw(Box::new(Pool {
        cv: CondVar::new(),
        queue: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
        queued: 0,
        threads: 0,
        idle: 0,
        min: 0,
        max: DEFAULT_MAX_THREADS,
        stack_reserve: 0,
        stack_commit: 0,
        refs: 1,
        shutdown: false,
        dequeued: 0,
        starve_mark: 0,
        starve_due: 0,
    }))
}

/// Makes an object of `kind` as the environment `env` says.
///
/// # Safety
/// `env` is 0 or a TP_CALLBACK_ENVIRON.
unsafe fn new_object(kind: Kind, callback: usize, context: usize, env: usize, queue_now: bool, long: bool) -> Result<*mut Object, i32> {
    // SAFETY: the caller's contract.
    let s = unsafe { settings(env)? };
    if callback == 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    if s.library != 0 {
        let _ = LdrAddRefDll(0, s.library);
    }
    lock();
    // SAFETY: the lock is held.
    let o = unsafe {
        let wait_since = st().settings + 1;
        let pool = if s.pool.is_null() { default_pool() } else { s.pool };
        let o = Box::into_raw(Box::new(Object {
            kind,
            pool,
            callback,
            context,
            priority: s.priority,
            long: s.long || long,
            group: ptr::null_mut(),
            group_index: 0,
            cancel_callback: s.cancel_callback,
            library: s.library,
            pending: 0,
            running: 0,
            executing: 0,
            in_queue: false,
            // A simple callback has no handle: only its one callback refers
            // to it.
            closed: kind == Kind::Simple,
            refs: u32::from(kind != Kind::Simple),
            cancelling: 0,
            timer_set: false,
            timer_linked: false,
            due: 0,
            period_ms: 0,
            wait_set: false,
            wait_handle: 0,
            wait_deadline: i64::MAX,
            wait_group: ptr::null_mut(),
            wait_setting: 0,
            wait_since,
            results: Vec::new(),
            io: io::Operations::default(),
        }));
        (*pool).refs += 1;
        if !s.group.is_null() {
            (*o).group = s.group;
            (*o).group_index = (*s.group).members.len();
            (*s.group).members.push(o);
        }
        // A simple callback is queued at once, in the same hold of the lock,
        // so that nothing can free it first.
        if queue_now {
            post(o, WAIT_OBJECT_0);
        }
        o
    };
    unlock();
    Ok(o)
}

/// The application is done with `o`: timers and waits stop, callbacks that
/// are queued or running still happen, and the object goes with the last.
///
/// # Safety
/// The lock is held; `o` was not closed.
unsafe fn close(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        match (*o).kind {
            Kind::Timer => unset_timer(o),
            Kind::Wait => unset_wait(o),
            Kind::Work | Kind::Io | Kind::Simple => {}
        }
        // It stays in its cleanup group until it is freed: closing the
        // group's members still cancels or waits for its callbacks.
        (*o).closed = true;
        unref(o, 1);
    }
}

fn alloc_object(kind: Kind, out: *mut usize, callback: usize, context: usize, env: usize) -> i32 {
    // SAFETY: the application's environment and out pointer.
    match unsafe { new_object(kind, callback, context, env, false, false) } {
        Ok(o) => {
            // SAFETY: as above.
            unsafe { out.write(o as usize) };
            STATUS_SUCCESS
        }
        Err(s) => s,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpAllocWork(out: *mut usize, callback: usize, context: usize, env: usize) -> i32 {
    alloc_object(Kind::Work, out, callback, context, env)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpAllocTimer(out: *mut usize, callback: usize, context: usize, env: usize) -> i32 {
    alloc_object(Kind::Timer, out, callback, context, env)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpAllocWait(out: *mut usize, callback: usize, context: usize, env: usize) -> i32 {
    alloc_object(Kind::Wait, out, callback, context, env)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpPostWork(work: usize) {
    let o = work as *mut Object;
    lock();
    // SAFETY: the application's work object.
    unsafe { post(o, WAIT_OBJECT_0) };
    unlock();
}

/// Waits for the callbacks of an object (all that are queued or running);
/// those not started are cancelled first if `cancel`. Cancelling also
/// stops a timer or a wait, which cannot be set again (by its running
/// callback, say) until this returns: no callback can be queued meanwhile.
/// A work object's callbacks submitted meanwhile are waited for.
fn wait_callbacks(object: usize, cancel: u32) {
    if RtlDllShutdownInProgress() != 0 {
        return;
    }
    let o = object as *mut Object;
    lock();
    // SAFETY: the application's object; the extra reference keeps it while
    // the lock is released.
    unsafe {
        (*o).refs += 1;
        let stop = cancel != 0 && matches!((*o).kind, Kind::Timer | Kind::Wait);
        if stop {
            (*o).cancelling += 1;
            if (*o).kind == Kind::Timer {
                unset_timer(o);
            } else {
                unset_wait(o);
                // A signal its thread took and has not queued yet, too.
                (*o).wait_since = st().settings + 1;
            }
        }
        if cancel != 0 {
            cancel_pending(o);
        }
        wait_idle(o);
        if stop {
            (*o).cancelling -= 1;
        }
        unref(o, 1);
    }
    unlock();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpWaitForWork(work: usize, cancel: u32) {
    wait_callbacks(work, cancel);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpWaitForTimer(timer: usize, cancel: u32) {
    wait_callbacks(timer, cancel);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpWaitForWait(wait: usize, cancel: u32) {
    wait_callbacks(wait, cancel);
}

fn release_object(object: usize) {
    let o = object as *mut Object;
    lock();
    // SAFETY: the application's object, not released before.
    unsafe {
        if !(*o).closed {
            close(o);
        }
    }
    unlock();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleaseWork(work: usize) {
    release_object(work);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleaseTimer(timer: usize) {
    release_object(timer);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleaseWait(wait: usize) {
    release_object(wait);
}

/// Queues one callback `callback(instance, context)`; the object is freed
/// with it.
///
/// # Safety
/// `env` is 0 or a TP_CALLBACK_ENVIRON.
unsafe fn post_simple(callback: usize, context: usize, env: usize, long: bool) -> i32 {
    // SAFETY: the caller's contract.
    match unsafe { new_object(Kind::Simple, callback, context, env, true, long) } {
        Ok(_) => STATUS_SUCCESS,
        Err(s) => s,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSimpleTryPost(callback: usize, context: usize, env: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { post_simple(callback, context, env, false) }
}

// --------------------------------------------------- timers and waits ----

/// Sets a timer to fire at `due` (negative: that long from now; a FILETIME
/// otherwise) and then every `period_ms`, or stops it for a null `due`.
/// Returns whether it was due to fire (a one-shot timer that fired is not,
/// though it counts as set). While a wait for its callbacks cancels them,
/// the timer is not set.
fn set_timer(timer: usize, due: *const i64, period_ms: u32) -> bool {
    let o = timer as *mut Object;
    lock();
    // SAFETY: the application's timer; `due` is null or a FILETIME.
    let was = unsafe {
        let was = (*o).timer_linked;
        if due.is_null() || (*o).cancelling > 0 {
            unset_timer(o);
        } else {
            // A date that has passed counts as now: the period goes on from
            // the first callback, not from that date.
            let t = now();
            (*o).due = absolute(due.read_unaligned(), t).max(t);
            (*o).period_ms = period_ms;
            (*o).timer_set = true;
            if !(*o).timer_linked {
                (*o).timer_linked = true;
                (*o).refs += 1;
                st().timers.push(o);
            }
            ensure_timer_thread();
            LOCK.timer_cv.wake_all();
        }
        was
    };
    unlock();
    was
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetTimer(timer: usize, due: *const i64, period_ms: u32, _window_ms: u32) {
    set_timer(timer, due, period_ms);
}

/// `TpSetTimer` that tells whether the timer was set before (1 or 0).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetTimerEx(timer: usize, due: *const i64, period_ms: u32, _window_ms: u32) -> i32 {
    i32::from(set_timer(timer, due, period_ms))
}

/// OpOS's own (for kernel32's timer queues): stops the timer and takes back
/// its callbacks that have not started, without waiting for one that runs.
/// Returns 1 if it was due to fire or had such callbacks, else 0.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpTpCancelTimer(timer: usize) -> i32 {
    let o = timer as *mut Object;
    lock();
    // SAFETY: the caller's timer, whose handle keeps it.
    let was = unsafe {
        let was = (*o).timer_linked || (*o).pending > 0;
        unset_timer(o);
        cancel_pending(o);
        was
    };
    unlock();
    i32::from(was)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpIsTimerSet(timer: usize) -> u32 {
    let o = timer as *mut Object;
    lock();
    // SAFETY: the application's timer.
    let set = unsafe { (*o).timer_set };
    unlock();
    u32::from(set)
}

/// Makes `wait` wait for `handle` (until `timeout`: negative relative to
/// now, otherwise a FILETIME; null: forever) or, for no handle, stops it.
/// Returns whether it was waiting. While a wait for its callbacks cancels
/// them, it does not start waiting.
fn set_wait(wait: usize, handle: usize, timeout: *const i64) -> Result<bool, i32> {
    let o = wait as *mut Object;
    lock();
    // SAFETY: the application's wait; `timeout` is null or a FILETIME.
    let r = unsafe {
        let was = (*o).wait_set;
        unset_wait(o);
        if handle == 0 || (*o).cancelling > 0 {
            Ok(was)
        } else {
            match wait_group_with_room() {
                None => Err(STATUS_NO_MEMORY),
                Some(g) => {
                    st().settings += 1;
                    (*o).wait_setting = st().settings;
                    (*o).wait_handle = handle;
                    (*o).wait_deadline = if timeout.is_null() { i64::MAX } else { absolute(timeout.read_unaligned(), now()) };
                    (*o).wait_set = true;
                    (*o).wait_group = g;
                    (*o).refs += 1;
                    (*g).waits.push(o);
                    NtSetEvent((*g).event, 0);
                    Ok(was)
                }
            }
        }
    };
    unlock();
    r
}

/// A wait thread that has room for another handle, started if need be.
///
/// # Safety
/// The lock is held.
unsafe fn wait_group_with_room() -> Option<*mut WaitGroup> {
    // SAFETY: the caller's contract.
    unsafe {
        for &g in &st().wait_groups {
            if (*g).waits.len() < MAX_WAITS_PER_THREAD {
                return Some(g);
            }
        }
        let mut event = 0usize;
        let mut attributes = [0u64; 6];
        attributes[0] = 48;
        // A synchronization event (it resets itself), not signaled.
        if NtCreateEvent(&raw mut event as usize, EVENT_ALL_ACCESS, attributes.as_mut_ptr() as usize, 1, 0) < 0 {
            return None;
        }
        let g = Box::into_raw(Box::new(WaitGroup { event, waits: Vec::new() }));
        if !create_thread(wait_main, g as usize, 0, 0) {
            NtClose(event);
            drop(Box::from_raw(g));
            return None;
        }
        st().wait_groups.push(g);
        Some(g)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetWait(wait: usize, handle: usize, timeout: *const i64) {
    let _ = set_wait(wait, handle, timeout);
}

/// `TpSetWait` that tells whether the wait was waiting before: 1 or 0, or a
/// failure status.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetWaitEx(wait: usize, handle: usize, timeout: *const i64, _reserved: usize) -> i32 {
    match set_wait(wait, handle, timeout) {
        Ok(was) => i32::from(was),
        Err(s) => s,
    }
}

// ------------------------------------------------------- cleanup groups ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpAllocCleanupGroup(out: *mut usize) -> i32 {
    let g = Box::into_raw(Box::new(Group { members: Vec::new() }));
    // SAFETY: the application's out pointer.
    unsafe { out.write(g as usize) };
    STATUS_SUCCESS
}

/// Closes every object of the group that the application has not closed:
/// timers and waits stop, the callbacks not started are cancelled if
/// `cancel`, the group's cancel callback is called for each work, timer and
/// wait with `cleanup_context`, and the callbacks that are running are
/// waited for. The members the application closed already (whose
/// callbacks are not over) get the same but for the cancel callback.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleaseCleanupGroupMembers(group: usize, cancel: u32, cleanup_context: usize) {
    if RtlDllShutdownInProgress() != 0 {
        return;
    }
    let g = group as *mut Group;
    lock();
    // SAFETY: the application's group; every member has an extra reference
    // while the lock is released.
    unsafe {
        loop {
            let batch = core::mem::take(&mut (*g).members);
            if batch.is_empty() {
                break;
            }
            for &o in &batch {
                (*o).group = ptr::null_mut();
                (*o).refs += 1;
            }
            // Everything stops first: no member starts a callback that
            // another member's wait would hold up.
            for &o in &batch {
                match (*o).kind {
                    Kind::Timer => unset_timer(o),
                    Kind::Wait => unset_wait(o),
                    Kind::Io if cancel != 0 => io::ignore(o),
                    Kind::Work | Kind::Io | Kind::Simple => {}
                }
                if cancel != 0 {
                    cancel_pending(o);
                }
            }
            for &o in &batch {
                io::wait_operations(o);
                wait_over(o);
                // The callbacks are over: the application can free what the
                // object's context stands for.
                let (callback, context) = ((*o).cancel_callback, (*o).context);
                if callback != 0 && (*o).kind != Kind::Simple && !(*o).closed {
                    unlock();
                    core::mem::transmute::<usize, unsafe extern "system" fn(usize, usize)>(callback)(context, cleanup_context);
                    lock();
                }
                if !(*o).closed {
                    (*o).closed = true;
                    unref(o, 1);
                }
                unref(o, 1);
            }
        }
    }
    unlock();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleaseCleanupGroup(group: usize) {
    let g = group as *mut Group;
    lock();
    // SAFETY: the application's group; members left in it stop belonging.
    unsafe {
        for &o in &(*g).members {
            (*o).group = ptr::null_mut();
        }
        drop(Box::from_raw(g));
    }
    unlock();
}

// ----------------------------------------------------------------- pools ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpAllocPool(out: *mut usize, _reserved: usize) -> i32 {
    // SAFETY: the application's out pointer.
    unsafe { out.write(new_pool() as usize) };
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleasePool(pool: usize) {
    let p = pool as *mut Pool;
    lock();
    // SAFETY: the application's pool, not released before.
    unsafe {
        (*p).refs -= 1;
        retire(p);
    }
    unlock();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetPoolMaxThreads(pool: usize, max: u32) {
    let p = pool as *mut Pool;
    lock();
    // SAFETY: the application's pool.
    unsafe {
        (*p).max = max.max(1);
        (*p).min = (*p).min.min((*p).max);
        // The threads above the maximum leave when they are idle (the
        // sleeping ones now).
        (*p).cv.wake_all();
    }
    unlock();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetPoolMinThreads(pool: usize, min: u32) -> i32 {
    let p = pool as *mut Pool;
    lock();
    // SAFETY: the application's pool.
    let status = unsafe {
        (*p).min = min;
        if (*p).max < min {
            (*p).max = min;
        }
        let mut status = STATUS_SUCCESS;
        while (*p).threads < min {
            if !spawn_worker(p) {
                status = STATUS_NO_MEMORY;
                break;
            }
        }
        status
    };
    unlock();
    status
}

/// TP_POOL_STACK_INFORMATION.
#[repr(C)]
pub struct PoolStackInformation {
    reserve: usize,
    commit: usize,
}

/// The stack sizes of the program's image (what threads get without any).
fn image_stack() -> (usize, usize) {
    // SAFETY: the main image is mapped; its headers are readable.
    unsafe {
        let base: usize = teb::get(teb::peb(), P::IMAGE_BASE_ADDRESS);
        let nt = base + ((base + 0x3C) as *const u32).read() as usize;
        // OptionalHeader (after the signature and the file header):
        // SizeOfStackReserve at 0x48, SizeOfStackCommit at 0x50.
        (((nt + 24 + 0x48) as *const usize).read(), ((nt + 24 + 0x50) as *const usize).read())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpQueryPoolStackInformation(pool: usize, info: *mut PoolStackInformation) -> i32 {
    let p = pool as *mut Pool;
    let (image_reserve, image_commit) = image_stack();
    lock();
    // SAFETY: the application's pool and out pointer.
    unsafe {
        let reserve = if (*p).stack_reserve != 0 { (*p).stack_reserve } else { image_reserve };
        let commit = if (*p).stack_commit != 0 { (*p).stack_commit } else { image_commit };
        info.write(PoolStackInformation { reserve, commit });
    }
    unlock();
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpSetPoolStackInformation(pool: usize, info: *const PoolStackInformation) -> i32 {
    let p = pool as *mut Pool;
    lock();
    // SAFETY: the application's pool and information.
    unsafe {
        (*p).stack_reserve = (*info).reserve;
        (*p).stack_commit = (*info).commit;
    }
    unlock();
    STATUS_SUCCESS
}

// --------------------------------------------------- what callbacks ask ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCallbackSetEventOnCompletion(instance: usize, event: usize) {
    // SAFETY: the instance of the running callback.
    unsafe { (*(instance as *mut Instance)).event = event };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCallbackReleaseSemaphoreOnCompletion(instance: usize, semaphore: usize, count: i32) {
    // SAFETY: as above.
    unsafe {
        (*(instance as *mut Instance)).semaphore = semaphore;
        (*(instance as *mut Instance)).semaphore_count = count;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCallbackReleaseMutexOnCompletion(instance: usize, mutex: usize) {
    // SAFETY: as above.
    unsafe { (*(instance as *mut Instance)).mutex = mutex };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCallbackLeaveCriticalSectionOnCompletion(instance: usize, critical_section: usize) {
    // SAFETY: as above.
    unsafe { (*(instance as *mut Instance)).critical_section = critical_section };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCallbackUnloadDllOnCompletion(instance: usize, module: usize) {
    // SAFETY: as above.
    unsafe { (*(instance as *mut Instance)).library = module };
}

/// The callback may run long: a worker is added for the queue behind it, or
/// STATUS_TOO_MANY_THREADS says the pool has no thread to spare.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCallbackMayRunLong(instance: usize) -> i32 {
    // SAFETY: the instance of the running callback.
    let p = unsafe { (*(instance as *mut Instance)).pool };
    lock();
    // SAFETY: the pool has a thread (this one).
    let status = unsafe {
        if (*p).idle == 0 && (*p).threads >= (*p).max {
            STATUS_TOO_MANY_THREADS
        } else {
            if (*p).queued > 0 && (*p).idle == 0 {
                spawn_worker(p);
            }
            STATUS_SUCCESS
        }
    };
    unlock();
    status
}

/// The callback stops counting for the object it was called for: waiting
/// for the object's callbacks does not wait for it. Closing the members of
/// the object's cleanup group still does, and the object (with the library
/// its environment keeps loaded) stays until the callback returns.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpDisassociateCallback(instance: usize) {
    let instance = instance as *mut Instance;
    lock();
    // SAFETY: the instance of the running callback.
    unsafe {
        if (*instance).associated {
            (*instance).associated = false;
            (*(*instance).object).running -= 1;
            LOCK.done.wake_all();
        }
    }
    unlock();
}

// ------------------------------------------------------------- work items ----

struct WorkItem {
    function: usize,
    context: usize,
}

unsafe extern "system" fn work_item(_instance: usize, item: usize) {
    // SAFETY: made by `RtlQueueWorkItem`.
    let item = unsafe { Box::from_raw(item as *mut WorkItem) };
    // SAFETY: a `DWORD WINAPI f(PVOID)`, the type `QueueUserWorkItem` takes.
    unsafe { core::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u32>(item.function)(item.context) };
}

/// `QueueUserWorkItem`: `function(context)` runs in the default pool.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueueWorkItem(function: usize, context: usize, flags: u32) -> i32 {
    if function == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let item = Box::into_raw(Box::new(WorkItem { function, context }));
    // SAFETY: no environment.
    let s = unsafe { post_simple(work_item as *const () as usize, item as usize, 0, flags & WT_EXECUTELONGFUNCTION != 0) };
    if s < 0 {
        // SAFETY: not queued.
        drop(unsafe { Box::from_raw(item) });
    }
    s
}
