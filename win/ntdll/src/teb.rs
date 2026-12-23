//! The current thread's TEB and the process's PEB.

use core::arch::asm;
use opos_winabi::{peb as P, teb as T};

/// The current thread's TEB.
#[inline]
pub fn teb() -> *mut u8 {
    let t: *mut u8;
    // SAFETY: GS points at the TEB in user mode; NT_TIB.Self holds its address.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) t, options(nostack, readonly, preserves_flags)) };
    t
}

/// The process's PEB.
#[inline]
pub fn peb() -> *mut u8 {
    // SAFETY: the TEB is mapped for the thread's lifetime.
    unsafe { (teb().add(T::PEB) as *const *mut u8).read() }
}

/// Reads a field of type `T` at `offset` from `base`.
///
/// # Safety
/// `base + offset` must be a readable, aligned field of that type.
#[inline]
pub unsafe fn get<V: Copy>(base: *mut u8, offset: usize) -> V {
    // SAFETY: the caller's contract.
    unsafe { (base.add(offset) as *const V).read() }
}

/// Writes a field of type `T` at `offset` from `base`.
///
/// # Safety
/// `base + offset` must be a writable, aligned field of that type.
#[inline]
pub unsafe fn set<V: Copy>(base: *mut u8, offset: usize, v: V) {
    // SAFETY: the caller's contract.
    unsafe { (base.add(offset) as *mut V).write(v) }
}

pub fn thread_id() -> usize {
    // SAFETY: ClientId is in the TEB.
    unsafe { get(teb(), T::CLIENT_ID_THREAD) }
}

pub fn process_id() -> usize {
    // SAFETY: as above.
    unsafe { get(teb(), T::CLIENT_ID_PROCESS) }
}

pub fn process_heap() -> usize {
    // SAFETY: a PEB field.
    unsafe { get(peb(), P::PROCESS_HEAP) }
}

pub fn process_parameters() -> *mut u8 {
    // SAFETY: a PEB field.
    unsafe { get(peb(), P::PROCESS_PARAMETERS) }
}

pub fn set_last_error(e: u32) {
    // SAFETY: a TEB field.
    unsafe { set(teb(), T::LAST_ERROR_VALUE, e) }
}

pub fn last_error() -> u32 {
    // SAFETY: a TEB field.
    unsafe { get(teb(), T::LAST_ERROR_VALUE) }
}

/// The calling thread's error mode: which errors are not shown to the user
/// (RTL_ERRORMODE_*, three bits).
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetThreadErrorMode() -> u32 {
    // SAFETY: a TEB field.
    unsafe { get(teb(), T::HARD_ERROR_MODE) }
}

/// # Safety
/// `old` is null or points to a ULONG.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetThreadErrorMode(mode: u32, old: *mut u32) -> i32 {
    const STATUS_INVALID_PARAMETER_1: i32 = 0xC000_00EFu32 as i32;
    if mode & !0x70 != 0 {
        return STATUS_INVALID_PARAMETER_1;
    }
    // SAFETY: the caller's ULONG; a TEB field.
    unsafe {
        if !old.is_null() {
            old.write(RtlGetThreadErrorMode());
        }
        set(teb(), T::HARD_ERROR_MODE, mode);
    }
    0
}
