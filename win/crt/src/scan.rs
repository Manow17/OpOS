//! The `scanf` family on streams and strings, over
//! [`opos_rtl::scan::scan`].
//!
//! msvcrt's functions are variadic, so `msvcrt.dll` reaches the ones here
//! through assembly trampolines that pass a pointer to the arguments (as
//! for `printf`); they always scan the msvcrt way. UCRT programs call
//! `__stdio_common_v*scanf` with option bits (see
//! [`opos_rtl::scan::Options::ucrt`]). A stream is locked for the whole
//! call and gets back the one character the scan looked at and did not
//! use.

use crate::locale::{self, Conv, LocaleT};
use crate::state::{EILSEQ, EINVAL, ENOMEM, ERANGE, set_errno};
use crate::stdio::{self, EOF, File};
use opos_rtl::fmt::{Unit, VaList};
use opos_rtl::scan::{self, Error, Input, Locale, Options, Outcome, StrInput, WideSpace};

/// A narrow stream as input.
struct StreamInput<'a>(&'a mut File);

impl Input for StreamInput<'_> {
    fn get(&mut self) -> Option<u32> {
        let c = stdio::getc(self.0);
        (c != EOF).then_some(c as u32)
    }
    fn unget(&mut self, c: u32) {
        stdio::ungetc(c as i32, self.0);
    }
}

/// A stream read by the wide functions: each byte is its character in the
/// locale's code page.
struct WideStreamInput<'a>(&'a mut File, &'a locale::Locale);

impl Input for WideStreamInput<'_> {
    fn get(&mut self) -> Option<u32> {
        let c = stdio::getc(self.0);
        (c != EOF).then(|| u32::from(self.1.mb_to_wide(c as u8)))
    }
    fn unget(&mut self, c: u32) {
        if let Some(b) = self.1.wide_to_mb(c as u16) {
            stdio::ungetc(i32::from(b), self.0);
        }
    }
}

/// `opt` with the decimal point of locale `l`.
fn with_locale(opt: &Options, l: *const LocaleT) -> (Options, &'static locale::Locale) {
    let loc = locale::of(l);
    (Options { decimal_point: loc.decimal_point, ..*opt }, loc)
}

/// Sets errno as the outcome asks and returns the C result.
fn finish(o: Outcome) -> i32 {
    if o.error == Some(Error::BufferTooSmall) {
        set_errno(ENOMEM);
    } else if o.ilseq {
        set_errno(EILSEQ);
    } else if o.range {
        set_errno(ERANGE);
    }
    o.value
}

/// A null string or format: an invalid parameter (EINVAL, EOF; reported
/// as such by the UCRT, msvcrt.dll only returns).
fn invalid() -> i32 {
    if crate::state::ucrt() {
        crate::misc::_invalid_parameter_noinfo();
    }
    set_errno(EINVAL);
    EOF
}

/// Scans `len` units of `s` (fewer if a NUL comes first and `nul_ends`).
///
/// # Safety
/// `s` holds `len` units or a NUL before them; `format` and `va` are a
/// valid format and its arguments.
unsafe fn from_string<C: Unit>(s: *const C, len: usize, nul_ends: bool, format: *const C, va: *const u64, opt: &Options, l: *const LocaleT) -> i32 {
    if s.is_null() || format.is_null() {
        return invalid();
    }
    let (opt, l) = with_locale(opt, l);
    let conv = Conv(l);
    let mut inp = StrInput { p: s, len, at: 0, nul_ends };
    let wide = WideSpace { loc: &conv, msvcrt: opt.msvcrt };
    let loc: &dyn Locale = if C::WIDE { &wide } else { &conv };
    // SAFETY: the caller's contract.
    finish(unsafe { scan::scan(&mut inp, format, &mut VaList(va), &opt, loc) })
}

/// Scans stream `f`.
///
/// # Safety
/// `f` is null or a stream; `format` and `va` are valid.
unsafe fn from_stream<C: Unit>(f: *mut File, format: *const C, va: *const u64, opt: &Options, l: *const LocaleT) -> i32 {
    if f.is_null() || format.is_null() {
        return invalid();
    }
    let (opt, l) = with_locale(opt, l);
    let opt = &opt;
    let conv = Conv(l);
    // SAFETY: the caller's contract.
    unsafe {
        stdio::with(f, EOF, |f| {
            let o = if C::WIDE {
                let wide = WideSpace { loc: &conv, msvcrt: opt.msvcrt };
                scan::scan(&mut WideStreamInput(f, l), format, &mut VaList(va), opt, &wide)
            } else {
                scan::scan(&mut StreamInput(f), format, &mut VaList(va), opt, &conv)
            };
            finish(o)
        })
    }
}

// --------------------------------------------------------------- msvcrt ----
//
// The targets of msvcrt.dll's variadic trampolines (not exported: msvcrt.dll
// has no v*scanf functions).

const MS: Options = Options::MSVCRT;
const MS_S: Options = Options { secure: true, ..Options::MSVCRT };

/// # Safety
/// The caller's string, format and arguments.
pub unsafe extern "C" fn ms_sscanf(s: *const u8, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_sscanf_s(s: *const u8, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// As [`ms_sscanf`]; `s` has `count` bytes (NULs are characters here).
pub unsafe extern "C" fn ms_snscanf(s: *const u8, count: usize, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, count, false, format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snscanf_s(s: *const u8, count: usize, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, count, false, format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_swscanf(s: *const u16, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_swscanf_s(s: *const u16, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snwscanf(s: *const u16, count: usize, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, count, false, format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snwscanf_s(s: *const u16, count: usize, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_string(s, count, false, format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// The caller's stream, format and arguments.
pub unsafe extern "C" fn ms_fscanf(f: *mut File, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(f, format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fscanf_s(f: *mut File, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(f, format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fwscanf(f: *mut File, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(f, format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fwscanf_s(f: *mut File, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(f, format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// The caller's format and arguments; reads standard input.
pub unsafe extern "C" fn ms_scanf(format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(stdio::stream(0), format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_scanf_s(format: *const u8, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(stdio::stream(0), format, va, &MS_S, core::ptr::null()) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_wscanf(format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(stdio::stream(0), format, va, &MS, core::ptr::null()) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_wscanf_s(format: *const u16, va: *const u64) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_stream(stdio::stream(0), format, va, &MS_S, core::ptr::null()) }
}

// The `_l` forms take a locale before the arguments.

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_sscanf_l(s: *const u8, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS, l) }
}

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_sscanf_s_l(s: *const u8, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snscanf_l(s: *const u8, count: usize, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, count, false, format, va, &MS, l) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snscanf_s_l(s: *const u8, count: usize, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, count, false, format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_swscanf_l(s: *const u16, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS, l) }
}

/// # Safety
/// As [`ms_sscanf`].
pub unsafe extern "C" fn ms_swscanf_s_l(s: *const u16, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, usize::MAX, true, format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snwscanf_l(s: *const u16, count: usize, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, count, false, format, va, &MS, l) }
}

/// # Safety
/// As [`ms_snscanf`].
pub unsafe extern "C" fn ms_snwscanf_s_l(s: *const u16, count: usize, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_string(s, count, false, format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fscanf_l(f: *mut File, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(f, format, va, &MS, l) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fscanf_s_l(f: *mut File, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(f, format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fwscanf_l(f: *mut File, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(f, format, va, &MS, l) }
}

/// # Safety
/// As [`ms_fscanf`].
pub unsafe extern "C" fn ms_fwscanf_s_l(f: *mut File, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(f, format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_scanf_l(format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(stdio::stream(0), format, va, &MS, l) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_scanf_s_l(format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(stdio::stream(0), format, va, &MS_S, l) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_wscanf_l(format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(stdio::stream(0), format, va, &MS, l) }
}

/// # Safety
/// As [`ms_scanf`].
pub unsafe extern "C" fn ms_wscanf_s_l(format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's input, format and arguments.
    unsafe { from_stream(stdio::stream(0), format, va, &MS_S, l) }
}

// ----------------------------------------------------------------- UCRT ----

/// `count` is the input's length, or `usize::MAX` for a NUL-terminated
/// string (the input ends at a NUL either way).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsscanf(options: u64, s: *const u8, count: usize, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's string, format and arguments.
    unsafe { from_string(s, count, true, format, va, &Options::ucrt(options), l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vswscanf(options: u64, s: *const u16, count: usize, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { from_string(s, count, true, format, va, &Options::ucrt(options), l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfscanf(options: u64, f: *mut File, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's stream, format and arguments.
    unsafe { from_stream(f, format, va, &Options::ucrt(options), l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfwscanf(options: u64, f: *mut File, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { from_stream(f, format, va, &Options::ucrt(options), l) }
}
