//! What the C++ standard library DLL (msvcp140.dll, which programs ship)
//! imports of the C runtime and this one did not have yet, so that it
//! loads: the small functions are real, the ones that need support the C
//! runtime has not got (wide-character stream input, wide file names,
//! locale time names) fail the way the UCRT fails an unsupported request
//! (an error result and `errno` ENOSYS).

use crate::math;
use opos_rtl::math as rm;
use crate::state::{EINVAL, ERANGE, set_errno};
use crate::stdio::{self, File};
use core::ffi::c_char;

/// ENOSYS.
const ENOSYS: i32 = 40;
/// WEOF.
const WEOF: u32 = 0xFFFF;

/// `__strncnt`: the length of `s`, at most `n`.
///
/// # Safety
/// `s` is readable up to its NUL or `n` characters.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __strncnt(s: *const u8, n: usize) -> usize {
    let mut i = 0;
    // SAFETY: the caller's contract.
    while i < n && unsafe { *s.add(i) } != 0 {
        i += 1;
    }
    i
}

/// `wcscpy_s`.
///
/// # Safety
/// `dst` has `n` characters of room; `src` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcscpy_s(dst: *mut u16, n: usize, src: *const u16) -> i32 {
    if dst.is_null() || n == 0 {
        set_errno(EINVAL);
        return EINVAL;
    }
    if src.is_null() {
        // SAFETY: `n` is at least 1.
        unsafe { *dst = 0 };
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the caller's contract; the copy stays inside `n`.
    unsafe {
        let mut len = 0;
        while *src.add(len) != 0 {
            len += 1;
        }
        if len >= n {
            *dst = 0;
            set_errno(ERANGE);
            return ERANGE;
        }
        core::ptr::copy_nonoverlapping(src, dst, len + 1);
    }
    0
}

/// `___lc_locale_name_func`: the names of the locale's categories (six
/// wide strings); all "C".
#[unsafe(no_mangle)]
pub extern "C" fn ___lc_locale_name_func() -> *const *const u16 {
    static NAMES: Names = Names([&[b'C' as u16, 0] as *const [u16; 2] as *const u16; 6]);
    NAMES.0.as_ptr()
}

struct Names([*const u16; 6]);
// SAFETY: the pointers are to constant data.
unsafe impl Sync for Names {}

/// `_lock_locales` and `_unlock_locales`: the locale is never changed
/// while threads run here, so there is nothing to hold.
#[unsafe(no_mangle)]
pub extern "C" fn _lock_locales() {}

/// See [`_lock_locales`].
#[unsafe(no_mangle)]
pub extern "C" fn _unlock_locales() {}

/// `_fsopen`: `fopen` (no sharing modes here).
///
/// # Safety
/// As for `fopen`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fsopen(name: *const c_char, mode: *const c_char, _share: i32) -> *mut File {
    // SAFETY: the caller's contract.
    unsafe { stdio::fopen(name, mode) }
}

/// `_wfsopen`: `_wfopen`.
///
/// # Safety
/// As for `_wfopen`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wfsopen(name: *const u16, mode: *const u16, _share: i32) -> *mut File {
    // SAFETY: the caller's contract.
    unsafe { stdio::_wfopen(name, mode) }
}

/// `fgetwc` on a narrow stream in the C locale: each byte is the
/// character of the same value.
///
/// # Safety
/// `file` is null or a stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetwc(file: *mut File) -> u32 {
    // SAFETY: the caller's stream.
    unsafe { stdio::with(file, WEOF, |f| { let c = stdio::getc(f); if c == stdio::EOF { WEOF } else { c as u32 } }) }
}

/// `ungetwc`: a character with a byte of its own goes back as that byte.
///
/// # Safety
/// `file` is null or a stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ungetwc(c: u32, file: *mut File) -> u32 {
    if c > 0xFF {
        return WEOF;
    }
    // SAFETY: the caller's stream.
    unsafe { stdio::with(file, WEOF, |f| if stdio::ungetc(c as i32, f) == stdio::EOF { WEOF } else { c }) }
}

/// The cells `_get_stream_buffer_pointers` hands out.
static mut STREAM_CELLS: [usize; 3] = [0; 3];

/// `_get_stream_buffer_pointers`: the C++ library's file buffers (the
/// `cin`, `cout` and `cerr` ones it makes when it starts) keep the addresses
/// of a stream's buffer pointers to read and write the stream's buffer
/// directly. A stream here has no such pointers, so they get three cells of
/// no meaning (and so iostreams do not go through the C streams' buffers);
/// what the C++ library does with them when it ends is harmless.
///
/// # Safety
/// The three out pointers are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_stream_buffer_pointers(_file: *mut File, base: *mut *mut usize, ptr: *mut *mut usize, count: *mut *mut usize) -> i32 {
    // SAFETY: the caller's contract; the cells are for this only.
    unsafe {
        let cells = (&raw mut STREAM_CELLS).cast::<usize>();
        if !base.is_null() {
            *base = cells;
        }
        if !ptr.is_null() {
            *ptr = cells.add(1);
        }
        if !count.is_null() {
            *count = cells.add(2);
        }
    }
    0
}

macro_rules! unsupported {
    ($(#[$doc:meta])* $name:ident -> $ret:ty = $value:expr) => {
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> $ret {
            set_errno(ENOSYS);
            $value
        }
    };
}

unsupported!(
    /// `_wchdir`: wide file names are not supported.
    _wchdir -> i32 = -1
);
unsupported!(
    /// `_wrmdir`: see [`_wchdir`].
    _wrmdir -> i32 = -1
);
unsupported!(
    /// `_wrename`: see [`_wchdir`].
    _wrename -> i32 = -1
);
unsupported!(
    /// `_wremove`: see [`_wchdir`].
    _wremove -> i32 = -1
);
unsupported!(
    /// `_wgetcwd`: see [`_wchdir`].
    _wgetcwd -> usize = 0
);
unsupported!(
    /// `_Strftime`: locale time formats are not supported.
    _Strftime -> usize = 0
);
unsupported!(
    /// `_Wcsftime`: see [`_Strftime`].
    _Wcsftime -> usize = 0
);
unsupported!(
    /// `_Getdays`: see [`_Strftime`].
    _Getdays -> usize = 0
);
unsupported!(
    /// `_Getmonths`: see [`_Strftime`].
    _Getmonths -> usize = 0
);
unsupported!(
    /// `_Gettnames`: see [`_Strftime`].
    _Gettnames -> usize = 0
);
unsupported!(
    /// `_W_Getdays`: see [`_Strftime`].
    _W_Getdays -> usize = 0
);
unsupported!(
    /// `_W_Getmonths`: see [`_Strftime`].
    _W_Getmonths -> usize = 0
);
unsupported!(
    /// `_W_Gettnames`: see [`_Strftime`].
    _W_Gettnames -> usize = 0
);

// ------------------------------------------------------------------ math ----

/// `_dclass`: FP_NAN (2), FP_INFINITE (1), FP_ZERO (0), FP_SUBNORMAL (-2) or
/// FP_NORMAL (-1).
#[unsafe(no_mangle)]
pub extern "C" fn _dclass(x: f64) -> i16 {
    let bits = x.to_bits() & 0x7FFF_FFFF_FFFF_FFFF;
    match bits {
        0 => 0,
        b if b > 0x7FF0_0000_0000_0000 => 2,
        0x7FF0_0000_0000_0000 => 1,
        b if b < 0x0010_0000_0000_0000 => -2,
        _ => -1,
    }
}

/// `_fdclass`: [`_dclass`] for a `float`.
#[unsafe(no_mangle)]
pub extern "C" fn _fdclass(x: f32) -> i16 {
    let bits = x.to_bits() & 0x7FFF_FFFF;
    match bits {
        0 => 0,
        b if b > 0x7F80_0000 => 2,
        0x7F80_0000 => 1,
        b if b < 0x0080_0000 => -2,
        _ => -1,
    }
}

/// `_dsign`: 0x8000 for a negative number or -0, else 0.
#[unsafe(no_mangle)]
pub extern "C" fn _dsign(x: f64) -> i32 {
    if x.is_sign_negative() { 0x8000 } else { 0 }
}

/// `_fdsign`: [`_dsign`] for a `float`.
#[unsafe(no_mangle)]
pub extern "C" fn _fdsign(x: f32) -> i32 {
    if x.is_sign_negative() { 0x8000 } else { 0 }
}

/// `powf`.
#[unsafe(no_mangle)]
pub extern "C" fn powf(x: f32, y: f32) -> f32 {
    math::pow(f64::from(x), f64::from(y)) as f32
}

/// `lgamma`: the natural logarithm of the absolute value of the gamma
/// function (Lanczos' approximation; the reflection formula below 1/2).
#[unsafe(no_mangle)]
pub extern "C" fn lgamma(x: f64) -> f64 {
    const G: f64 = 7.0;
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x.is_nan() {
        return x;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    if x <= 0.0 && x == rm::floor(x) {
        return f64::INFINITY;
    }
    if x < 0.5 {
        // lgamma(x) = ln(pi / |sin(pi x)|) - lgamma(1 - x)
        let s = rm::sin(core::f64::consts::PI * x).0.abs();
        return rm::log(core::f64::consts::PI / s).0 - lgamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = C[0];
    let t = x + G + 0.5;
    for (i, c) in C.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    0.5 * rm::log(2.0 * core::f64::consts::PI).0 + (x + 0.5) * rm::log(t).0 - t + rm::log(a).0
}

/// `lgammaf`.
#[unsafe(no_mangle)]
pub extern "C" fn lgammaf(x: f32) -> f32 {
    lgamma(f64::from(x)) as f32
}

/// `lgammal` (`long double` is `double` here).
#[unsafe(no_mangle)]
pub extern "C" fn lgammal(x: f64) -> f64 {
    lgamma(x)
}

/// `wcstof`.
///
/// # Safety
/// As for `wcstod`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstof(s: *const u16, end: *mut *mut u16) -> f32 {
    // SAFETY: the caller's contract.
    unsafe { crate::convert::wcstod(s, end) as f32 }
}
