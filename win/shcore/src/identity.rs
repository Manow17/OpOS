//! What a process is to the shell, and what the system is.
//!
//! Measured on Windows 11 (win/tests/c/shexec.c, shreg.c): an AppUserModelID
//! is any string shorter than 128 characters, the empty one too, and can be
//! set again; until it is set, asking for it is E_FAIL.

use crate::sys::*;
use alloc::vec::Vec;
use opos_com::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, S_OK};
use opos_shelltext::{from_ansi, narrow, put, wide};

/// The longest AppUserModelID, with its NUL.
const LONGEST_ID: usize = 128;

static APP_ID: Lock<Option<Vec<u16>>> = Lock::new(None);

/// `s` in task memory, its address in `out`.
///
/// # Safety
/// `out` takes a pointer.
unsafe fn duplicate(s: &[u16], out: *mut *mut u16) -> i32 {
    let block = opos_com::alloc(2 * (s.len() + 1)).cast::<u16>();
    // SAFETY: the caller's pointer; the block takes the string and its NUL.
    unsafe {
        out.write(block);
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        put(block, s);
    }
    S_OK
}

/// SetCurrentProcessExplicitAppUserModelID.
///
/// # Safety
/// `id` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32 {
    // SAFETY: the caller's string.
    let name = unsafe { wide(id) };
    if id.is_null() || name.len() >= LONGEST_ID {
        return E_INVALIDARG;
    }
    *APP_ID.lock() = Some(name.to_vec());
    S_OK
}

/// GetCurrentProcessExplicitAppUserModelID: a copy in task memory.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentProcessExplicitAppUserModelID(out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    unsafe {
        out.write(core::ptr::null_mut());
        match &*APP_ID.lock() {
            Some(id) => duplicate(id, out),
            None => E_FAIL,
        }
    }
}

/// SHStrDupW: a copy in task memory.
///
/// # Safety
/// `s` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStrDupW(s: *const u16, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        out.write(core::ptr::null_mut());
        if s.is_null() { E_INVALIDARG } else { duplicate(wide(s), out) }
    }
}

/// SHStrDupA: a UTF-16 copy in task memory.
///
/// # Safety
/// `s` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStrDupA(s: *const u8, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        out.write(core::ptr::null_mut());
        if s.is_null() { E_INVALIDARG } else { duplicate(&from_ansi(narrow(s)), out) }
    }
}

/// IsOS: the questions whose answer is yes for a Windows 11 Pro on a single
/// PC: any NT, 4 or later, 2000 or later, XP or later, the professional one.
/// No to all that is about servers, domains, special editions, more than one
/// user or a 64-bit Windows seen by a 32-bit program.
#[unsafe(no_mangle)]
pub extern "system" fn IsOS(question: u32) -> i32 {
    const NT: u32 = 1;
    const NT4_OR_LATER: u32 = 3;
    const NT5: u32 = 4;
    const W2000_OR_LATER: u32 = 7;
    const XP_OR_LATER: u32 = 18;
    const PROFESSIONAL: u32 = 20;
    i32::from(matches!(question, NT | NT4_OR_LATER | NT5 | W2000_OR_LATER | XP_OR_LATER | PROFESSIONAL))
}
