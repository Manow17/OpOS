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

use crate::format::valid;
use crate::locale::{self, Conv, LocaleT};
use crate::misc::invalid;
use crate::state::{EILSEQ, EINVAL, ERANGE, set_errno};
use crate::stdio::{self, File};
use crate::widestream::to_stream_wide;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use opos_rtl::fmt::{self, Error, Options, Sink, Unit, VaList};

/// Collects output for a stream.
pub(crate) struct StreamSink<'a> {
    f: &'a mut File,
    buf: [u8; 512],
    n: usize,
    /// Every write so far succeeded.
    pub(crate) ok: bool,
}

impl<'a> StreamSink<'a> {
    pub(crate) fn new(f: &'a mut File) -> StreamSink<'a> {
        StreamSink { f, buf: [0; 512], n: 0, ok: true }
    }

    pub(crate) fn flush(&mut self) {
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

/// Writes up to `cap` units at `buf` and counts them all.
struct BufSink<C> {
    buf: *mut C,
    cap: usize,
    total: usize,
}

impl<C: Unit> Sink<C> for BufSink<C> {
    fn write(&mut self, units: &[C]) -> bool {
        let k = units.len().min(self.cap.saturating_sub(self.total));
        if k > 0 {
            // SAFETY: the caller's buffer has `cap` units.
            unsafe { core::ptr::copy_nonoverlapping(units.as_ptr(), self.buf.add(self.total), k) };
        }
        self.total += units.len();
        true
    }
}

/// Whether the program let the UCRT's functions take `%n`.
static COUNT_OUTPUT: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub extern "C" fn _get_printf_count_output() -> i32 {
    i32::from(COUNT_OUTPUT.load(Relaxed))
}

/// Allows `%n` (which both runtimes refuse otherwise); returns whether it
/// was allowed before.
#[unsafe(no_mangle)]
pub extern "C" fn _set_printf_count_output(value: i32) -> i32 {
    i32::from(COUNT_OUTPUT.swap(value != 0, Relaxed))
}

/// `opt` with what the program chose: the decimal point of locale `l`
/// (null: the current one) and whether `%n` is allowed.
pub(crate) fn with_locale(opt: &Options, l: *const LocaleT) -> (Options, &'static locale::Locale) {
    let loc = locale::of(l);
    (Options { decimal_point: loc.decimal_point, allow_count: COUNT_OUTPUT.load(Relaxed), ..*opt }, loc)
}

/// The C result of a formatting call: the count, or -1 with errno.
pub(crate) fn outcome(r: Result<usize, Error>) -> Result<usize, i32> {
    match r {
        Ok(n) => Ok(n),
        Err(Error::Encoding) => {
            set_errno(EILSEQ);
            Err(-1)
        }
        Err(Error::CountDisabled) => {
            invalid(EINVAL);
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
pub(crate) fn ucrt_refuses(f: &mut File, opt: &Options) -> Option<i32> {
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
        invalid(EINVAL);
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
            let mut sink = StreamSink::new(f);
            let r = fmt::format(&mut sink, format, &mut VaList(va), opt, &Conv(loc));
            sink.flush();
            let r = if r.is_ok() && !sink.ok { Err(Error::Output) } else { r };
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

/// Formats into the `cap` units at `buf`, without a terminator: the result
/// and how many units there were (for a call that failed, those before the
/// failure).
///
/// # Safety
/// `buf` has `cap` writable units; `format` and `va` are valid.
unsafe fn fill<C: Unit>(buf: *mut C, cap: usize, format: *const C, va: *const u64, opt: &Options, l: *const LocaleT) -> (Result<usize, Error>, usize) {
    let (opt, loc) = with_locale(opt, l);
    let mut sink = BufSink { buf, cap, total: 0 };
    // SAFETY: the caller's contract.
    let r = unsafe { fmt::format(&mut sink, format, &mut VaList(va), &opt, &Conv(loc)) };
    (r, sink.total)
}

/// Formats into `buf` (`count` units); a null buffer only counts.
///
/// A call that fails in the middle leaves the text before the failure and
/// its terminator, except that C99's `snprintf` empties the buffer (its
/// first unit; the others stay written). msvcrt sets ERANGE whenever there
/// is no room for the terminator, even when it returns the count.
///
/// # Safety
/// `buf` has `count` writable units; `format` and `va` are valid.
pub unsafe fn to_buffer<C: Unit>(buf: *mut C, count: usize, format: *const C, va: *const u64, opt: &Options, mode: Overflow, l: *const LocaleT) -> i32 {
    if format.is_null() || (buf.is_null() && count != 0) {
        invalid(EINVAL);
        return -1;
    }
    let no_room = || {
        if opt.msvcrt && !buf.is_null() {
            set_errno(ERANGE);
        }
    };
    if count == 0 && !buf.is_null() && mode != Overflow::Standard {
        no_room();
        return -1;
    }
    // SAFETY: the caller's contract.
    let (r, n) = unsafe { fill(buf, count, format, va, opt, l) };
    let end = |i: usize| {
        if i < count {
            // SAFETY: inside the buffer.
            unsafe { *buf.add(i) = C::from_u8(0) };
        }
    };
    let failed = r.is_err();
    let result = outcome(r).map_or(-1, |n| n as i32);
    let cut = n >= count && !buf.is_null();
    if cut {
        no_room();
    }
    match mode {
        Overflow::Standard if failed => end(0),
        Overflow::Standard if cut => end(count.wrapping_sub(1)),
        Overflow::Truncate if cut => {
            end(count - 1);
            return -2;
        }
        Overflow::Legacy if n > count && cut => return -1,
        _ => end(n),
    }
    result
}

/// The UCRT's option bits for a buffer that is too small.
pub(crate) fn ucrt_mode(options: u64) -> Overflow {
    if options & 1 != 0 {
        Overflow::Legacy
    } else if options & 2 != 0 {
        Overflow::Standard
    } else {
        Overflow::Truncate
    }
}

// --------------------------------------------------------------- msvcrt ----

pub(crate) const MS: Options = Options::MSVCRT;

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
    unsafe { to_buffer_s(buf, size, Wanted::AtMost(max), format, va, &MS, core::ptr::null()) }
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

/// The `_s` forms on streams: a format that is not valid is an invalid
/// parameter.
///
/// # Safety
/// `format` is null or NUL-terminated.
unsafe fn accepted<C: Unit>(format: *const C) -> bool {
    // SAFETY: the caller's format; a null one is refused later.
    let ok = format.is_null() || unsafe { valid(format) };
    if !ok {
        invalid(EINVAL);
    }
    ok
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfprintf_s(options: u64, f: *mut File, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's stream, format and arguments.
    unsafe { if accepted(format) { __stdio_common_vfprintf(options, f, format, locale, va) } else { -1 } }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfwprintf_s(options: u64, f: *mut File, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { if accepted(format) { __stdio_common_vfwprintf(options, f, format, locale, va) } else { -1 } }
}

/// How much of its output a call of the `_s` forms wants.
#[derive(Clone, Copy, PartialEq)]
enum Wanted {
    /// All of it (`sprintf_s`).
    All,
    /// At most so many units (`_snprintf_s`); `usize::MAX` is _TRUNCATE.
    AtMost(usize),
}

/// The `_s` forms: a format that is not valid (EINVAL) or output that does
/// not fit (ERANGE) is an invalid parameter and empties the buffer. Output
/// cut on purpose (_TRUNCATE or a count the buffer holds) stays and returns
/// -1; msvcrt.dll then sets ERANGE, the UCRT leaves errno alone.
///
/// A call that fails in the middle empties the buffer, unless its output
/// was already cut. Both runtimes also put a terminator at the end of the
/// room, however short the output: msvcrt always, the UCRT when a count
/// covers the whole buffer.
///
/// # Safety
/// As [`to_buffer`].
unsafe fn to_buffer_s<C: Unit>(buf: *mut C, size: usize, wanted: Wanted, format: *const C, va: *const u64, opt: &Options, l: *const LocaleT) -> i32 {
    if format.is_null() || buf.is_null() || size == 0 {
        if !format.is_null() && buf.is_null() && size == 0 && wanted == Wanted::AtMost(0) {
            return 0;
        }
        invalid(EINVAL);
        return -1;
    }
    let max = match wanted {
        Wanted::All => size,
        Wanted::AtMost(n) => n,
    };
    // The units there is room for, the terminator's included (1..=size).
    let room = if max < size { max + 1 } else { size };
    let end = |i: usize| {
        if i < room {
            // SAFETY: inside the buffer.
            unsafe { *buf.add(i) = C::from_u8(0) };
        }
    };
    let refuse = |e: i32| {
        end(0);
        invalid(e);
        -1
    };
    // SAFETY: the caller's format.
    if !unsafe { valid(format) } {
        return refuse(EINVAL);
    }
    // SAFETY: the caller's contract (room <= size).
    let (r, n) = unsafe { fill(buf, room, format, va, opt, l) };
    let failed = r.is_err();
    let result = outcome(r).map_or(-1, |n| n as i32);
    // msvcrt does not count the terminator of a call that failed.
    let cut = if failed && opt.msvcrt { n > room } else { n >= room };
    if cut || opt.msvcrt || (wanted != Wanted::All && max >= size) {
        end(room - 1);
    }
    if !cut {
        if !(failed && opt.msvcrt) {
            end(n);
        }
        if failed {
            end(0);
        }
        return result;
    }
    if max != usize::MAX && max >= size {
        return refuse(ERANGE);
    }
    if opt.msvcrt && !failed {
        set_errno(ERANGE);
    }
    -1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsprintf_s(options: u64, buf: *mut u8, size: usize, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe { to_buffer_s(buf, size, Wanted::All, format, va, &Options::ucrt(options), locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsnprintf_s(options: u64, buf: *mut u8, size: usize, max: usize, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer_s(buf, size, Wanted::AtMost(max), format, va, &Options::ucrt(options), locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vswprintf_s(options: u64, buf: *mut u16, size: usize, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer_s(buf, size, Wanted::All, format, va, &Options::ucrt(options), locale) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsnwprintf_s(options: u64, buf: *mut u16, size: usize, max: usize, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { to_buffer_s(buf, size, Wanted::AtMost(max), format, va, &Options::ucrt(options), locale) }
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
