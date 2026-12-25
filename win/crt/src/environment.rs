//! The environment: `getenv`, `_putenv`, their `_s` forms, and the arrays
//! `_environ` and `_wenviron`.
//!
//! The arrays are copies of the process environment, made at start-up and
//! after each change through these functions. They leave out the
//! `=C:=C:\dir` style entries, as the Microsoft runtimes do. The strings
//! `getenv` returned stay valid: replaced arrays are never freed.
//!
//! Measured on Windows: names are compared without case, a variable that is
//! not there is no error for `getenv_s` and `_dupenv_s` (size 0), and a
//! buffer that is too small is ERANGE without `errno` or the
//! invalid-parameter handler.

use crate::misc::invalid;
use crate::startup::{leak, with_nul};
use crate::state::{self, EINVAL, ENOMEM, ERANGE};
use crate::stdio::{ENV_LOCK, LOCKS};
use crate::string::len;
use crate::sys;
use crate::text::{Text, give, required};
use alloc::vec::Vec;
use core::ptr::null_mut;

#[unsafe(no_mangle)]
pub static mut _environ: *mut *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut _wenviron: *mut *mut u16 = null_mut();

/// Fills `_environ` and `_wenviron` from the process environment (at
/// start-up, or under the environment lock).
pub(crate) fn build() {
    let mut wide: Vec<Vec<u16>> = Vec::new();
    // SAFETY: the environment block is double-NUL terminated.
    unsafe {
        let block = sys::GetEnvironmentStringsW();
        if !block.is_null() {
            let mut p = block as *const u16;
            while *p != 0 {
                let s = with_nul(p);
                if s[0] != u16::from(b'=') {
                    wide.push(s.to_vec());
                }
                p = p.add(s.len());
            }
            sys::FreeEnvironmentStringsW(block);
        }
    }
    let narrow: Vec<Vec<u8>> = wide.iter().map(|w| sys::wide_to_ansi(&w[..w.len() - 1])).collect();
    // SAFETY: start-up, or under the environment lock.
    unsafe {
        _wenviron = leak(&wide.iter().map(|s| &s[..]).collect::<Vec<_>>());
        _environ = leak(&narrow.iter().map(|s| &s[..]).collect::<Vec<_>>());
    }
}

// --------------------------------------------------------------- reading ----

/// A string unit whose environment array is known.
trait Variable: Text {
    /// `_environ` or `_wenviron`: null or a null-terminated table of
    /// NUL-terminated strings.
    fn table() -> *mut *mut Self;
}

impl Variable for u8 {
    fn table() -> *mut *mut u8 {
        // SAFETY: a plain load of the program-visible variable.
        unsafe { _environ }
    }
}

impl Variable for u16 {
    fn table() -> *mut *mut u16 {
        // SAFETY: as above.
        unsafe { _wenviron }
    }
}

/// The value of the variable `name`, or null.
///
/// # Safety
/// `name` is a NUL-terminated string.
unsafe fn value<C: Variable>(name: *const C) -> *mut C {
    LOCKS[ENV_LOCK].with(|| {
        let table = C::table();
        // SAFETY: the caller's string; the table under its lock.
        unsafe {
            let name = core::slice::from_raw_parts(name, len(name));
            if table.is_null() || name.is_empty() {
                return null_mut();
            }
            let mut i = 0;
            while !(*table.add(i)).is_null() {
                let entry = *table.add(i);
                let same = name.iter().enumerate().take_while(|&(k, c)| (*entry.add(k)).upper() == c.upper()).count();
                if same == name.len() && *entry.add(same) == C::from(b'=') {
                    return entry.add(same + 1);
                }
                i += 1;
            }
            null_mut()
        }
    })
}

/// `getenv`.
///
/// # Safety
/// `name` is null or a NUL-terminated string.
unsafe fn get<C: Variable>(name: *const C) -> *mut C {
    if name.is_null() {
        invalid(EINVAL);
        return null_mut();
    }
    // SAFETY: the caller's string.
    unsafe { value(name) }
}

/// `getenv_s`: copies the value to `buf` and stores its size with the
/// terminator (0 without the variable or a name).
///
/// # Safety
/// `needed` is null or writable, `buf` null or of `size` units, `name` null
/// or a NUL-terminated string.
unsafe fn get_s<C: Variable>(needed: *mut usize, buf: *mut C, size: usize, name: *const C) -> i32 {
    if needed.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's pointers; the value fits when it is copied.
    unsafe {
        *needed = 0;
        if buf.is_null() != (size == 0) {
            return invalid(EINVAL);
        }
        if size != 0 {
            *buf = C::NUL;
        }
        let v = if name.is_null() { null_mut() } else { value(name) };
        if v.is_null() {
            return 0;
        }
        let n = len(v) + 1;
        *needed = n;
        if size == 0 {
            return 0;
        }
        if n > size {
            return ERANGE;
        }
        core::ptr::copy_nonoverlapping(v, buf, n);
    }
    0
}

/// `_dupenv_s`: the value in a new block that the program frees (null
/// without the variable), and its size with the terminator.
///
/// # Safety
/// `out` and `size` are null or writable, `name` null or a NUL-terminated
/// string.
unsafe fn duplicate<C: Variable>(out: *mut *mut C, size: *mut usize, name: *const C) -> i32 {
    if out.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's pointers.
    unsafe {
        *out = null_mut();
        if !size.is_null() {
            *size = 0;
        }
        if name.is_null() {
            return invalid(EINVAL);
        }
        let v = value(name);
        if v.is_null() {
            return 0;
        }
        let n = len(v) + 1;
        *out = give(core::slice::from_raw_parts(v, n), 0);
        if (*out).is_null() {
            return ENOMEM;
        }
        if !size.is_null() {
            *size = n;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getenv(name: *const u8) -> *mut u8 {
    // SAFETY: the caller's string.
    unsafe { get(name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wgetenv(name: *const u16) -> *mut u16 {
    // SAFETY: as above.
    unsafe { get(name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getenv_s(needed: *mut usize, buf: *mut u8, size: usize, name: *const u8) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { get_s(needed, buf, size, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wgetenv_s(needed: *mut usize, buf: *mut u16, size: usize, name: *const u16) -> i32 {
    // SAFETY: as above.
    unsafe { get_s(needed, buf, size, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _dupenv_s(out: *mut *mut u8, size: *mut usize, name: *const u8) -> i32 {
    // SAFETY: as above.
    unsafe { duplicate(out, size, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wdupenv_s(out: *mut *mut u16, size: *mut usize, name: *const u16) -> i32 {
    // SAFETY: as above.
    unsafe { duplicate(out, size, name) }
}

// -------------------------------------------------------------- changing ----

/// Sets the variable `name` to `value` (an empty one removes it) in the
/// process and rebuilds both arrays. Both are NUL-terminated.
fn set(name: &[u16], value: &[u16]) -> Result<(), i32> {
    if name.len() <= 1 {
        return Err(state::fail(EINVAL));
    }
    LOCKS[ENV_LOCK].with(|| {
        let v = if value.len() <= 1 { core::ptr::null() } else { value.as_ptr() };
        // SAFETY: NUL-terminated strings. Removing a variable that is not
        // there is no error.
        let set = unsafe { sys::SetEnvironmentVariableW(name.as_ptr(), v) } != 0;
        if !set && !v.is_null() {
            return Err(state::fail(ENOMEM));
        }
        build();
        Ok(())
    })
}

/// `_putenv("NAME=value")`.
///
/// # Safety
/// `line` is null or a NUL-terminated string.
unsafe fn put<C: Text>(line: *const C) -> i32 {
    // SAFETY: the caller's string.
    let result = unsafe { required(line) }.and_then(|line| {
        // Without a '=' there is no name either.
        let equals = line.iter().position(|&c| c == u16::from(b'=')).unwrap_or(0);
        let name: Vec<u16> = line[..equals].iter().copied().chain([0]).collect();
        set(&name, line.get(equals + 1..).unwrap_or(&[]))
    });
    if result.is_ok() { 0 } else { -1 }
}

/// `_putenv_s`.
///
/// # Safety
/// `name` and `value` are null or NUL-terminated strings.
unsafe fn put_s<C: Text>(name: *const C, value: *const C) -> i32 {
    // SAFETY: the caller's strings.
    let result = unsafe { required(name).and_then(|name| Ok((name, required(value)?))) }.and_then(|(name, value)| set(&name, &value));
    result.err().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putenv(line: *const u8) -> i32 {
    // SAFETY: the caller's string.
    unsafe { put(line) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wputenv(line: *const u16) -> i32 {
    // SAFETY: as above.
    unsafe { put(line) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putenv_s(name: *const u8, value: *const u8) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { put_s(name, value) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wputenv_s(name: *const u16, value: *const u16) -> i32 {
    // SAFETY: as above.
    unsafe { put_s(name, value) }
}
