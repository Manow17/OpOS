//! OpOS's bcrypt.dll: so far only the random number generator, whose bytes
//! come from the kernel's ChaCha20 generator (`OpGenRandom`).
//!
//! * `BCryptGenRandom` with BCRYPT_USE_SYSTEM_PREFERRED_RNG and no handle,
//!   with a handle from `BCryptOpenAlgorithmProvider(L"RNG")`, or with the
//!   RNG pseudo-handle of Windows 10 (`BCRYPT_RNG_ALG_HANDLE`, 0x81).
//!   BCRYPT_RNG_USE_ENTROPY_IN_BUFFER is accepted and ignored, as Windows 8
//!   and later ignore it.
//! * Errors as measured on Windows (`win/tests/c/bcryptrng.c`): no handle
//!   without the preferred flag is STATUS_INVALID_HANDLE; a handle with it,
//!   no buffer (even for 0 bytes) or other flags STATUS_INVALID_PARAMETER;
//!   an algorithm other than "RNG" STATUS_NOT_FOUND, except "RNG" in other
//!   letter cases, STATUS_NOT_SUPPORTED.
//!
//! Handles are entries of a fixed table in the DLL, so a handle the caller
//! made up is refused without being followed.

#![no_std]

use core::sync::atomic::{AtomicU32, Ordering};
use opos_dllrt as _;

const STATUS_SUCCESS: i32 = 0;
const STATUS_INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
const STATUS_NOT_FOUND: i32 = 0xC000_0225u32 as i32;
const STATUS_INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;

const BCRYPT_RNG_USE_ENTROPY_IN_BUFFER: u32 = 1;
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
/// The RNG pseudo-handle (Windows 10 and later).
const BCRYPT_RNG_ALG_HANDLE: usize = 0x81;

/// Open RNG providers: a handle is the address of its entry, 1 while open.
static PROVIDERS: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// The table entry `h` names, if it is an open provider's.
fn provider(h: usize) -> Option<&'static AtomicU32> {
    let base = PROVIDERS.as_ptr() as usize;
    let off = h.checked_sub(base)?;
    if off % size_of::<AtomicU32>() != 0 {
        return None;
    }
    PROVIDERS.get(off / size_of::<AtomicU32>()).filter(|e| e.load(Ordering::Acquire) == 1)
}

/// `name` (a NUL-terminated UTF-16 string) compared with "RNG": Some(true)
/// if equal, Some(false) if equal but for letter case, None otherwise.
///
/// # Safety
/// `name` is a readable NUL-terminated string.
unsafe fn is_rng(name: *const u16) -> Option<bool> {
    let want = [b'R', b'N', b'G'];
    let mut exact = true;
    for (i, &w) in want.iter().enumerate() {
        // SAFETY: the string goes on until its NUL, which ends the loop.
        let c = unsafe { *name.add(i) };
        if c == u16::from(w) {
            continue;
        }
        if c == u16::from(w.to_ascii_lowercase()) {
            exact = false;
            continue;
        }
        return None;
    }
    // SAFETY: the first three characters were not NUL.
    (unsafe { *name.add(3) } == 0).then_some(exact)
}

/// BCryptOpenAlgorithmProvider: only the RNG provider.
///
/// # Safety
/// `out` is null or writable; `algorithm` is null or a NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptOpenAlgorithmProvider(out: *mut usize, algorithm: *const u16, _implementation: *const u16, flags: u32) -> i32 {
    if out.is_null() || algorithm.is_null() || flags != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string.
    match unsafe { is_rng(algorithm) } {
        Some(true) => {}
        Some(false) => return STATUS_NOT_SUPPORTED,
        None => return STATUS_NOT_FOUND,
    }
    let Some(e) = PROVIDERS.iter().find(|e| e.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed).is_ok()) else {
        return STATUS_INSUFFICIENT_RESOURCES;
    };
    // SAFETY: checked above.
    unsafe { *out = e as *const AtomicU32 as usize };
    STATUS_SUCCESS
}

/// BCryptCloseAlgorithmProvider.
#[unsafe(no_mangle)]
pub extern "system" fn BCryptCloseAlgorithmProvider(h: usize, _flags: u32) -> i32 {
    match provider(h) {
        Some(e) if e.compare_exchange(1, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok() => STATUS_SUCCESS,
        _ => STATUS_INVALID_HANDLE,
    }
}

/// BCryptGenRandom.
///
/// # Safety
/// `buffer` has `length` writable bytes (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenRandom(h: usize, buffer: *mut u8, length: u32, flags: u32) -> i32 {
    if flags & BCRYPT_USE_SYSTEM_PREFERRED_RNG != 0 {
        if h != 0 {
            return STATUS_INVALID_PARAMETER;
        }
    } else if h != BCRYPT_RNG_ALG_HANDLE && provider(h).is_none() {
        return STATUS_INVALID_HANDLE;
    }
    if buffer.is_null() || flags & !(BCRYPT_USE_SYSTEM_PREFERRED_RNG | BCRYPT_RNG_USE_ENTROPY_IN_BUFFER) != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's buffer.
    opos_dllrt::gen_random(unsafe { core::slice::from_raw_parts_mut(buffer, length as usize) });
    STATUS_SUCCESS
}
