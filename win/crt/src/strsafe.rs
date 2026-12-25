//! The `_s` string and memory functions: `strcpy_s`, `strncat_s`,
//! `strtok_s`, `memcpy_s` ... and their wide forms.
//!
//! Measured on Windows, where both runtimes give the same results: an error
//! is an invalid parameter (errno, and in the UCRT the handler) and leaves
//! an empty string. A string that does not fit is ERANGE, one without an
//! end inside its buffer EINVAL. What was copied before the error stays
//! behind the empty string's terminator, as on Windows. `strncpy_s` and
//! `strncat_s` cut the string instead when asked to (`_TRUNCATE`), which is
//! STRUNCATE but no error.

use crate::misc::invalid;
use crate::state::{self, EINVAL, ERANGE};
use crate::string::{Ch, len, map, memcpy, memmove, memset, nlen, tok};
use core::ffi::c_void;

/// `_TRUNCATE`.
pub const TRUNCATE: usize = usize::MAX;
/// What a cut string returns.
pub const STRUNCATE: i32 = 80;

/// Empties `dst` and reports `e`.
///
/// # Safety
/// `dst` is writable.
pub(crate) unsafe fn reset<C: Ch>(dst: *mut C, e: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { *dst = C::NUL };
    invalid(e)
}

/// Copies at most `count` characters of `src` and a terminator to `dst`,
/// from index `at` on.
///
/// # Safety
/// `dst` has room for `size` characters; `src` is a string or has `count`
/// characters.
unsafe fn append<C: Ch>(dst: *mut C, size: usize, at: usize, src: *const C, count: usize) -> i32 {
    for i in at..size {
        // SAFETY: i < size; `src` is read up to its end or `count`.
        unsafe {
            let c = if i - at == count { C::NUL } else { *src.add(i - at) };
            *dst.add(i) = c;
            if c == C::NUL {
                return 0;
            }
        }
    }
    if count != TRUNCATE {
        // SAFETY: the caller's buffer.
        return unsafe { reset(dst, ERANGE) };
    }
    // SAFETY: size is at least 1.
    unsafe { *dst.add(size - 1) = C::NUL };
    STRUNCATE
}

/// # Safety
/// `dst` is null or has room for `size` characters, `src` is null or a
/// string.
unsafe fn copy_s<C: Ch>(dst: *mut C, size: usize, src: *const C) -> i32 {
    if dst.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's contract.
    unsafe {
        if src.is_null() {
            return reset(dst, EINVAL);
        }
        // A string longer than the buffer never reaches this count.
        append(dst, size, 0, src, TRUNCATE - 1)
    }
}

/// # Safety
/// As for [`copy_s`].
unsafe fn cat_s<C: Ch>(dst: *mut C, size: usize, src: *const C) -> i32 {
    if dst.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let at = nlen(dst, size);
        if src.is_null() || at == size {
            return reset(dst, EINVAL);
        }
        append(dst, size, at, src, TRUNCATE - 1)
    }
}

/// # Safety
/// As for [`copy_s`]; `src` may also be `count` characters.
unsafe fn ncopy_s<C: Ch>(dst: *mut C, size: usize, src: *const C, count: usize) -> i32 {
    if count == 0 && dst.is_null() && size == 0 {
        return 0;
    }
    if dst.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's contract.
    unsafe {
        if src.is_null() && count != 0 {
            return reset(dst, EINVAL);
        }
        append(dst, size, 0, src, count)
    }
}

/// # Safety
/// As for [`ncopy_s`].
unsafe fn ncat_s<C: Ch>(dst: *mut C, size: usize, src: *const C, count: usize) -> i32 {
    if count == 0 && dst.is_null() && size == 0 {
        return 0;
    }
    if dst.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let at = nlen(dst, size);
        if (src.is_null() && count != 0) || at == size {
            return reset(dst, EINVAL);
        }
        append(dst, size, at, src, count)
    }
}

/// `_strlwr_s` and `_strupr_s`.
///
/// # Safety
/// `s` is null or has at least one character, and `size` if that is more.
unsafe fn case_s<C: Ch>(s: *mut C, size: usize, upper: bool) -> i32 {
    if s.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's contract.
    unsafe {
        if nlen(s, size) == size {
            return reset(s, EINVAL);
        }
        map(s, upper);
    }
    0
}

/// `_strset_s` and `_strnset_s`: sets the first `count` characters.
///
/// # Safety
/// `s` is null or has room for `size` characters.
unsafe fn set_s<C: Ch>(s: *mut C, size: usize, c: C, count: usize) -> i32 {
    if s.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    for i in 0..size {
        // SAFETY: i < size.
        unsafe {
            if *s.add(i) == C::NUL {
                return 0;
            }
            if i < count && i + 1 < size {
                *s.add(i) = c;
            }
        }
    }
    // SAFETY: the caller's buffer.
    unsafe { reset(s, EINVAL) }
}

/// # Safety
/// `s` is null or a string, `delimiters` too; `context` is null or the
/// place `s` left off at.
unsafe fn tok_s<C: Ch>(s: *mut C, delimiters: *const C, context: *mut *mut C) -> *mut C {
    // SAFETY: the caller's contract.
    unsafe {
        if context.is_null() || delimiters.is_null() || (s.is_null() && (*context).is_null()) {
            invalid(EINVAL);
            return core::ptr::null_mut();
        }
        tok(s, delimiters, &mut *context)
    }
}

macro_rules! functions {
    ($($char:ty, $value:ty: $copy:ident $cat:ident $ncopy:ident $ncat:ident $lower:ident $upper:ident $set:ident $nset:ident $tok:ident;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $copy(dst: *mut $char, size: usize, src: *const $char) -> i32 {
            // SAFETY: the caller's buffers.
            unsafe { copy_s(dst, size, src) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cat(dst: *mut $char, size: usize, src: *const $char) -> i32 {
            // SAFETY: the caller's buffers.
            unsafe { cat_s(dst, size, src) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncopy(dst: *mut $char, size: usize, src: *const $char, count: usize) -> i32 {
            // SAFETY: the caller's buffers.
            unsafe { ncopy_s(dst, size, src, count) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncat(dst: *mut $char, size: usize, src: *const $char, count: usize) -> i32 {
            // SAFETY: the caller's buffers.
            unsafe { ncat_s(dst, size, src, count) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $lower(s: *mut $char, size: usize) -> i32 {
            // SAFETY: the caller's buffer.
            unsafe { case_s(s, size, false) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $upper(s: *mut $char, size: usize) -> i32 {
            // SAFETY: the caller's buffer.
            unsafe { case_s(s, size, true) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $set(s: *mut $char, size: usize, c: $value) -> i32 {
            // SAFETY: the caller's buffer.
            unsafe { set_s(s, size, c as $char, usize::MAX) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $nset(s: *mut $char, size: usize, c: $value, count: usize) -> i32 {
            if s.is_null() && size == 0 && count == 0 {
                return 0;
            }
            // SAFETY: the caller's buffer.
            unsafe { set_s(s, size, c as $char, count) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $tok(s: *mut $char, delimiters: *const $char, context: *mut *mut $char) -> *mut $char {
            // SAFETY: the caller's strings.
            unsafe { tok_s(s, delimiters, context) }
        }
    )*};
}

functions! {
    u8, i32: strcpy_s strcat_s strncpy_s strncat_s _strlwr_s _strupr_s _strset_s _strnset_s strtok_s;
    u16, u16: wcscpy_s wcscat_s wcsncpy_s wcsncat_s _wcslwr_s _wcsupr_s _wcsset_s _wcsnset_s wcstok_s;
}

/// `wcstok`: the UCRT's has a place for the context (null: the thread's);
/// msvcrt's has only two parameters, and what is in the third register is
/// not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstok(s: *mut u16, delimiters: *const u16, context: *mut *mut u16) -> *mut u16 {
    let own = &raw mut state::thread().wcstok;
    let context = if state::ucrt() && !context.is_null() { context } else { own };
    // SAFETY: the caller's strings; its context or the thread's.
    unsafe { tok(s, delimiters, &mut *context) }
}

// ----------------------------------------------------------------- memory ----

/// Checks the arguments of `memcpy_s` and `memmove_s`, in bytes; the first
/// empties the buffer after an error, so that nothing old is taken for the
/// copy.
///
/// # Safety
/// `dst` is null or has room for `size` bytes.
unsafe fn checked(dst: *mut c_void, size: usize, src: *const c_void, count: usize, clear: bool) -> i32 {
    if dst.is_null() {
        return invalid(EINVAL);
    }
    if !src.is_null() && size >= count {
        return 0;
    }
    if clear {
        // SAFETY: the caller's buffer.
        unsafe { memset(dst, 0, size) };
    }
    invalid(if src.is_null() { EINVAL } else { ERANGE })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy_s(dst: *mut c_void, size: usize, src: *const c_void, count: usize) -> i32 {
    if count == 0 {
        return 0;
    }
    // SAFETY: the caller's buffers; checked first.
    unsafe {
        let e = checked(dst, size, src, count, true);
        if e == 0 {
            memcpy(dst, src, count);
        }
        e
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove_s(dst: *mut c_void, size: usize, src: *const c_void, count: usize) -> i32 {
    if count == 0 {
        return 0;
    }
    // SAFETY: as above.
    unsafe {
        let e = checked(dst, size, src, count, false);
        if e == 0 {
            memmove(dst, src, count);
        }
        e
    }
}

/// `wmemcpy_s`; a size in bytes too large for a number is more than any
/// buffer has.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemcpy_s(dst: *mut u16, size: usize, src: *const u16, count: usize) -> i32 {
    // SAFETY: the caller's buffers.
    unsafe { memcpy_s(dst.cast(), size.saturating_mul(2), src.cast(), count.saturating_mul(2)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemmove_s(dst: *mut u16, size: usize, src: *const u16, count: usize) -> i32 {
    // SAFETY: the caller's buffers.
    unsafe { memmove_s(dst.cast(), size.saturating_mul(2), src.cast(), count.saturating_mul(2)) }
}

/// Copies as much of `parts` as `buf` has room for, and a terminator.
///
/// # Safety
/// `buf` has room for `size` characters, at least one.
pub(crate) unsafe fn fill<C: Ch>(buf: *mut C, size: usize, parts: &[&[C]]) {
    let mut n = 0;
    for &c in parts.iter().copied().flatten().take(size - 1) {
        // SAFETY: n < size - 1.
        unsafe { *buf.add(n) = c };
        n += 1;
    }
    // SAFETY: n < size.
    unsafe { *buf.add(n) = C::NUL };
}

/// A string as a slice, without its terminator.
///
/// # Safety
/// `s` is a string that outlives the slice.
pub(crate) unsafe fn slice<'a, C: Ch>(s: *const C) -> &'a [C] {
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(s, len(s)) }
}
