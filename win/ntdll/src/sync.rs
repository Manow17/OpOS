//! User-mode synchronisation, built on the kernel's thread alerts
//! (`NtWaitForAlertByThreadId` / `NtAlertThreadByThreadId`) as on Windows
//! 8 and later: no kernel object exists until a thread really has to sleep.
//!
//! * `RtlWaitOnAddress` keeps waiters in a table hashed by address; a wake
//!   unlinks a waiter and alerts its thread. Waking is never lost: a waiter
//!   is in the table before it checks the value one last time.
//! * Critical sections are a three-state lock word (free, held, held with
//!   waiters) with recursion and optional spinning.
//! * SRW locks keep a writer bit, a waiters bit and a reader count in one
//!   word; condition variables are a sequence number.
//!
//! All of these may wake spuriously; their callers loop, as the Windows
//! documentation requires of WaitOnAddress users.

use crate::nt::{NtAlertThreadByThreadId, NtTerminateProcess, NtWaitForAlertByThreadId};
use crate::teb;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_TIMEOUT: i32 = 0x102;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const CURRENT_PROCESS: usize = usize::MAX;

// ------------------------------------------------------ WaitOnAddress ----

/// A waiting thread, on its own stack while it waits.
struct Waiter {
    addr: usize,
    tid: usize,
    next: *mut Waiter,
    prev: *mut Waiter,
    linked: bool,
}

struct Bucket {
    lock: AtomicBool,
    head: core::cell::UnsafeCell<*mut Waiter>,
}

// SAFETY: `head` is only touched with `lock` held.
unsafe impl Sync for Bucket {}

const BUCKETS: usize = 128;

static TABLE: [Bucket; BUCKETS] = [const { Bucket { lock: AtomicBool::new(false), head: core::cell::UnsafeCell::new(ptr::null_mut()) } }; BUCKETS];

fn bucket(addr: usize) -> &'static Bucket {
    &TABLE[(addr >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (usize::BITS - 7)]
}

impl Bucket {
    fn lock(&self) {
        while self.lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
    }
    fn unlock(&self) {
        self.lock.store(false, Ordering::Release);
    }
    /// # Safety
    /// The bucket lock must be held; `w` must not be linked.
    unsafe fn push(&self, w: *mut Waiter) {
        // SAFETY: the caller's contract.
        unsafe {
            let head = *self.head.get();
            (*w).next = head;
            (*w).prev = ptr::null_mut();
            if !head.is_null() {
                (*head).prev = w;
            }
            *self.head.get() = w;
            (*w).linked = true;
        }
    }
    /// # Safety
    /// The bucket lock must be held; `w` must be linked here.
    unsafe fn remove(&self, w: *mut Waiter) {
        // SAFETY: the caller's contract.
        unsafe {
            if (*w).prev.is_null() {
                *self.head.get() = (*w).next;
            } else {
                (*(*w).prev).next = (*w).next;
            }
            if !(*w).next.is_null() {
                (*(*w).next).prev = (*w).prev;
            }
            (*w).linked = false;
        }
    }
}

/// True if `size` bytes at `addr` equal those at `compare`.
///
/// # Safety
/// Both must be readable for `size` bytes, naturally aligned.
unsafe fn same(addr: usize, compare: usize, size: usize) -> bool {
    // SAFETY: the caller's contract; atomic loads of the watched value.
    unsafe {
        match size {
            1 => (*(addr as *const AtomicU8)).load(Ordering::SeqCst) == (compare as *const u8).read(),
            2 => (*(addr as *const AtomicU16)).load(Ordering::SeqCst) == (compare as *const u16).read(),
            4 => (*(addr as *const AtomicU32)).load(Ordering::SeqCst) == (compare as *const u32).read(),
            _ => (*(addr as *const AtomicU64)).load(Ordering::SeqCst) == (compare as *const u64).read(),
        }
    }
}

/// Waits while the `size` bytes at `addr` equal those at `compare`.
/// `timeout` is NT style (100 ns units, negative = relative), NULL =
/// forever. Returns STATUS_SUCCESS (woken or value changed) or
/// STATUS_TIMEOUT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWaitOnAddress(addr: usize, compare: usize, size: usize, timeout: *const i64) -> i32 {
    if !matches!(size, 1 | 2 | 4 | 8) || addr % size != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let b = bucket(addr);
    let mut w = Waiter { addr, tid: teb::thread_id(), next: ptr::null_mut(), prev: ptr::null_mut(), linked: false };
    let wp = &raw mut w;
    b.lock();
    // SAFETY: the caller's addresses; the bucket lock is held.
    if !unsafe { same(addr, compare, size) } {
        b.unlock();
        return STATUS_SUCCESS;
    }
    // SAFETY: `w` lives until it is unlinked below.
    unsafe { b.push(wp) };
    b.unlock();
    // SAFETY: valid timeout pointer or NULL.
    let s = unsafe { NtWaitForAlertByThreadId(addr, timeout as usize) };
    b.lock();
    // SAFETY: as above.
    let still = unsafe { (*wp).linked };
    if still {
        // Timed out (or a stale alert): nobody unlinked us.
        // SAFETY: linked in this bucket.
        unsafe { b.remove(wp) };
    }
    b.unlock();
    if s == STATUS_TIMEOUT && still { STATUS_TIMEOUT } else { STATUS_SUCCESS }
}

fn wake(addr: usize, all: bool) {
    let b = bucket(addr);
    let mut tids = [0usize; 32];
    loop {
        let mut n = 0;
        b.lock();
        // SAFETY: the bucket lock is held; waiters stay valid while linked.
        unsafe {
            let mut w = *b.head.get();
            while !w.is_null() && n < tids.len() {
                let next = (*w).next;
                if (*w).addr == addr {
                    tids[n] = (*w).tid;
                    n += 1;
                    b.remove(w);
                    if !all {
                        break;
                    }
                }
                w = next;
            }
        }
        b.unlock();
        for &t in &tids[..n] {
            // SAFETY: a thread of our process (an exited one is ignored).
            unsafe { NtAlertThreadByThreadId(t) };
        }
        if !all || n < tids.len() {
            return;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlWakeAddressSingle(addr: usize) {
    wake(addr, false);
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlWakeAddressAll(addr: usize) {
    wake(addr, true);
}

/// Set by [`other_threads_ended`]: [`ENDING`] and the status the process
/// ends with.
static EXIT: AtomicU64 = AtomicU64::new(0);
const ENDING: u64 = 1 << 32;

/// ExitProcess has ended the other threads and goes on to end the process
/// with `status`. Empties the table: they may have held a bucket's lock, and
/// the waiters were on their stacks, which are gone.
///
/// # Safety
/// The caller is the only thread of the process.
pub unsafe fn other_threads_ended(status: u32) {
    EXIT.store(ENDING | u64::from(status), Ordering::Release);
    for b in &TABLE {
        // SAFETY: nobody else is there to touch the list.
        unsafe { *b.head.get() = ptr::null_mut() };
        b.unlock();
    }
}

/// Waits while the `size` bytes at `lock`, a critical section's or an SRW
/// lock's, equal those at `seen`: until its holder lets go.
///
/// In a process whose other threads were ended nobody will. As on Windows
/// (measured, exitlock.c) it ends here and now, with the status it was
/// ending with; the DLLs not detached yet never are. Every other wait goes
/// on for ever there, and so it does here.
///
/// # Safety
/// As for [`RtlWaitOnAddress`].
unsafe fn wait_for_holder(lock: usize, seen: usize, size: usize) {
    let exit = EXIT.load(Ordering::Acquire);
    if exit & ENDING != 0 {
        // SAFETY: ending our own process.
        unsafe { NtTerminateProcess(CURRENT_PROCESS, exit as u32 as usize) };
    }
    // SAFETY: the caller's contract.
    unsafe { RtlWaitOnAddress(lock, seen, size, ptr::null()) };
}

// ---------------------------------------------------- critical sections ----

/// RTL_CRITICAL_SECTION (40 bytes on x64).
#[repr(C)]
pub struct CriticalSection {
    pub debug_info: usize,
    /// -1 free, 0 held, 1 held with (possible) waiters.
    pub lock_count: AtomicI32,
    pub recursion_count: AtomicI32,
    pub owning_thread: AtomicUsize,
    pub lock_semaphore: usize,
    pub spin_count: usize,
}

impl CriticalSection {
    pub const fn new() -> Self {
        CriticalSection { debug_info: usize::MAX, lock_count: AtomicI32::new(-1), recursion_count: AtomicI32::new(0), owning_thread: AtomicUsize::new(0), lock_semaphore: 0, spin_count: 0 }
    }

    pub fn enter(&self) {
        let me = teb::thread_id();
        if self.owning_thread.load(Ordering::Relaxed) == me {
            self.recursion_count.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let mut spins = self.spin_count & 0x00FF_FFFF;
        loop {
            if self.lock_count.compare_exchange(-1, 0, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                break;
            }
            if spins == 0 {
                // Contended: mark it so the owner wakes us, then sleep while
                // it stays held.
                let held = 1;
                let mut c = self.lock_count.swap(held, Ordering::Acquire);
                while c != -1 {
                    // SAFETY: both point at i32s.
                    unsafe { wait_for_holder(self.lock_count.as_ptr() as usize, &raw const held as usize, 4) };
                    c = self.lock_count.swap(held, Ordering::Acquire);
                }
                break;
            }
            spins -= 1;
            core::hint::spin_loop();
        }
        self.owning_thread.store(me, Ordering::Relaxed);
        self.recursion_count.store(1, Ordering::Relaxed);
    }

    pub fn try_enter(&self) -> bool {
        let me = teb::thread_id();
        if self.owning_thread.load(Ordering::Relaxed) == me {
            self.recursion_count.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        if self.lock_count.compare_exchange(-1, 0, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            self.owning_thread.store(me, Ordering::Relaxed);
            self.recursion_count.store(1, Ordering::Relaxed);
            return true;
        }
        false
    }

    pub fn leave(&self) {
        if self.recursion_count.fetch_sub(1, Ordering::Relaxed) > 1 {
            return;
        }
        self.owning_thread.store(0, Ordering::Relaxed);
        if self.lock_count.swap(-1, Ordering::Release) == 1 {
            RtlWakeAddressSingle(self.lock_count.as_ptr() as usize);
        }
    }

    pub fn held_by_me(&self) -> bool {
        self.owning_thread.load(Ordering::Relaxed) == teb::thread_id()
    }
}

/// ntdll's own recursive lock (the loader lock, heap locks).
pub type Lock = CriticalSection;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCriticalSection(cs: *mut CriticalSection) -> i32 {
    // SAFETY: the caller's critical section.
    unsafe { cs.write(CriticalSection::new()) };
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCriticalSectionAndSpinCount(cs: *mut CriticalSection, spin: u32) -> i32 {
    // SAFETY: the caller's critical section.
    unsafe {
        cs.write(CriticalSection::new());
        (*cs).spin_count = spin as usize;
    }
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCriticalSectionEx(cs: *mut CriticalSection, spin: u32, _flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { RtlInitializeCriticalSectionAndSpinCount(cs, spin) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetCriticalSectionSpinCount(cs: *mut CriticalSection, spin: u32) -> u32 {
    // SAFETY: the caller's critical section.
    unsafe {
        let old = (*cs).spin_count as u32;
        (*cs).spin_count = spin as usize;
        old
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEnterCriticalSection(cs: *mut CriticalSection) -> i32 {
    // SAFETY: the caller's initialised critical section.
    unsafe { (*cs).enter() };
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLeaveCriticalSection(cs: *mut CriticalSection) -> i32 {
    // SAFETY: as above.
    unsafe { (*cs).leave() };
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTryEnterCriticalSection(cs: *mut CriticalSection) -> u8 {
    // SAFETY: as above.
    u8::from(unsafe { (*cs).try_enter() })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteCriticalSection(_cs: *mut CriticalSection) -> i32 {
    // Nothing is allocated for a critical section.
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsCriticalSectionLocked(cs: *mut CriticalSection) -> u32 {
    // SAFETY: as above.
    u32::from(unsafe { (*cs).lock_count.load(Ordering::Relaxed) } != -1)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsCriticalSectionLockedByThread(cs: *mut CriticalSection) -> u32 {
    // SAFETY: as above.
    u32::from(unsafe { (*cs).held_by_me() })
}

// ------------------------------------------------------------ SRW locks ----

const SRW_WRITER: usize = 1;
const SRW_WAITERS: usize = 2;
const SRW_READER: usize = 4;

/// An SRW lock: one pointer-sized word.
#[repr(transparent)]
pub struct SrwLock(AtomicUsize);

impl SrwLock {
    /// An unlocked SRW lock (SRWLOCK_INIT).
    pub const fn new() -> Self {
        SrwLock(AtomicUsize::new(0))
    }

    fn wait(&self, seen: usize) {
        // SAFETY: both point at usizes.
        unsafe { wait_for_holder(self.0.as_ptr() as usize, &raw const seen as usize, 8) };
    }
    fn wake_all(&self) {
        RtlWakeAddressAll(self.0.as_ptr() as usize);
    }

    pub fn try_exclusive(&self) -> bool {
        self.0.compare_exchange(0, SRW_WRITER, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    pub fn exclusive(&self) {
        loop {
            let v = self.0.load(Ordering::Relaxed);
            if v & !SRW_WAITERS == 0 {
                if self.0.compare_exchange_weak(v, v | SRW_WRITER, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                    return;
                }
                continue;
            }
            if v & SRW_WAITERS == 0 && self.0.compare_exchange_weak(v, v | SRW_WAITERS, Ordering::Relaxed, Ordering::Relaxed).is_err() {
                continue;
            }
            self.wait(v | SRW_WAITERS);
        }
    }

    pub fn release_exclusive(&self) {
        if self.0.swap(0, Ordering::Release) & SRW_WAITERS != 0 {
            self.wake_all();
        }
    }

    pub fn try_shared(&self) -> bool {
        let v = self.0.load(Ordering::Relaxed);
        v & (SRW_WRITER | SRW_WAITERS) == 0 && self.0.compare_exchange(v, v + SRW_READER, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    pub fn shared(&self) {
        loop {
            let v = self.0.load(Ordering::Relaxed);
            // Waiting writers block new readers, so writers are not starved.
            if v & (SRW_WRITER | SRW_WAITERS) == 0 {
                if self.0.compare_exchange_weak(v, v + SRW_READER, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                    return;
                }
                continue;
            }
            if v & SRW_WAITERS == 0 && self.0.compare_exchange_weak(v, v | SRW_WAITERS, Ordering::Relaxed, Ordering::Relaxed).is_err() {
                continue;
            }
            self.wait(v | SRW_WAITERS);
        }
    }

    pub fn release_shared(&self) {
        let v = self.0.fetch_sub(SRW_READER, Ordering::Release) - SRW_READER;
        if v == SRW_WAITERS && self.0.compare_exchange(SRW_WAITERS, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            self.wake_all();
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeSRWLock(l: *mut SrwLock) {
    // SAFETY: the caller's lock.
    unsafe { l.write(SrwLock(AtomicUsize::new(0))) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquireSRWLockExclusive(l: *mut SrwLock) {
    // SAFETY: the caller's lock.
    unsafe { (*l).exclusive() };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquireSRWLockShared(l: *mut SrwLock) {
    // SAFETY: the caller's lock.
    unsafe { (*l).shared() };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleaseSRWLockExclusive(l: *mut SrwLock) {
    // SAFETY: the caller's lock.
    unsafe { (*l).release_exclusive() };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleaseSRWLockShared(l: *mut SrwLock) {
    // SAFETY: the caller's lock.
    unsafe { (*l).release_shared() };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTryAcquireSRWLockExclusive(l: *mut SrwLock) -> u8 {
    // SAFETY: the caller's lock.
    u8::from(unsafe { (*l).try_exclusive() })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTryAcquireSRWLockShared(l: *mut SrwLock) -> u8 {
    // SAFETY: the caller's lock.
    u8::from(unsafe { (*l).try_shared() })
}

// ---------------------------------------------------- condition variables ----

/// A condition variable: a sequence number bumped by every wake.
#[repr(transparent)]
pub struct CondVar(AtomicUsize);

impl CondVar {
    /// A condition variable no one waits on (CONDITION_VARIABLE_INIT).
    pub const fn new() -> Self {
        CondVar(AtomicUsize::new(0))
    }

    /// Releases `l` (held exclusively), sleeps until woken or for `timeout`
    /// (NT units: negative = relative 100 ns; None = forever), and takes `l`
    /// again. False if the timeout passed. May wake spuriously.
    pub fn sleep_exclusive(&self, l: &SrwLock, timeout: Option<i64>) -> bool {
        let t = timeout.unwrap_or(0);
        let p = if timeout.is_some() { &raw const t } else { ptr::null() };
        cv_sleep(self, p, || l.release_exclusive(), || l.exclusive()) != STATUS_TIMEOUT
    }

    pub fn wake_one(&self) {
        self.0.fetch_add(1, Ordering::Release);
        RtlWakeAddressSingle(self.0.as_ptr() as usize);
    }

    pub fn wake_all(&self) {
        self.0.fetch_add(1, Ordering::Release);
        RtlWakeAddressAll(self.0.as_ptr() as usize);
    }
}

/// Sleeps on `cv` after `release()`, then `reacquire()`s. Returns
/// STATUS_TIMEOUT if the timeout passed.
fn cv_sleep(cv: &CondVar, timeout: *const i64, release: impl FnOnce(), reacquire: impl FnOnce()) -> i32 {
    let seq = cv.0.load(Ordering::Acquire);
    release();
    // SAFETY: both point at usizes.
    let s = unsafe { RtlWaitOnAddress(cv.0.as_ptr() as usize, &raw const seq as usize, 8, timeout) };
    reacquire();
    s
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeConditionVariable(cv: *mut CondVar) {
    // SAFETY: the caller's condition variable.
    unsafe { cv.write(CondVar(AtomicUsize::new(0))) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSleepConditionVariableCS(cv: *mut CondVar, cs: *mut CriticalSection, timeout: *const i64) -> i32 {
    // SAFETY: the caller holds `cs` (once, as required) and owns `cv`.
    unsafe { cv_sleep(&*cv, timeout, || (*cs).leave(), || (*cs).enter()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSleepConditionVariableSRW(cv: *mut CondVar, l: *mut SrwLock, timeout: *const i64, flags: u32) -> i32 {
    // CONDITION_VARIABLE_LOCKMODE_SHARED = 1.
    let shared = flags & 1 != 0;
    // SAFETY: the caller holds `l` in the mode `flags` says.
    unsafe {
        cv_sleep(
            &*cv,
            timeout,
            || if shared { (*l).release_shared() } else { (*l).release_exclusive() },
            || if shared { (*l).shared() } else { (*l).exclusive() },
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWakeConditionVariable(cv: *mut CondVar) {
    // SAFETY: the caller's condition variable.
    unsafe { (*cv).0.fetch_add(1, Ordering::Release) };
    RtlWakeAddressSingle(cv as usize);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWakeAllConditionVariable(cv: *mut CondVar) {
    // SAFETY: the caller's condition variable.
    unsafe { (*cv).0.fetch_add(1, Ordering::Release) };
    RtlWakeAddressAll(cv as usize);
}

// ---------------------------------------------------------------- run once ----

/// RTL_RUN_ONCE: 0 = not started, 1 = in progress (bit 0), else done with
/// the context in the upper bits (bit 1 set).
#[repr(transparent)]
pub struct RunOnce(AtomicIsize);

const RUN_ONCE_CHECK_ONLY: u32 = 1;
const RUN_ONCE_ASYNC: u32 = 2;
const RUN_ONCE_INIT_FAILED: u32 = 4;
const STATUS_PENDING: i32 = 0x103;
const STATUS_UNSUCCESSFUL: i32 = 0xC000_0001u32 as i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceInitialize(r: *mut RunOnce) {
    // SAFETY: the caller's run-once.
    unsafe { r.write(RunOnce(AtomicIsize::new(0))) };
}

/// Starts or waits for the one-time initialisation. Returns
/// STATUS_PENDING if the caller must initialise (then call
/// RtlRunOnceComplete), STATUS_SUCCESS (with the context) if done.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceBeginInitialize(r: *mut RunOnce, flags: u32, context: *mut usize) -> i32 {
    if flags & RUN_ONCE_ASYNC != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's run-once.
    let r = unsafe { &*r };
    loop {
        let v = r.0.load(Ordering::Acquire);
        if v & 2 != 0 {
            if !context.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { context.write((v & !3) as usize) };
            }
            return STATUS_SUCCESS;
        }
        if flags & RUN_ONCE_CHECK_ONLY != 0 {
            return STATUS_UNSUCCESSFUL;
        }
        if v == 0 && r.0.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            return STATUS_PENDING;
        }
        if v == 1 {
            // SAFETY: both point at isizes.
            unsafe { RtlWaitOnAddress(r.0.as_ptr() as usize, &raw const v as usize, 8, ptr::null()) };
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceComplete(r: *mut RunOnce, flags: u32, context: usize) -> i32 {
    // SAFETY: the caller's run-once, which it is initialising.
    let r = unsafe { &*r };
    if context & 3 != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let new = if flags & RUN_ONCE_INIT_FAILED != 0 { 0 } else { (context | 2) as isize };
    r.0.store(new, Ordering::Release);
    RtlWakeAddressAll(r.0.as_ptr() as usize);
    STATUS_SUCCESS
}

type RunOnceFn = unsafe extern "system" fn(*mut RunOnce, usize, *mut usize) -> u32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceExecuteOnce(r: *mut RunOnce, f: RunOnceFn, parameter: usize, context: *mut usize) -> i32 {
    // SAFETY: forwarded caller contract.
    unsafe {
        match RtlRunOnceBeginInitialize(r, 0, context) {
            STATUS_PENDING => {
                let mut ctx = 0usize;
                let ok = f(r, parameter, &mut ctx) != 0;
                RtlRunOnceComplete(r, if ok { 0 } else { RUN_ONCE_INIT_FAILED }, if ok { ctx } else { 0 });
                if !ok {
                    return STATUS_UNSUCCESSFUL;
                }
                if !context.is_null() {
                    context.write(ctx);
                }
                STATUS_SUCCESS
            }
            s => s,
        }
    }
}

/// Runs `f` with `lock` held.
pub fn with<R>(lock: &Lock, f: impl FnOnce() -> R) -> R {
    lock.enter();
    let r = f();
    lock.leave();
    r
}
