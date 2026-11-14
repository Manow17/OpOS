//! Synchronisation: critical sections, SRW locks, condition variables,
//! one-time initialisation, WaitOnAddress, sleeping and interlocked lists.
//! The locks are ntdll's; kernel32 adds the Win32 conventions (BOOL
//! results, millisecond timeouts, ERROR_TIMEOUT).

use crate::error::SetLastError;
use crate::nt::{self, timeout_ms, timeout_ptr};

const ERROR_TIMEOUT: u32 = 1460;
const STATUS_TIMEOUT: i32 = 0x102;
const STATUS_PENDING: i32 = 0x103;

#[unsafe(no_mangle)]
pub extern "system" fn InitializeCriticalSection(cs: usize) {
    // SAFETY: the caller's CRITICAL_SECTION.
    unsafe { nt::RtlInitializeCriticalSection(cs) };
}

#[unsafe(no_mangle)]
pub extern "system" fn InitializeCriticalSectionAndSpinCount(cs: usize, spin: u32) -> i32 {
    // SAFETY: as above.
    unsafe { nt::RtlInitializeCriticalSectionAndSpinCount(cs, spin) };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn InitializeCriticalSectionEx(cs: usize, spin: u32, _flags: u32) -> i32 {
    InitializeCriticalSectionAndSpinCount(cs, spin)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCriticalSectionSpinCount(cs: usize, spin: u32) -> u32 {
    // SAFETY: as above.
    unsafe { nt::RtlSetCriticalSectionSpinCount(cs, spin) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnterCriticalSection(cs: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlEnterCriticalSection(cs) };
}

#[unsafe(no_mangle)]
pub extern "system" fn LeaveCriticalSection(cs: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlLeaveCriticalSection(cs) };
}

#[unsafe(no_mangle)]
pub extern "system" fn TryEnterCriticalSection(cs: usize) -> i32 {
    // SAFETY: as above.
    i32::from(unsafe { nt::RtlTryEnterCriticalSection(cs) })
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteCriticalSection(cs: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlDeleteCriticalSection(cs) };
}

#[unsafe(no_mangle)]
pub extern "system" fn InitializeSRWLock(l: usize) {
    // SAFETY: the caller's SRWLOCK.
    unsafe { nt::RtlInitializeSRWLock(l) };
}

#[unsafe(no_mangle)]
pub extern "system" fn AcquireSRWLockExclusive(l: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlAcquireSRWLockExclusive(l) };
}

#[unsafe(no_mangle)]
pub extern "system" fn AcquireSRWLockShared(l: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlAcquireSRWLockShared(l) };
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseSRWLockExclusive(l: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlReleaseSRWLockExclusive(l) };
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseSRWLockShared(l: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlReleaseSRWLockShared(l) };
}

#[unsafe(no_mangle)]
pub extern "system" fn TryAcquireSRWLockExclusive(l: usize) -> u8 {
    // SAFETY: as above.
    unsafe { nt::RtlTryAcquireSRWLockExclusive(l) }
}

#[unsafe(no_mangle)]
pub extern "system" fn TryAcquireSRWLockShared(l: usize) -> u8 {
    // SAFETY: as above.
    unsafe { nt::RtlTryAcquireSRWLockShared(l) }
}

#[unsafe(no_mangle)]
pub extern "system" fn InitializeConditionVariable(cv: usize) {
    // SAFETY: the caller's CONDITION_VARIABLE.
    unsafe { nt::RtlInitializeConditionVariable(cv) };
}

fn timed_out(s: i32) -> i32 {
    if s == STATUS_TIMEOUT {
        SetLastError(ERROR_TIMEOUT);
        0
    } else {
        1
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SleepConditionVariableCS(cv: usize, cs: usize, ms: u32) -> i32 {
    let t = timeout_ms(ms);
    // SAFETY: the caller holds `cs`.
    timed_out(unsafe { nt::RtlSleepConditionVariableCS(cv, cs, timeout_ptr(&t)) })
}

#[unsafe(no_mangle)]
pub extern "system" fn SleepConditionVariableSRW(cv: usize, l: usize, ms: u32, flags: u32) -> i32 {
    let t = timeout_ms(ms);
    // SAFETY: the caller holds `l`.
    timed_out(unsafe { nt::RtlSleepConditionVariableSRW(cv, l, timeout_ptr(&t), flags) })
}

#[unsafe(no_mangle)]
pub extern "system" fn WakeConditionVariable(cv: usize) {
    // SAFETY: the caller's CONDITION_VARIABLE.
    unsafe { nt::RtlWakeConditionVariable(cv) };
}

#[unsafe(no_mangle)]
pub extern "system" fn WakeAllConditionVariable(cv: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlWakeAllConditionVariable(cv) };
}

#[unsafe(no_mangle)]
pub extern "system" fn InitOnceInitialize(r: usize) {
    // SAFETY: the caller's INIT_ONCE.
    unsafe { nt::RtlRunOnceInitialize(r) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitOnceBeginInitialize(r: usize, flags: u32, pending: *mut i32, context: *mut usize) -> i32 {
    // SAFETY: the caller's INIT_ONCE and out pointers.
    let s = unsafe { nt::RtlRunOnceBeginInitialize(r, flags, context) };
    if !pending.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { pending.write(i32::from(s == STATUS_PENDING)) };
    }
    if s < 0 { crate::error::fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn InitOnceComplete(r: usize, flags: u32, context: usize) -> i32 {
    // SAFETY: the caller's INIT_ONCE.
    let s = unsafe { nt::RtlRunOnceComplete(r, flags, context) };
    if s < 0 { crate::error::fail(s) } else { 1 }
}

type InitOnceFn = unsafe extern "system" fn(usize, usize, *mut usize) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitOnceExecuteOnce(r: usize, f: InitOnceFn, parameter: usize, context: *mut usize) -> i32 {
    // SAFETY: the caller's INIT_ONCE and callback.
    unsafe {
        let mut pending = 0;
        if InitOnceBeginInitialize(r, 0, &mut pending, context) == 0 {
            return 0;
        }
        if pending == 0 {
            return 1;
        }
        let mut ctx = 0usize;
        let ok = f(r, parameter, &mut ctx) != 0;
        // INIT_ONCE_INIT_FAILED = 4.
        InitOnceComplete(r, if ok { 0 } else { 4 }, if ok { ctx } else { 0 });
        if ok && !context.is_null() {
            context.write(ctx);
        }
        i32::from(ok)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitOnAddress(addr: usize, compare: usize, size: usize, ms: u32) -> i32 {
    let t = timeout_ms(ms);
    // SAFETY: the caller's addresses.
    timed_out(unsafe { nt::RtlWaitOnAddress(addr, compare, size, timeout_ptr(&t)) })
}

#[unsafe(no_mangle)]
pub extern "system" fn WakeByAddressSingle(addr: usize) {
    // SAFETY: any address may be woken.
    unsafe { nt::RtlWakeAddressSingle(addr) };
}

#[unsafe(no_mangle)]
pub extern "system" fn WakeByAddressAll(addr: usize) {
    // SAFETY: as above.
    unsafe { nt::RtlWakeAddressAll(addr) };
}

#[unsafe(no_mangle)]
pub extern "system" fn Sleep(ms: u32) {
    SleepEx(ms, 0);
}

/// Sleeps `ms` milliseconds; an alertable sleep ends early to run the
/// thread's APCs and returns WAIT_IO_COMPLETION (0xC0).
#[unsafe(no_mangle)]
pub extern "system" fn SleepEx(ms: u32, alertable: i32) -> u32 {
    if ms == 0 && alertable == 0 {
        // SAFETY: no arguments.
        unsafe { nt::NtYieldExecution() };
        return 0;
    }
    let t = timeout_ms(ms).unwrap_or(i64::MIN);
    // SAFETY: a valid interval. STATUS_USER_APC is WAIT_IO_COMPLETION.
    let s = unsafe { nt::NtDelayExecution(u8::from(alertable != 0), &t) };
    if s == STATUS_USER_APC { WAIT_IO_COMPLETION } else { 0 }
}

const STATUS_USER_APC: i32 = 0xC0;
const WAIT_IO_COMPLETION: u32 = 0xC0;

#[unsafe(no_mangle)]
pub extern "system" fn SwitchToThread() -> i32 {
    // SAFETY: no arguments.
    unsafe { nt::NtYieldExecution() };
    1
}

// ---------------------------------------------------- interlocked lists ----
// SLIST_HEADER (16 bytes, 16-byte aligned): the first word holds the depth
// (low 16 bits) and a sequence number (high 48 bits), the second the first
// entry. Both change together with CMPXCHG16B, so a pop can never see an
// entry that was popped and pushed again in between (the ABA problem).

/// Compares the 16 bytes at `p` with `old` and replaces them with `new`.
///
/// # Safety
/// `p` must be a 16-byte aligned SLIST_HEADER.
unsafe fn cas16(p: *mut u64, old: (u64, u64), new: (u64, u64)) -> bool {
    let ok: u8;
    // SAFETY: the caller's contract; CMPXCHG16B is part of x86-64-v2 and
    // every CPU OpOS supports (rbx is saved by hand: LLVM reserves it).
    unsafe {
        core::arch::asm!(
            "xchg rbx, {nb}",
            "lock cmpxchg16b [{p}]",
            "sete {ok}",
            "mov rbx, {nb}",
            p = in(reg) p,
            nb = inout(reg) new.0 => _,
            ok = out(reg_byte) ok,
            inout("rax") old.0 => _,
            inout("rdx") old.1 => _,
            in("rcx") new.1,
        );
    }
    ok != 0
}

/// # Safety
/// `p` must be a 16-byte aligned SLIST_HEADER.
unsafe fn load16(p: *mut u64) -> (u64, u64) {
    // A failed exchange of the header with itself returns it atomically.
    let (lo, hi): (u64, u64);
    // SAFETY: as above.
    unsafe {
        core::arch::asm!(
            "xchg rbx, {t}",
            "lock cmpxchg16b [{p}]",
            "mov rbx, {t}",
            p = in(reg) p,
            t = inout(reg) 0u64 => _,
            in("rcx") 0u64,
            inout("rax") 0u64 => lo,
            inout("rdx") 0u64 => hi,
        );
    }
    (lo, hi)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSListHead(h: *mut u64) {
    // SAFETY: the caller's header.
    unsafe {
        h.write(0);
        h.add(1).write(0);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedPushEntrySList(h: *mut u64, e: *mut u64) -> *mut u64 {
    loop {
        // SAFETY: the caller's header and entry.
        let (w, first) = unsafe { load16(h) };
        // SAFETY: as above.
        unsafe { e.write(first) };
        let new = ((w & !0xFFFF).wrapping_add(1 << 16) | ((w + 1) & 0xFFFF), e as u64);
        // SAFETY: as above.
        if unsafe { cas16(h, (w, first), new) } {
            return first as *mut u64;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedPopEntrySList(h: *mut u64) -> *mut u64 {
    loop {
        // SAFETY: the caller's header.
        let (w, first) = unsafe { load16(h) };
        if first == 0 {
            return core::ptr::null_mut();
        }
        // SAFETY: entries are valid while on the list (the caller's
        // contract); a stale read is caught by the sequence number.
        let next = unsafe { (first as *const u64).read_volatile() };
        let new = ((w & !0xFFFF).wrapping_add(1 << 16) | ((w.wrapping_sub(1)) & 0xFFFF), next);
        // SAFETY: as above.
        if unsafe { cas16(h, (w, first), new) } {
            return first as *mut u64;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedFlushSList(h: *mut u64) -> *mut u64 {
    loop {
        // SAFETY: the caller's header.
        let (w, first) = unsafe { load16(h) };
        if first == 0 {
            return core::ptr::null_mut();
        }
        // SAFETY: as above.
        if unsafe { cas16(h, (w, first), ((w & !0xFFFF).wrapping_add(1 << 16), 0)) } {
            return first as *mut u64;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDepthSList(h: *mut u64) -> u16 {
    // SAFETY: the caller's header.
    (unsafe { load16(h) }.0 & 0xFFFF) as u16
}
