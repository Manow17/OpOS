//! The thread pool API (`CreateThreadpoolWork`, `SetThreadpoolTimer`,
//! `CreateThreadpoolCleanupGroup`, `QueueUserWorkItem`, ...): thin
//! wrappers over ntdll's `Tp*` functions (see ntdll's `tp` module) that turn
//! their statuses into last errors. The callback environment functions
//! (`InitializeThreadpoolEnvironment`, `SetThreadpoolCallbackPool`, ...) are
//! inline in the Windows headers: they only fill in the structure.

use crate::error::fail;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn TpAllocPool(out: *mut usize, reserved: usize) -> i32;
    fn TpReleasePool(pool: usize);
    fn TpSetPoolMaxThreads(pool: usize, max: u32);
    fn TpSetPoolMinThreads(pool: usize, min: u32) -> i32;
    fn TpQueryPoolStackInformation(pool: usize, info: *mut usize) -> i32;
    fn TpSetPoolStackInformation(pool: usize, info: *const usize) -> i32;
    fn TpAllocWork(out: *mut usize, callback: usize, context: usize, env: usize) -> i32;
    fn TpPostWork(work: usize);
    fn TpWaitForWork(work: usize, cancel: u32);
    fn TpReleaseWork(work: usize);
    fn TpSimpleTryPost(callback: usize, context: usize, env: usize) -> i32;
    fn TpAllocTimer(out: *mut usize, callback: usize, context: usize, env: usize) -> i32;
    fn TpSetTimer(timer: usize, due: *const i64, period: u32, window: u32);
    fn TpSetTimerEx(timer: usize, due: *const i64, period: u32, window: u32) -> i32;
    fn TpIsTimerSet(timer: usize) -> u32;
    fn TpWaitForTimer(timer: usize, cancel: u32);
    fn TpReleaseTimer(timer: usize);
    fn TpAllocWait(out: *mut usize, callback: usize, context: usize, env: usize) -> i32;
    fn TpSetWait(wait: usize, handle: usize, timeout: *const i64);
    fn TpSetWaitEx(wait: usize, handle: usize, timeout: *const i64, reserved: usize) -> i32;
    fn TpWaitForWait(wait: usize, cancel: u32);
    fn TpReleaseWait(wait: usize);
    fn OpTpAllocIo(out: *mut usize, file: usize, callback: usize, context: usize, env: usize) -> i32;
    fn OpTpStartIo(io: usize);
    fn OpTpCancelIo(io: usize);
    fn OpTpWaitForIo(io: usize, cancel: u32);
    fn OpTpReleaseIo(io: usize);
    fn TpAllocCleanupGroup(out: *mut usize) -> i32;
    fn TpReleaseCleanupGroupMembers(group: usize, cancel: u32, context: usize);
    fn TpReleaseCleanupGroup(group: usize);
    fn TpCallbackSetEventOnCompletion(instance: usize, event: usize);
    fn TpCallbackReleaseSemaphoreOnCompletion(instance: usize, semaphore: usize, count: i32);
    fn TpCallbackReleaseMutexOnCompletion(instance: usize, mutex: usize);
    fn TpCallbackLeaveCriticalSectionOnCompletion(instance: usize, critical_section: usize);
    fn TpCallbackUnloadDllOnCompletion(instance: usize, module: usize);
    fn TpCallbackMayRunLong(instance: usize) -> i32;
    fn TpDisassociateCallback(instance: usize);
    fn RtlQueueWorkItem(function: usize, context: usize, flags: u32) -> i32;
}

/// A FILETIME the application points at (4-byte aligned) as the 64-bit
/// time ntdll takes; null stays null.
fn time(t: *const i64) -> Option<i64> {
    // SAFETY: the caller's FILETIME.
    (!t.is_null()).then(|| unsafe { t.read_unaligned() })
}

fn pointer(t: &Option<i64>) -> *const i64 {
    t.as_ref().map_or(core::ptr::null(), |v| v as *const i64)
}

/// The object `alloc` makes, or 0 with the last error set.
fn make(alloc: impl FnOnce(*mut usize) -> i32) -> usize {
    let mut object = 0usize;
    let s = alloc(&mut object);
    if s < 0 {
        fail(s);
        return 0;
    }
    object
}

// ------------------------------------------------------------------ pools ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpool(reserved: usize) -> usize {
    // SAFETY: an out pointer.
    make(|out| unsafe { TpAllocPool(out, reserved) })
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpool(pool: usize) {
    // SAFETY: the application's pool.
    unsafe { TpReleasePool(pool) };
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadpoolThreadMaximum(pool: usize, max: u32) {
    // SAFETY: the application's pool.
    unsafe { TpSetPoolMaxThreads(pool, max) };
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadpoolThreadMinimum(pool: usize, min: u32) -> i32 {
    // SAFETY: the application's pool.
    let s = unsafe { TpSetPoolMinThreads(pool, min) };
    if s < 0 { fail(s) } else { 1 }
}

/// TP_POOL_STACK_INFORMATION is {StackReserve, StackCommit}.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolStackInformation(pool: usize, info: *const usize) -> i32 {
    // SAFETY: the application's pool and information.
    let s = unsafe { TpSetPoolStackInformation(pool, info) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryThreadpoolStackInformation(pool: usize, info: *mut usize) -> i32 {
    // SAFETY: the application's pool and out pointer.
    let s = unsafe { TpQueryPoolStackInformation(pool, info) };
    if s < 0 { fail(s) } else { 1 }
}

// ------------------------------------------------------------------- work ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolWork(callback: usize, context: usize, env: usize) -> usize {
    // SAFETY: an out pointer and the application's environment.
    make(|out| unsafe { TpAllocWork(out, callback, context, env) })
}

#[unsafe(no_mangle)]
pub extern "system" fn SubmitThreadpoolWork(work: usize) {
    // SAFETY: the application's work object.
    unsafe { TpPostWork(work) };
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForThreadpoolWorkCallbacks(work: usize, cancel: i32) {
    // SAFETY: the application's work object.
    unsafe { TpWaitForWork(work, cancel as u32) };
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolWork(work: usize) {
    // SAFETY: the application's work object.
    unsafe { TpReleaseWork(work) };
}

#[unsafe(no_mangle)]
pub extern "system" fn TrySubmitThreadpoolCallback(callback: usize, context: usize, env: usize) -> i32 {
    // SAFETY: the application's environment.
    let s = unsafe { TpSimpleTryPost(callback, context, env) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn QueueUserWorkItem(function: usize, context: usize, flags: u32) -> i32 {
    // SAFETY: the application's function.
    let s = unsafe { RtlQueueWorkItem(function, context, flags) };
    if s < 0 { fail(s) } else { 1 }
}

// ----------------------------------------------------------------- timers ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolTimer(callback: usize, context: usize, env: usize) -> usize {
    // SAFETY: an out pointer and the application's environment.
    make(|out| unsafe { TpAllocTimer(out, callback, context, env) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimer(timer: usize, due: *const i64, period: u32, window: u32) {
    let due = time(due);
    // SAFETY: the application's timer.
    unsafe { TpSetTimer(timer, pointer(&due), period, window) };
}

/// Like `SetThreadpoolTimer`; true if the timer was set before.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimerEx(timer: usize, due: *const i64, period: u32, window: u32) -> i32 {
    let due = time(due);
    // SAFETY: the application's timer.
    unsafe { TpSetTimerEx(timer, pointer(&due), period, window) }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThreadpoolTimerSet(timer: usize) -> i32 {
    // SAFETY: the application's timer.
    unsafe { TpIsTimerSet(timer) as i32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForThreadpoolTimerCallbacks(timer: usize, cancel: i32) {
    // SAFETY: the application's timer.
    unsafe { TpWaitForTimer(timer, cancel as u32) };
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolTimer(timer: usize) {
    // SAFETY: the application's timer.
    unsafe { TpReleaseTimer(timer) };
}

// ------------------------------------------------------------------ waits ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolWait(callback: usize, context: usize, env: usize) -> usize {
    // SAFETY: an out pointer and the application's environment.
    make(|out| unsafe { TpAllocWait(out, callback, context, env) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolWait(wait: usize, handle: usize, timeout: *const i64) {
    let timeout = time(timeout);
    // SAFETY: the application's wait.
    unsafe { TpSetWait(wait, handle, pointer(&timeout)) };
}

/// Like `SetThreadpoolWait`; true if the wait was waiting before.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolWaitEx(wait: usize, handle: usize, timeout: *const i64, reserved: usize) -> i32 {
    let timeout = time(timeout);
    // SAFETY: the application's wait.
    let s = unsafe { TpSetWaitEx(wait, handle, pointer(&timeout), reserved) };
    if s < 0 {
        fail(s);
        0
    } else {
        s
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForThreadpoolWaitCallbacks(wait: usize, cancel: i32) {
    // SAFETY: the application's wait.
    unsafe { TpWaitForWait(wait, cancel as u32) };
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolWait(wait: usize) {
    // SAFETY: the application's wait.
    unsafe { TpReleaseWait(wait) };
}

// -------------------------------------------------------------------- I/O ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolIo(file: usize, callback: usize, context: usize, env: usize) -> usize {
    // SAFETY: a valid out pointer and the caller's environment.
    make(|out| unsafe { OpTpAllocIo(out, file, callback, context, env) })
}

#[unsafe(no_mangle)]
pub extern "system" fn StartThreadpoolIo(io: usize) {
    // SAFETY: the caller's object.
    unsafe { OpTpStartIo(io) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelThreadpoolIo(io: usize) {
    // SAFETY: the caller's object.
    unsafe { OpTpCancelIo(io) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForThreadpoolIoCallbacks(io: usize, cancel: i32) {
    // SAFETY: the caller's object.
    unsafe { OpTpWaitForIo(io, u32::from(cancel != 0)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolIo(io: usize) {
    // SAFETY: the caller's object.
    unsafe { OpTpReleaseIo(io) }
}

// --------------------------------------------------------- cleanup groups ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolCleanupGroup() -> usize {
    // SAFETY: an out pointer.
    make(|out| unsafe { TpAllocCleanupGroup(out) })
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolCleanupGroupMembers(group: usize, cancel: i32, context: usize) {
    // SAFETY: the application's group.
    unsafe { TpReleaseCleanupGroupMembers(group, cancel as u32, context) };
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolCleanupGroup(group: usize) {
    // SAFETY: the application's group.
    unsafe { TpReleaseCleanupGroup(group) };
}

// ---------------------------------------------------- what callbacks ask ----

#[unsafe(no_mangle)]
pub extern "system" fn SetEventWhenCallbackReturns(instance: usize, event: usize) {
    // SAFETY: the instance of the running callback.
    unsafe { TpCallbackSetEventOnCompletion(instance, event) };
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseSemaphoreWhenCallbackReturns(instance: usize, semaphore: usize, count: u32) {
    // SAFETY: as above.
    unsafe { TpCallbackReleaseSemaphoreOnCompletion(instance, semaphore, count as i32) };
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseMutexWhenCallbackReturns(instance: usize, mutex: usize) {
    // SAFETY: as above.
    unsafe { TpCallbackReleaseMutexOnCompletion(instance, mutex) };
}

#[unsafe(no_mangle)]
pub extern "system" fn LeaveCriticalSectionWhenCallbackReturns(instance: usize, critical_section: usize) {
    // SAFETY: as above.
    unsafe { TpCallbackLeaveCriticalSectionOnCompletion(instance, critical_section) };
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeLibraryWhenCallbackReturns(instance: usize, module: usize) {
    // SAFETY: as above.
    unsafe { TpCallbackUnloadDllOnCompletion(instance, module) };
}

#[unsafe(no_mangle)]
pub extern "system" fn DisassociateCurrentThreadFromCallback(instance: usize) {
    // SAFETY: as above.
    unsafe { TpDisassociateCallback(instance) };
}

/// True if the pool can take the callback's long run (it adds a thread for
/// the callbacks queued behind it); false with ERROR_TOO_MANY_THREADS if
/// the pool is at its limit.
#[unsafe(no_mangle)]
pub extern "system" fn CallbackMayRunLong(instance: usize) -> i32 {
    // SAFETY: as above.
    let s = unsafe { TpCallbackMayRunLong(instance) };
    if s < 0 { fail(s) } else { 1 }
}
