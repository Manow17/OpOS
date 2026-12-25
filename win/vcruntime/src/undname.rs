//! `__unDName`: the readable form of a decorated name.
//!
//! Types are understood (what `type_info` holds; see [`opos_rtl::undname`]).
//! The names of functions and variables are not: they come back as they
//! are, as Windows gives back any name that it cannot read.

use alloc::vec::Vec;
use core::ffi::c_void;

/// `UNDNAME_TYPE_ONLY`: the name is a type's.
const TYPE_ONLY: u32 = 0x2000;

type Allocate = unsafe extern "C" fn(usize) -> *mut c_void;

/// Writes the readable form of `name` to `out`, cut to `size` bytes with
/// its terminator, or to a block from `allocate` if `out` is null.
///
/// # Safety
/// `out` is null or has room for `size` bytes; `name` is null or a
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __unDName(out: *mut u8, name: *const u8, size: i32, allocate: Option<Allocate>, _free: usize, flags: u32) -> *mut u8 {
    if name.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's string.
    let decorated = unsafe { core::slice::from_raw_parts(name, crate::c_strlen(name)) };
    let readable = if flags & TYPE_ONLY != 0 { opos_rtl::undname::type_name(decorated) } else { None };
    let text: Vec<u8> = readable.unwrap_or_else(|| decorated.to_vec());
    let (out, n) = if out.is_null() {
        let Some(allocate) = allocate else {
            return core::ptr::null_mut();
        };
        // SAFETY: the program's allocation function.
        (unsafe { allocate(text.len() + 1) }.cast::<u8>(), text.len())
    } else {
        let Some(room) = usize::try_from(size).ok().and_then(|n| n.checked_sub(1)) else {
            return core::ptr::null_mut();
        };
        (out, text.len().min(room))
    };
    if !out.is_null() {
        // SAFETY: `n` bytes and the terminator fit.
        unsafe {
            core::ptr::copy_nonoverlapping(text.as_ptr(), out, n);
            *out.add(n) = 0;
        }
    }
    out
}

/// [`__unDName`] with a function that would name template parameters
/// (never called).
///
/// # Safety
/// As for [`__unDName`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __unDNameEx(out: *mut u8, name: *const u8, size: i32, allocate: Option<Allocate>, free: usize, _parameter: usize, flags: u32) -> *mut u8 {
    // SAFETY: the caller's contract.
    unsafe { __unDName(out, name, size, allocate, free, flags) }
}
