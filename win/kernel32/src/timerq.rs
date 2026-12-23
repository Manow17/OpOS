//! Timer queues (`CreateTimerQueueTimer`, ...) and registered waits
//! (`RegisterWaitForSingleObject`, ...), the callbacks of the time before
//! the thread pool API, on ntdll's pool (see ntdll's `tp` module).
//!
//! * A timer is a TpTimer and a registered wait a TpWait, both kept in an
//!   [`Object`]. Callbacks run in the default pool or, if their flags ask
//!   for the timer, wait or persistent thread, one at a time in the one
//!   thread of a pool of their own.
//! * An object that is deleted starts no more callbacks. It is **finished**
//!   (its memory freed, its completion event set) once none is running: by
//!   the call that deletes it or by the last callback when it returns.
//! * A queue lists its timers and lives until it is deleted and the last of
//!   them is finished.
//! * When the process shuts down (its DLLs get their process detach) the
//!   threads that ran callbacks are gone: deleting then does nothing, and
//!   succeeds, as on Windows.
//!
//! One lock guards everything. The application's callbacks, and the calls
//! that wait for the pool, are made without it; the pool never calls back
//! from the ones made with it.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY, SetLastError, fail};
use crate::nt::{self, timeout_ms, timeout_ptr};
use crate::process::GetCurrentThreadId;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::alloc::Layout;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn TpAllocPool(out: *mut usize, reserved: usize) -> i32;
    fn TpReleasePool(pool: usize);
    fn TpSetPoolMaxThreads(pool: usize, max: u32);
    fn TpSetPoolMinThreads(pool: usize, min: u32) -> i32;
    fn TpAllocTimer(out: *mut usize, callback: usize, context: usize, env: usize) -> i32;
    fn TpSetTimer(timer: usize, due: *const i64, period: u32, window: u32);
    fn TpSetTimerEx(timer: usize, due: *const i64, period: u32, window: u32) -> i32;
    fn TpWaitForTimer(timer: usize, cancel: u32);
    fn TpReleaseTimer(timer: usize);
    fn TpAllocWait(out: *mut usize, callback: usize, context: usize, env: usize) -> i32;
    fn TpSetWait(wait: usize, handle: usize, timeout: *const i64);
    fn TpSetWaitEx(wait: usize, handle: usize, timeout: *const i64, reserved: usize) -> i32;
    fn TpWaitForWait(wait: usize, cancel: u32);
    fn TpReleaseWait(wait: usize);
    fn TpDisassociateCallback(instance: usize);
    fn RtlDllShutdownInProgress() -> u8;
}

const WT_EXECUTEINWAITTHREAD: u32 = 0x4;
const WT_EXECUTEONLYONCE: u32 = 0x8;
const WT_EXECUTELONGFUNCTION: u32 = 0x10;
const WT_EXECUTEINTIMERTHREAD: u32 = 0x20;
/// WT_EXECUTEINPERSISTENTIOTHREAD (0x40) and WT_EXECUTEINPERSISTENTTHREAD
/// (0x80).
const WT_PERSISTENT: u32 = 0xC0;

const ERROR_IO_PENDING: u32 = 997;
const WAIT_TIMEOUT: u32 = 258;
const EVENT_ALL_ACCESS: u32 = 0x1F_0003;
/// (HANDLE)-1: as a completion event it asks to wait; as an object to wait
/// for it is this process.
const INVALID_HANDLE_VALUE: usize = usize::MAX;
const CURRENT_THREAD: usize = usize::MAX - 1;
const CURRENT_PROCESS: usize = usize::MAX;
const DUPLICATE_SAME_ACCESS: u32 = 2;

// ------------------------------------------------------------ the state ----

#[derive(Clone, Copy)]
enum Kind {
    Timer,
    Wait,
}

/// A timer or a registered wait: what its handle points at. Its fields are
/// guarded by [`LOCK`].
struct Object {
    kind: Kind,
    /// The TpTimer or TpWait.
    tp: usize,
    callback: usize,
    context: usize,
    /// Callbacks of the application running.
    running: u32,
    /// Its handle is gone: no callback starts any more.
    deleted: bool,
    /// The event to set when it is finished, or 0.
    event: usize,
    /// The queue of a timer; null for the default queue, which is never
    /// deleted, and for waits.
    queue: *mut Queue,
    /// A timer that has no due time (INFINITE), and so has not expired.
    dormant: bool,
    /// A timer whose callbacks run in the persistent thread: it only counts
    /// as expired once that thread gets to it (`started`).
    persistent: bool,
    started: bool,
    /// Callbacks the pool has queued that a change of the timer took back.
    stale: u32,
    /// What a wait waits for (a handle of its own, so that the program may
    /// close its one), and how long (ms).
    handle: usize,
    timeout: u32,
    /// A wait that starts again after each callback.
    repeat: bool,
    /// A wait whose callbacks run in the thread that waits
    /// (WT_EXECUTEINWAITTHREAD): it starts again only when they return.
    in_wait_thread: bool,
    /// The thread that runs the callback of such a wait, or 0.
    thread: u32,
}

/// A timer queue, guarded by [`LOCK`].
struct Queue {
    /// The timers not deleted.
    timers: Vec<*mut Object>,
    /// The handle, and every timer not finished. The last frees the queue.
    refs: usize,
    deleted: bool,
    /// The event to set when the queue is freed, or 0.
    event: usize,
}

/// An SRW lock.
static LOCK: AtomicUsize = AtomicUsize::new(0);
/// The pool of the persistent thread, or 0 before its first use.
static PERSISTENT_POOL: AtomicUsize = AtomicUsize::new(0);
/// Whether a timer was ever made in the default queue. Until then it is not
/// there, for the calls that find a timer in it.
static DEFAULT_QUEUE: AtomicBool = AtomicBool::new(false);

fn lock() {
    // SAFETY: an SRW lock.
    unsafe { nt::RtlAcquireSRWLockExclusive(LOCK.as_ptr() as usize) };
}

fn unlock() {
    // SAFETY: as above, held by the caller.
    unsafe { nt::RtlReleaseSRWLockExclusive(LOCK.as_ptr() as usize) };
}

/// `value` in a heap block (freed as a `Box`), or null with the last error
/// set: `Box::new` would end the process when memory runs out.
fn allocate<T>(value: T) -> *mut T {
    // SAFETY: the types used here have a size; the block fits `value`.
    unsafe {
        let p = alloc::alloc::alloc(Layout::new::<T>()) as *mut T;
        if p.is_null() {
            SetLastError(ERROR_NOT_ENOUGH_MEMORY);
        } else {
            p.write(value);
        }
        p
    }
}

/// Whether the process shuts down: no callback runs or ends any more.
fn shutting_down() -> bool {
    // SAFETY: a plain call.
    unsafe { RtlDllShutdownInProgress() != 0 }
}

/// FALSE with the last error `e`.
fn refuse(e: u32) -> i32 {
    SetLastError(e);
    0
}

// ---------------------------------------------------------- the objects ----

/// TP_CALLBACK_ENVIRON, version 3 (only the pool reads it).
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
    /// Bit 0: the callbacks may run long.
    flags: u32,
    priority: i32,
    size: u32,
}

/// TP_CALLBACK_PRIORITY_NORMAL.
const PRIORITY_NORMAL: i32 = 1;

/// The pool whose only thread is the persistent thread, made at its first
/// use and never freed.
fn persistent_pool() -> Result<usize, i32> {
    lock();
    let mut pool = PERSISTENT_POOL.load(Relaxed);
    let mut s = 0;
    if pool == 0 {
        // SAFETY: an out pointer, then the pool just made.
        unsafe {
            s = TpAllocPool(&mut pool, 0);
            if s >= 0 {
                TpSetPoolMaxThreads(pool, 1);
                s = TpSetPoolMinThreads(pool, 1);
                if s >= 0 {
                    PERSISTENT_POOL.store(pool, Relaxed);
                } else {
                    TpReleasePool(pool);
                }
            }
        }
    }
    unlock();
    if s < 0 { Err(s) } else { Ok(pool) }
}

/// A timer or a wait that is not set yet, or null with the last error set.
/// Any of the `persistent` flags puts its callbacks in the persistent thread.
fn new_object(kind: Kind, callback: usize, context: usize, flags: u32, persistent: u32) -> *mut Object {
    let pool = if flags & persistent == 0 {
        0
    } else {
        match persistent_pool() {
            Ok(pool) => pool,
            Err(s) => {
                fail(s);
                return ptr::null_mut();
            }
        }
    };
    let o = allocate(Object {
        kind,
        tp: 0,
        callback,
        context,
        running: 0,
        deleted: false,
        event: 0,
        queue: ptr::null_mut(),
        dormant: true,
        persistent: flags & persistent != 0,
        started: false,
        stale: 0,
        handle: 0,
        timeout: 0,
        repeat: false,
        in_wait_thread: false,
        thread: 0,
    });
    if o.is_null() {
        return o;
    }
    let env = CallbackEnviron {
        version: 3,
        pool,
        cleanup_group: 0,
        cancel_callback: 0,
        race_dll: 0,
        activation_context: 0,
        finalization_callback: 0,
        flags: u32::from(flags & WT_EXECUTELONGFUNCTION != 0),
        priority: PRIORITY_NORMAL,
        size: size_of::<CallbackEnviron>() as u32,
    };
    let env = &raw const env as usize;
    // SAFETY: the object just made, which nothing else knows; a valid
    // environment and out pointer.
    unsafe {
        let mut tp = 0;
        let s = match kind {
            Kind::Timer => TpAllocTimer(&mut tp, timer_due as *const () as usize, o as usize, env),
            Kind::Wait => TpAllocWait(&mut tp, wait_over as *const () as usize, o as usize, env),
        };
        if s < 0 {
            drop(Box::from_raw(o));
            fail(s);
            return ptr::null_mut();
        }
        (*o).tp = tp;
    }
    o
}

/// The pool's callback for timers.
unsafe extern "system" fn timer_due(instance: usize, o: usize, _timer: usize) {
    // SAFETY: called by the pool for the object `o`.
    unsafe { run(instance, o as *mut Object, true) };
}

/// The pool's callback for waits.
unsafe extern "system" fn wait_over(instance: usize, o: usize, _wait: usize, result: u32) {
    // SAFETY: as above.
    unsafe { run(instance, o as *mut Object, result == WAIT_TIMEOUT) };
}

/// Runs the application's callback once, unless the object was deleted
/// since the pool queued this.
///
/// The object is there until the lock is released for the last time: before
/// `running` counts this call, because [`finish`] waits for the pool's
/// callbacks that have started, and then because `running` is not 0.
///
/// # Safety
/// Called by the pool in the callback `instance` of `o`.
unsafe fn run(instance: usize, o: *mut Object, timed_out: bool) {
    // SAFETY: the object as said above, with the lock held; the callback is
    // the application's WAITORTIMERCALLBACK.
    unsafe {
        lock();
        if (*o).deleted {
            unlock();
            return;
        }
        if (*o).stale > 0 {
            (*o).stale -= 1;
            unlock();
            return;
        }
        (*o).started = true;
        (*o).running += 1;
        if (*o).in_wait_thread {
            (*o).thread = GetCurrentThreadId();
        } else if (*o).repeat {
            start_wait(o);
        }
        let (callback, context) = ((*o).callback, (*o).context);
        unlock();
        core::mem::transmute::<usize, unsafe extern "system" fn(usize, u8)>(callback)(context, u8::from(timed_out));
        lock();
        (*o).running -= 1;
        if (*o).in_wait_thread {
            (*o).thread = 0;
            if (*o).repeat && !(*o).deleted {
                start_wait(o);
            }
        }
        // Once deleted, `running` only goes down: exactly one callback sees
        // this. For any other the object may be gone after the unlock.
        let last = (*o).deleted && (*o).running == 0;
        unlock();
        if last {
            // Or `finish` would wait for this very callback.
            TpDisassociateCallback(instance);
            finish(o);
        }
    }
}

/// Marks `o` deleted and stops it: no callback of the application starts
/// from here on, and a wait takes no more signals.
///
/// # Safety
/// The lock is held.
unsafe fn stop(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        (*o).deleted = true;
        match (*o).kind {
            Kind::Timer => TpSetTimer((*o).tp, ptr::null(), 0, 0),
            Kind::Wait => TpSetWait((*o).tp, 0, ptr::null()),
        }
    }
}

/// Frees `o`, sets its completion event and lets go of its queue.
///
/// # Safety
/// The lock is not held. `o` was never set, or it is deleted with no
/// callback running; only the one who found it so calls this.
unsafe fn finish(o: *mut Object) {
    // SAFETY: the caller's contract. Waiting takes back the callbacks the
    // pool has queued and lets the ones it has started see that `o` is
    // deleted (they need only the lock, so this cannot hang); nothing sets a
    // deleted object again, so after it nothing refers to `o`.
    unsafe {
        let tp = (*o).tp;
        match (*o).kind {
            Kind::Timer => {
                TpWaitForTimer(tp, 1);
                TpReleaseTimer(tp);
            }
            Kind::Wait => {
                TpWaitForWait(tp, 1);
                TpReleaseWait(tp);
            }
        }
        let o = Box::from_raw(o);
        if o.handle != 0 {
            nt::NtClose(o.handle);
        }
        set_event(o.event);
        if !o.queue.is_null() {
            release_queue(o.queue);
        }
    }
}

// ------------------------------------------------------------- deletion ----

/// Sets a completion event; none (0) or a bad one is ignored.
fn set_event(event: usize) {
    if event != 0 {
        // SAFETY: the kernel checks the handle.
        unsafe { nt::NtSetEvent(event, ptr::null_mut()) };
    }
}

/// The event that tells the end of a deletion: the caller's `completion`
/// (0 for none) or, for INVALID_HANDLE_VALUE, a new one for [`outcome`] to
/// wait for. None with the last error set if that cannot be made.
fn completion_event(completion: usize) -> Option<usize> {
    if completion != INVALID_HANDLE_VALUE {
        return Some(completion);
    }
    let mut h = 0;
    // SAFETY: valid out pointer and attributes. Notification = 0.
    let s = crate::objects::with_attributes(&[], false, 0, |oa| unsafe { nt::NtCreateEvent(&mut h, EVENT_ALL_ACCESS, oa, 0, 0) });
    if s < 0 {
        fail(s);
        return None;
    }
    Some(h)
}

/// What a deletion returns, after waiting for its end if `completion` asks
/// for that (`event` is then [`completion_event`]'s). `busy`: callbacks were
/// running.
fn outcome(completion: usize, event: usize, busy: bool) -> i32 {
    if completion == INVALID_HANDLE_VALUE {
        // SAFETY: the event made for this call.
        unsafe {
            nt::NtWaitForSingleObject(event, 0, ptr::null());
            nt::NtClose(event);
        }
        1
    } else if busy {
        refuse(ERROR_IO_PENDING)
    } else {
        1
    }
}

/// Deletes a timer or a wait.
///
/// # Safety
/// `o` is the application's, not deleted before.
unsafe fn delete(o: *mut Object, completion: usize) -> i32 {
    let Some(event) = completion_event(completion) else { return 0 };
    // SAFETY: the caller's contract; the lock is held. A timer not finished
    // keeps its queue.
    let busy = unsafe {
        lock();
        stop(o);
        if !(*o).queue.is_null() {
            let queue = &mut *(*o).queue;
            queue.timers.retain(|&t| t != o);
        }
        // A callback may delete a timer whose queue is being deleted: that
        // has no event, and must not take away one given before.
        if event != 0 {
            (*o).event = event;
        }
        let busy = (*o).running > 0;
        unlock();
        // If busy, the last callback finishes the object, maybe already.
        if !busy {
            finish(o);
        }
        busy
    };
    outcome(completion, event, busy)
}

// --------------------------------------------------------------- queues ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateTimerQueue() -> usize {
    allocate(Queue { timers: Vec::new(), refs: 1, deleted: false, event: 0 }) as usize
}

/// Drops one reference of `q`; the last frees it and sets its event.
///
/// # Safety
/// The caller owns the reference and does not hold the lock.
unsafe fn release_queue(q: *mut Queue) {
    // SAFETY: the caller's contract. The last reference is dropped after
    // the handle's, so nobody can find the queue any more.
    unsafe {
        lock();
        (*q).refs -= 1;
        let last = (*q).refs == 0;
        unlock();
        if last {
            let q = Box::from_raw(q);
            set_event(q.event);
        }
    }
}

/// Deletes a queue and its timers. FALSE with ERROR_IO_PENDING if callbacks
/// of them are running; the event is set (or this returns, for
/// INVALID_HANDLE_VALUE) when all have returned, those of timers deleted
/// earlier included.
#[unsafe(no_mangle)]
pub extern "system" fn DeleteTimerQueueEx(queue: usize, completion: usize) -> i32 {
    if queue == 0 {
        return refuse(ERROR_INVALID_HANDLE);
    }
    if shutting_down() {
        return 1;
    }
    let Some(event) = completion_event(completion) else { return 0 };
    let q = queue as *mut Queue;
    // SAFETY: the application's queue, which its handle's reference keeps
    // until the end; its timers are used with the lock held.
    let busy = unsafe {
        lock();
        (*q).deleted = true;
        (*q).event = event;
        let mut timers = core::mem::take(&mut (*q).timers);
        let all = timers.len();
        for &t in &timers {
            stop(t);
        }
        // The last callback finishes a busy timer; the others are this
        // call's to finish, and nobody else's.
        timers.retain(|&t| (*t).running == 0);
        unlock();
        let busy = timers.len() < all;
        for t in timers {
            finish(t);
        }
        release_queue(q);
        busy
    };
    outcome(completion, event, busy)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteTimerQueue(queue: usize) -> i32 {
    DeleteTimerQueueEx(queue, 0)
}

// --------------------------------------------------------------- timers ----

/// Puts `t` in the queue `q`, or says why not (a Win32 error).
///
/// # Safety
/// The lock is held; `q` is null or a queue, `t` a new timer.
unsafe fn join_queue(t: *mut Object, q: *mut Queue) -> Result<(), u32> {
    if q.is_null() {
        return Ok(());
    }
    // SAFETY: the caller's contract.
    unsafe {
        let queue = &mut *q;
        // A callback can still come here while its queue is being deleted.
        if queue.deleted {
            return Err(ERROR_INVALID_HANDLE);
        }
        queue.timers.try_reserve(1).map_err(|_| ERROR_NOT_ENOUGH_MEMORY)?;
        queue.timers.push(t);
        queue.refs += 1;
        (*t).queue = q;
    }
    Ok(())
}

/// Sets the timer `t` to be due in `due` ms (INFINITE: never), then every
/// `period` ms (0: once).
///
/// # Safety
/// The lock is held; `t` is not deleted.
unsafe fn start_timer(t: *mut Object, due: u32, period: u32) {
    let due = timeout_ms(due);
    // SAFETY: the caller's contract. No due time stops the timer; 0 is a
    // time long past, which counts as now.
    unsafe {
        (*t).dormant = due.is_none();
        (*t).started = false;
        TpSetTimer((*t).tp, timeout_ptr(&due), period, 0);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateTimerQueueTimer(out: *mut usize, queue: usize, callback: usize, context: usize, due: u32, period: u32, flags: u32) -> i32 {
    if queue == 0 {
        DEFAULT_QUEUE.store(true, Relaxed);
    }
    let t = new_object(Kind::Timer, callback, context, flags, WT_EXECUTEINTIMERTHREAD | WT_PERSISTENT);
    // SAFETY: the caller's out pointer and queue, and the timer just made.
    unsafe {
        // Before the timer is set: its callback may look for the handle.
        out.write(t as usize);
        if t.is_null() {
            return 0;
        }
        // In one hold of the lock: once in the queue, the timer goes when
        // the queue is deleted.
        lock();
        let joined = join_queue(t, queue as *mut Queue);
        if joined.is_ok() {
            start_timer(t, due, period);
        }
        // From here on a callback may have deleted a timer that was set.
        unlock();
        if let Err(e) = joined {
            out.write(0);
            finish(t);
            return refuse(e);
        }
    }
    1
}

/// Whether `timer` can be one of `queue` (0: the default queue); if not, the
/// last error is set.
fn check_timer(queue: usize, timer: usize) -> bool {
    let ok = timer != 0 && (queue != 0 || DEFAULT_QUEUE.load(Relaxed));
    if !ok {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    ok
}

/// Sets a timer again. One that was to fire once and has is dead: nothing
/// happens, and that is a success.
#[unsafe(no_mangle)]
pub extern "system" fn ChangeTimerQueueTimer(queue: usize, timer: usize, due: u32, period: u32) -> i32 {
    if !check_timer(queue, timer) {
        return 0;
    }
    let t = timer as *mut Object;
    lock();
    // SAFETY: the application's timer (deleted, if its callback calls this
    // after that). Stopping it tells whether it was still due, with no
    // moment between for it to expire in.
    unsafe {
        if !(*t).deleted {
            let waiting = TpSetTimerEx((*t).tp, ptr::null(), 0, 0) != 0 || (*t).dormant;
            // Expired, but still queued for the persistent thread: that one
            // callback is taken back.
            let queued = !waiting && (*t).persistent && !(*t).started;
            if queued {
                (*t).stale += 1;
            }
            if waiting || queued {
                start_timer(t, due, period);
            }
        }
    }
    unlock();
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteTimerQueueTimer(queue: usize, timer: usize, completion: usize) -> i32 {
    if shutting_down() {
        return 1;
    }
    if !check_timer(queue, timer) {
        return 0;
    }
    // SAFETY: the application's timer.
    unsafe { delete(timer as *mut Object, completion) }
}

/// The older form of `CreateTimerQueueTimer`: the timer, or NULL.
#[unsafe(no_mangle)]
pub extern "system" fn SetTimerQueueTimer(queue: usize, callback: usize, context: usize, due: u32, period: u32, _prefer_io: i32) -> usize {
    let mut timer = 0;
    // SAFETY: a valid out pointer; the rest is forwarded.
    unsafe { CreateTimerQueueTimer(&mut timer, queue, callback, context, due, period, 0) };
    timer
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelTimerQueueTimer(queue: usize, timer: usize) -> i32 {
    DeleteTimerQueueTimer(queue, timer, 0)
}

// ----------------------------------------------------- registered waits ----

/// Makes `w` wait (again), its timeout counted from now.
///
/// # Safety
/// The lock is held; `w` is not deleted.
unsafe fn start_wait(w: *mut Object) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let timeout = timeout_ms((*w).timeout);
        TpSetWaitEx((*w).tp, (*w).handle, timeout_ptr(&timeout), 0)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterWaitForSingleObject(out: *mut usize, handle: usize, callback: usize, context: usize, ms: u32, flags: u32) -> i32 {
    let handle = crate::file::std_handle(handle);
    let w = if matches!(handle, 0 | INVALID_HANDLE_VALUE | CURRENT_THREAD) || callback == 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        ptr::null_mut()
    } else {
        new_object(Kind::Wait, callback, context, flags, WT_EXECUTEINWAITTHREAD | WT_PERSISTENT)
    };
    // SAFETY: the caller's out pointer and the wait just made.
    unsafe {
        // Before the wait starts: its callback may look for the handle.
        out.write(w as usize);
        if w.is_null() {
            return 0;
        }
        // The wait is not set yet: only this call knows it.
        let mut s = nt::NtDuplicateObject(CURRENT_PROCESS, handle, CURRENT_PROCESS, &mut (*w).handle, 0, 0, DUPLICATE_SAME_ACCESS);
        lock();
        (*w).timeout = ms;
        (*w).repeat = flags & WT_EXECUTEONLYONCE == 0;
        (*w).in_wait_thread = flags & WT_EXECUTEINWAITTHREAD != 0;
        if s >= 0 {
            s = start_wait(w);
        }
        // From here on a callback may have deleted a wait that started.
        unlock();
        if s < 0 {
            out.write(0);
            finish(w);
            return fail(s);
        }
    }
    1
}

/// `RegisterWaitForSingleObject` that returns the wait, or NULL.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterWaitForSingleObjectEx(handle: usize, callback: usize, context: usize, ms: u32, flags: u32) -> usize {
    let mut wait = 0;
    // SAFETY: a valid out pointer; the rest is forwarded.
    unsafe { RegisterWaitForSingleObject(&mut wait, handle, callback, context, ms, flags) };
    wait
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterWaitEx(wait: usize, completion: usize) -> i32 {
    if wait == 0 {
        return refuse(ERROR_INVALID_HANDLE);
    }
    if shutting_down() {
        return 1;
    }
    let w = wait as *mut Object;
    // SAFETY: the application's wait, used with the lock held.
    unsafe {
        lock();
        // From its own callback in the thread that waits, a wait counts as
        // not running, and INVALID_HANDLE_VALUE does not wait. `run`
        // finishes it, and sets the event, when the callback returns.
        let inside = (*w).thread == GetCurrentThreadId();
        if inside {
            stop(w);
            if completion != INVALID_HANDLE_VALUE {
                (*w).event = completion;
            }
        }
        unlock();
        if inside {
            return 1;
        }
        delete(w, completion)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterWait(wait: usize) -> i32 {
    UnregisterWaitEx(wait, 0)
}
