//! The C locale, the only one OpOS's runtimes have: `setlocale` accepts
//! "C" (and the empty name, which also gives "C"), `localeconv` describes
//! it, and the code page and character size queries answer 0 (no code
//! page: bytes are themselves) and 1, as both Microsoft runtimes do in the
//! C locale.

use core::ffi::c_char;
use core::sync::atomic::{AtomicI32, Ordering};

/// `struct lconv` (UCRT's, whose narrow part is msvcrt's).
#[repr(C)]
pub struct Lconv {
    decimal_point: *const u8,
    thousands_sep: *const u8,
    grouping: *const u8,
    int_curr_symbol: *const u8,
    currency_symbol: *const u8,
    mon_decimal_point: *const u8,
    mon_thousands_sep: *const u8,
    mon_grouping: *const u8,
    positive_sign: *const u8,
    negative_sign: *const u8,
    int_frac_digits: u8,
    frac_digits: u8,
    p_cs_precedes: u8,
    p_sep_by_space: u8,
    n_cs_precedes: u8,
    n_sep_by_space: u8,
    p_sign_posn: u8,
    n_sign_posn: u8,
    w_decimal_point: *const u16,
    w_thousands_sep: *const u16,
    w_int_curr_symbol: *const u16,
    w_currency_symbol: *const u16,
    w_mon_decimal_point: *const u16,
    w_mon_thousands_sep: *const u16,
    w_positive_sign: *const u16,
    w_negative_sign: *const u16,
}

// SAFETY: read-only data.
unsafe impl Sync for Lconv {}

static WIDE_EMPTY: [u16; 1] = [0];
static WIDE_DOT: [u16; 2] = [b'.' as u16, 0];
static WIDE_C: [u16; 2] = [b'C' as u16, 0];
const E: *const u8 = b"\0".as_ptr();
const CHAR_MAX: u8 = 127;

static C_LCONV: Lconv = Lconv {
    decimal_point: b".\0".as_ptr(),
    thousands_sep: E,
    grouping: E,
    int_curr_symbol: E,
    currency_symbol: E,
    mon_decimal_point: E,
    mon_thousands_sep: E,
    mon_grouping: E,
    positive_sign: E,
    negative_sign: E,
    int_frac_digits: CHAR_MAX,
    frac_digits: CHAR_MAX,
    p_cs_precedes: CHAR_MAX,
    p_sep_by_space: CHAR_MAX,
    n_cs_precedes: CHAR_MAX,
    n_sep_by_space: CHAR_MAX,
    p_sign_posn: CHAR_MAX,
    n_sign_posn: CHAR_MAX,
    w_decimal_point: WIDE_DOT.as_ptr(),
    w_thousands_sep: WIDE_EMPTY.as_ptr(),
    w_int_curr_symbol: WIDE_EMPTY.as_ptr(),
    w_currency_symbol: WIDE_EMPTY.as_ptr(),
    w_mon_decimal_point: WIDE_EMPTY.as_ptr(),
    w_mon_thousands_sep: WIDE_EMPTY.as_ptr(),
    w_positive_sign: WIDE_EMPTY.as_ptr(),
    w_negative_sign: WIDE_EMPTY.as_ptr(),
};

#[unsafe(no_mangle)]
pub extern "C" fn localeconv() -> *const Lconv {
    &C_LCONV
}

/// Accepts only the C locale.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setlocale(category: i32, name: *const c_char) -> *const c_char {
    if !(0..=5).contains(&category) {
        crate::state::set_errno(crate::state::EINVAL);
        return core::ptr::null();
    }
    if !name.is_null() {
        // SAFETY: the caller's string.
        let n = unsafe { crate::sys::cstr(name.cast()) };
        if !(n.is_empty() || n == b"C" || n == b"POSIX") {
            return core::ptr::null();
        }
    }
    b"C\0".as_ptr().cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsetlocale(category: i32, name: *const u16) -> *const u16 {
    if !(0..=5).contains(&category) {
        crate::state::set_errno(crate::state::EINVAL);
        return core::ptr::null();
    }
    if !name.is_null() {
        // SAFETY: the caller's string.
        let (c0, c1) = unsafe { (*name, if *name == 0 { 0 } else { *name.add(1) }) };
        if !(c0 == 0 || (c0 == u16::from(b'C') && c1 == 0)) {
            return core::ptr::null();
        }
    }
    WIDE_C.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_codepage_func() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_collate_cp_func() -> u32 {
    0
}

/// The locale handles (LCIDs) per category: all 0 in the C locale.
static LC_HANDLES: [u32; 6] = [0; 6];

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_handle_func() -> *const u32 {
    LC_HANDLES.as_ptr()
}

#[unsafe(no_mangle)]
pub static __mb_cur_max: i32 = 1;

#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_func() -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_l_func(_locale: usize) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn __p___mb_cur_max() -> *const i32 {
    &__mb_cur_max
}

/// `_ENABLE_PER_THREAD_LOCALE` (1) or `_DISABLE_PER_THREAD_LOCALE` (2);
/// 2 by default. With one locale there is nothing to make per-thread.
static THREAD_LOCALE: AtomicI32 = AtomicI32::new(2);

#[unsafe(no_mangle)]
pub extern "C" fn _configthreadlocale(kind: i32) -> i32 {
    match kind {
        0 => THREAD_LOCALE.load(Ordering::Relaxed),
        1 | 2 => THREAD_LOCALE.swap(kind, Ordering::Relaxed),
        -1 => THREAD_LOCALE.swap(2, Ordering::Relaxed),
        _ => {
            crate::state::set_errno(crate::state::EINVAL);
            -1
        }
    }
}

/// A dummy locale object for the `_l` functions (the C locale).
static C_LOCALE: [usize; 2] = [0; 2];

#[unsafe(no_mangle)]
pub extern "C" fn _get_current_locale() -> *const usize {
    C_LOCALE.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _create_locale(category: i32, name: *const c_char) -> *const usize {
    // SAFETY: forwarded.
    if unsafe { setlocale(category, name) }.is_null() { core::ptr::null() } else { C_LOCALE.as_ptr() }
}

#[unsafe(no_mangle)]
pub extern "C" fn _free_locale(_locale: *const usize) {}
