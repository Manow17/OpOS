//! The `printf` family on streams and buffers, over
//! [`opos_rtl::fmt::format`].
//!
//! msvcrt's functions (`vfprintf`, `vsprintf`, `_vsnprintf` ...) always
//! format the msvcrt way; their variadic forms are assembly trampolines in
//! `msvcrt.dll` that call these with a pointer to the arguments. UCRT
//! programs call `__stdio_common_v*` with option bits (see
//! [`opos_rtl::fmt::Options::ucrt`]); bit 0x1 asks for the legacy
//! `_snprintf` result and termination, 0x2 for C99 `snprintf`'s.
//!
//! Output to a stream is collected in a small buffer and handed to the
//! stream in pieces, so one call to an unbuffered console is normally one
//! write, as with the Microsoft runtimes' temporary stream buffering.

use crate::locale::{self, Conv, LocaleT};
use crate::state::{EILSEQ, EINVAL, ERANGE, set_errno};
use crate::stdio::{self, File};
use opos_rtl::fmt::{self, Error, Options, Sink, Unit, VaList};

/// Collects output for a stream.
struct StreamSink<'a> {
    f: &'a mut File,
    buf: [u8; 512],
    n: usize,
    ok: bool,
}

impl StreamSink<'_> {
    fn flush(&mut self) {
        if self.n > 0 && self.ok {
            self.ok = stdio::write(self.f, &self.buf[..self.n]) == self.n;
        }
        self.n = 0;
    }
}

impl Sink<u8> for StreamSink<'_> {
    fn write(&mut self, units: &[u8]) -> bool {
        for &b in units {
            if self.n == self.buf.len() {
                self.flush();
            }
            self.buf[self.n] = b;
            self.n += 1;
        }
        self.ok
    }
}

/// Wide output to a stream: each unit as its byte in the locale's code
/// page (in the C locale units above 255 have none: EILSEQ).
struct WideStreamSink<'a> {
    inner: StreamSink<'a>,
    bad: bool,
    loc: &'a locale::Locale,
}

impl Sink<u16> for WideStreamSink<'_> {
    fn write(&mut self, units: &[u16]) -> bool {
        for &w in units {
            let Some(b) = self.loc.wide_to_mb(w) else {
                self.bad = true;
                return false;
            };
            if !self.inner.write(&[b]) {
                return false;
            }
        }
        true
    }
}

/// Writes up to `cap` units at `buf` and counts the rest.
struct BufSink<C> {
    buf: *mut C,
    cap: usize,
    n: usize,
}

impl<C: Unit> Sink<C> for BufSink<C> {
    fn write(&mut self, units: &[C]) -> bool {
        let k = units.len().min(self.cap.saturating_sub(self.n));
        if k > 0 {
            // SAFETY: the caller's buffer has `cap` units.
            unsafe { core::ptr::copy_nonoverlapping(units.as_ptr(), self.buf.add(self.n), k) };
            self.n += k;
        }
        true
    }
}

/// `opt` with the decimal point of locale `l` (null: the current one).
fn with_locale(opt: &Options, l: *const LocaleT) -> (Options, &'static locale::Locale) {
    let loc = locale::of(l);
    (Options { decimal_point: loc.decimal_point, ..*opt }, loc)
}

/// The C result of a formatting call: the count, or -1 with errno.
fn outcome(r: Result<usize, Error>) -> Result<usize, i32> {
    match r {
        Ok(n) => Ok(n),
        Err(Error::Encoding) => {
            set_errno(EILSEQ);
            Err(-1)
        }
        Err(Error::CountDisabled) => {
            crate::misc::_invalid_parameter_noinfo();
            set_errno(EINVAL);
            Err(-1)
        }
        Err(Error::Output) => Err(-1),
        Err(Error::Overflow) => {
            set_errno(ERANGE);
            Err(-1)
        }
    }
}

/// The UCRT's formatted output to a stream it cannot write (measured): a
/// closed one is a bad parameter (EBADF, then the invalid-parameter
/// handler, which by default ends the process); one opened for reading
/// fails with its error flag set and errno left alone. msvcrt formats and
/// lets each write fail.
fn ucrt_refuses(f: &mut File, opt: &Options) -> Option<i32> {
    if opt.msvcrt {
        return None;
    }
    match stdio::ucrt_cannot_write(f)? {
        true => {
            set_errno(crate::state::EBADF);
            crate::misc::_invalid_parameter_noinfo();
        }
        false => stdio::set_error(f),
    }
    Some(-1)
}

/// Formats to stream `f`.
///
/// # Safety
/// `f` is null or a stream; `format` and `va` are a valid format and
/// argument list.
pub unsafe fn to_stream(f: *mut File, format: *const u8, va: *const u64, opt: &Options, l: *const LocaleT) -> i32 {
    if f.is_null() || format.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    let (opt, loc) = with_locale(opt, l);
    let opt = &opt;
    // SAFETY: the caller's contract.
    unsafe {
        stdio::with(f, -1, |f| {
            if let Some(r) = ucrt_refuses(f, opt) {
                return r;
            }
            let mut sink = StreamSink { f, buf: [0; 512], n: 0, ok: true };
            let r = fmt::format(&mut sink, format, &mut VaList(va), opt, &Conv(loc));
            sink.flush();
            let r = if r.is_ok() && !sink.ok { Err(Error::Output) } else { r };
            outcome(r).map_or_else(|e| e, |n| n as i32)
        })
    }
}

/// Formats wide text to stream `f`.
///
/// # Safety
/// As [`to_stream`].
pub unsafe fn to_stream_wide(f: *mut File, format: *const u16, va: *const u64, opt: &Options, l: *const LocaleT) -> i32 {
    if f.is_null() || format.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    let (opt, loc) = with_locale(opt, l);
    let opt = &opt;
    // SAFETY: the caller's contract.
    unsafe {
        stdio::with(f, -1, |f| {
            if let Some(r) = ucrt_refuses(f, opt) {
                return r;
            }
            let mut sink = WideStreamSink { inner: StreamSink { f, buf: [0; 512], n: 0, ok: true }, bad: false, loc };
            let r = fmt::format(&mut sink, format, &mut VaList(va), opt, &Conv(loc));
            sink.inner.flush();
            let r = match r {
                _ if sink.bad => Err(Error::Encoding),
                Ok(_) if !sink.inner.ok => Err(Error::Output),
                r => r,
            };
            outcome(r).map_or_else(|e| e, |n| n as i32)
        })
    }
}

/// How a bounded buffer call ends when the output does not fit.
#[derive(Clone, Copy, PartialEq)]
pub enum Overflow {
    /// msvcrt's `_snprintf` (UCRT option 0x1): no terminator when the
    /// output fills the buffer exactly; -1 when it is longer.
    Legacy,
    /// C99 `snprintf` (UCRT option 0x2): cut and terminated; the full
    /// length is returned.
    Standard,
    /// UCRT with neither option: cut and terminated; -2.
    Truncate,
}

/// Formats into `buf` (`count` units); `count` 0 with a null buffer only
/// counts.
///
/// # Safety
/// `buf` has `count` writable units; `format` and `va` are valid.
pub unsafe fn to_buffer<C: Unit>(buf: *mut C, count: usize, format: *const C, va: *const u64, opt: &Options, mode: Overflow, l: *const LocaleT) -> i32 {
    if format.is_null() || (buf.is_null() && count != 0) {
        set_errno(EINVAL);
        return -1;
    }
    let (opt, loc) = with_locale(opt, l);
    let mut sink = BufSink { buf, cap: if buf.is_null() { 0 } else { count }, n: 0 };
    // SAFETY: the caller's contract.
    let r = unsafe { fmt::format(&mut sink, format, &mut VaList(va), &opt, &Conv(loc)) };
    let total = match outcome(r) {
        Ok(n) => n,
        Err(e) => {
            if !buf.is_null() && count > 0 {
                // SAFETY: inside the buffer.
                unsafe { *buf = C::from_u8(0) };
            }
            return e;
        }
    };
    if buf.is_null() {
        return total as i32;
    }
    if count == 0 {
        if mode == Overflow::Standard {
            return total as i32;
        }
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY (all writes below): indices below `count`.
    unsafe {
        if total < count {
            *buf.add(total) = C::from_u8(0);
            return total as i32;
        }
        match mode {
            Overflow::Legacy => {
                if total == count {
                    total as i32
                } else {
                    -1
                }
            }
            Overflow::Standard => {
                *buf.add(count - 1) = C::from_u8(0);
                total as i32
            }
            Overflow::Truncate => {
                *buf.add(count - 1) = C::from_u8(0);
                -2
            }
        }
    }
}

fn ucrt_mode(options: u64) -> Overflow {
    if options & 1 != 0 {
        Overflow::Legacy
    } else if options & 2 != 0 {
        Overflow::Standard
    } else {
        Overflow::Truncate
    }
}

// --------------------------------------------------------------- msvcrt ----

const MS: Options = Options::MSVCRT;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vfprintf(f: *mut File, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: the caller's stream, format and arguments.
    unsafe { to_stream(f, format, va, &MS, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vprintf(format: *const u8, va: *const u64) -> i32 {
    // SAFETY: as above, on stdout.
    unsafe { to_stream(stdio::stream(1), format, va, &MS, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vfwprintf(f: *mut File, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_stream_wide(f, format, va, &MS, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vwprintf(format: *const u16, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_stream_wide(stdio::stream(1), format, va, &MS, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vsprintf(buf: *mut u8, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: the caller's (unbounded) buffer.
    unsafe { to_buffer(buf, i32::MAX as usize, format, va, &MS, Overflow::Legacy, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsnprintf(buf: *mut u8, count: usize, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `count` bytes.
    unsafe { to_buffer(buf, count, format, va, &MS, Overflow::Legacy, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsnwprintf(buf: *mut u16, count: usize, format: *const u16, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer(buf, count, format, va, &MS, Overflow::Legacy, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vscprintf(format: *const u8, va: *const u64) -> i32 {
    // SAFETY: counting only.
    unsafe { to_buffer(core::ptr::null_mut(), 0, format, va, &MS, Overflow::Legacy, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vscwprintf(format: *const u16, va: *const u64) -> i32 {
    // SAFETY: counting only.
    unsafe { to_buffer(core::ptr::null_mut(), 0, format, va, &MS, Overflow::Legacy, core::ptr::null()) }
}

/// msvcrt's `_vsnprintf_s` (UCRT programs reach the same through
/// `__stdio_common_vsnprintf_s`; `_snprintf_s` is msvcrt.dll's variadic
/// trampoline).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsnprintf_s(buf: *mut u8, size: usize, max: usize, format: *const u8, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe { to_buffer_s(buf, size, max, format, va, &MS, Some(ERANGE), core::ptr::null()) }
}

const WEOF: u16 = 0xFFFF;

/// Wide characters to a stream: through the stream's conversion, as
/// `fwprintf` does (a narrow stream in the C locale takes 0..=255 only;
/// anything else fails with EILSEQ).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputwc(c: u16, f: *mut File) -> u16 {
    let format = [u16::from(b'%'), u16::from(b'c'), 0];
    let va = [u64::from(c)];
    // SAFETY: a valid format and argument; the caller's stream.
    if unsafe { to_stream_wide(f, format.as_ptr(), va.as_ptr(), &MS, core::ptr::null()) } < 0 { WEOF } else { c }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putwc(c: u16, f: *mut File) -> u16 {
    // SAFETY: forwarded.
    unsafe { fputwc(c, f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putwchar(c: u16) -> u16 {
    // SAFETY: standard output.
    unsafe { fputwc(c, stdio::stream(1)) }
}

/// 0 on success, WEOF on failure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputws(s: *const u16, f: *mut File) -> i32 {
    if s.is_null() {
        set_errno(EINVAL);
        return i32::from(WEOF);
    }
    let format = [u16::from(b'%'), u16::from(b's'), 0];
    let va = [s as u64];
    // SAFETY: a valid format and argument; the caller's stream.
    if unsafe { to_stream_wide(f, format.as_ptr(), va.as_ptr(), &MS, core::ptr::null()) } < 0 { i32::from(WEOF) } else { 0 }
}

// ----------------------------------------------------------------- UCRT ----

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfprintf(options: u64, f: *mut File, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's stream, format and arguments.
    unsafe { to_stream(f, format, va, &Options::ucrt(options), locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfwprintf(options: u64, f: *mut File, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_stream_wide(f, format, va, &Options::ucrt(options), locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsprintf(options: u64, buf: *mut u8, count: usize, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `count` bytes.
    unsafe { to_buffer(buf, count, format, va, &Options::ucrt(options), ucrt_mode(options), locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vswprintf(options: u64, buf: *mut u16, count: usize, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer(buf, count, format, va, &Options::ucrt(options), ucrt_mode(options), locale) }
}

/// The `_s` forms: output that does not fit is an error (ERANGE) that
/// empties the buffer.
///
/// # Safety
/// As [`to_buffer`].
/// `cut_errno`: what errno becomes when the output is cut (_TRUNCATE or a
/// count the buffer holds): msvcrt.dll sets ERANGE, the UCRT leaves it.
unsafe fn to_buffer_s<C: Unit>(buf: *mut C, size: usize, max: usize, format: *const C, va: *const u64, opt: &Options, cut_errno: Option<i32>, l: *const LocaleT) -> i32 {
    if buf.is_null() || size == 0 || format.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    let limit = max.min(size - 1);
    // At most `limit` units and the terminator: longer output is cut and
    // terminated at `limit`.
    // SAFETY: the caller's contract (limit + 1 <= size).
    let r = unsafe { to_buffer(buf, limit + 1, format, va, opt, Overflow::Standard, l) };
    if r < 0 {
        return -1;
    }
    if r as usize <= limit {
        return r;
    }
    if max == usize::MAX || max < size {
        // _TRUNCATE, or a count limit the buffer can hold: the cut output
        // stays (errno as checked on Windows).
        if let Some(e) = cut_errno {
            set_errno(e);
        }
        return -1;
    }
    // SAFETY: inside the buffer.
    unsafe { *buf = C::from_u8(0) };
    set_errno(ERANGE);
    -1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsprintf_s(options: u64, buf: *mut u8, size: usize, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe { to_buffer_s(buf, size, size, format, va, &Options::ucrt(options), None, locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsnprintf_s(options: u64, buf: *mut u8, size: usize, max: usize, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer_s(buf, size, max, format, va, &Options::ucrt(options), None, locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vswprintf_s(options: u64, buf: *mut u16, size: usize, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer_s(buf, size, size, format, va, &Options::ucrt(options), None, locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsnwprintf_s(options: u64, buf: *mut u16, size: usize, max: usize, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer_s(buf, size, max, format, va, &Options::ucrt(options), None, locale) }
}

// ------------------------------------------------------ msvcrt's _l forms ----
//
// The variadic ones are trampolines in msvcrt.dll.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vprintf_l(format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's format and arguments.
    unsafe { to_stream(stdio::stream(1), format, va, &MS, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vfprintf_l(f: *mut File, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's stream, format and arguments.
    unsafe { to_stream(f, format, va, &MS, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vwprintf_l(format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_stream_wide(stdio::stream(1), format, va, &MS, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vfwprintf_l(f: *mut File, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_stream_wide(f, format, va, &MS, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsprintf_l(buf: *mut u8, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's (unbounded) buffer.
    unsafe { to_buffer(buf, i32::MAX as usize, format, va, &MS, Overflow::Legacy, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsnprintf_l(buf: *mut u8, count: usize, format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `count` bytes.
    unsafe { to_buffer(buf, count, format, va, &MS, Overflow::Legacy, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vsnwprintf_l(buf: *mut u16, count: usize, format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer(buf, count, format, va, &MS, Overflow::Legacy, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vscprintf_l(format: *const u8, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: counting only.
    unsafe { to_buffer(core::ptr::null_mut(), 0, format, va, &MS, Overflow::Legacy, l) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _vscwprintf_l(format: *const u16, l: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: counting only.
    unsafe { to_buffer(core::ptr::null_mut(), 0, format, va, &MS, Overflow::Legacy, l) }
}
