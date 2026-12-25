//! `<time.h>`: the clock, the calendar and the time zone. The rules are in
//! [`opos_rtl::time`], with what was measured on Windows.
//!
//! OpOS's clock runs in UTC, so that is the zone of a program without `TZ`
//! in its environment. Until `_tzset` runs (the first `localtime`,
//! `mktime`, `strftime` ... does it) the zone's variables have the values
//! of Pacific time, as in both of Windows's runtimes; a `TZ` changed later
//! needs another `_tzset`.
//!
//! Null pointers and buffers too small are invalid parameters: errno, and
//! in the UCRT the handler. A time out of range only sets errno.
//!
//! msvcrt's names without a number (`time`, `gmtime`, `_ftime` ...) are the
//! 64-bit functions; its build.rs exports them so.

use crate::misc::invalid;
use crate::state::{self, EINVAL, ERANGE, fail, set_errno, ucrt};
use crate::string::Ch;
use crate::sys;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use opos_rtl::time::{self as rt, ASCTIME_LEN, Offsets, Tm, Zone};

// ------------------------------------------------------------- the clock ----

/// The performance counter when the runtime was loaded.
static START: AtomicI64 = AtomicI64::new(0);

/// Process attach.
pub fn init() {
    START.store(counter(), Ordering::Relaxed);
}

fn counter() -> i64 {
    let mut now = 0;
    // SAFETY: a valid out pointer.
    unsafe { sys::QueryPerformanceCounter(&mut now) };
    now
}

/// `clock`: milliseconds since the program started.
#[unsafe(no_mangle)]
pub extern "C" fn clock() -> i32 {
    let mut frequency = 0;
    // SAFETY: a valid out pointer.
    unsafe { sys::QueryPerformanceFrequency(&mut frequency) };
    let (ticks, frequency) = (counter() - START.load(Ordering::Relaxed), frequency.max(1));
    // (In two steps: the division of 128-bit numbers needs the C++ runtime.)
    i32::try_from(ticks / frequency * 1000 + ticks % frequency * 1000 / frequency).unwrap_or(-1)
}

/// Units of 100 nanoseconds since 1970.
fn now() -> i64 {
    let mut ft = 0;
    // SAFETY: a valid out pointer.
    unsafe { sys::GetSystemTimeAsFileTime(&mut ft) };
    ft as i64 - 116_444_736_000_000_000
}

fn now_seconds() -> i64 {
    now() / 10_000_000
}

/// Writes through a pointer that may be null.
///
/// # Safety
/// `out` is null or writable.
unsafe fn put<T>(out: *mut T, value: T) {
    if !out.is_null() {
        // SAFETY: the caller's contract.
        unsafe { out.write(value) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _time64(out: *mut i64) -> i64 {
    let t = now_seconds();
    // SAFETY: the caller's out pointer.
    unsafe { put(out, t) };
    t
}

/// `_time32`: -1 from 2038 on.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _time32(out: *mut i32) -> i32 {
    let t = i32::try_from(now_seconds()).unwrap_or(-1);
    // SAFETY: the caller's out pointer.
    unsafe { put(out, t) };
    t
}

#[repr(C)]
pub struct Timespec<T> {
    seconds: T,
    nanoseconds: i32,
}

/// # Safety
/// `out` is null or writable.
unsafe fn timespec<T: TryFrom<i64>>(out: *mut Timespec<T>, base: i32) -> i32 {
    if out.is_null() {
        invalid(EINVAL);
        return 0;
    }
    let now = now();
    match T::try_from(now / 10_000_000) {
        // TIME_UTC is the only base.
        Ok(seconds) if base == 1 => {
            // SAFETY: not null; the caller's contract.
            unsafe { out.write(Timespec { seconds, nanoseconds: (now % 10_000_000) as i32 * 100 }) };
            base
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _timespec64_get(out: *mut Timespec<i64>, base: i32) -> i32 {
    // SAFETY: the caller's out pointer.
    unsafe { timespec(out, base) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _timespec32_get(out: *mut Timespec<i32>, base: i32) -> i32 {
    // SAFETY: the caller's out pointer.
    unsafe { timespec(out, base) }
}

/// `struct __timeb64` and `struct __timeb32`.
#[repr(C)]
pub struct Timeb<T> {
    time: T,
    millitm: u16,
    /// Minutes west of UTC.
    timezone: i16,
    dstflag: i16,
}

/// # Safety
/// `out` is null or writable.
unsafe fn ftime<T: TryFrom<i64>>(out: *mut Timeb<T>, late: T) -> i32 {
    if out.is_null() {
        return invalid(EINVAL);
    }
    let zone = zone();
    let now = now();
    let seconds = now / 10_000_000;
    let dstflag = rt::localtime(seconds, &zone, ucrt()).map_or(0, |tm| tm.isdst as i16);
    let time = T::try_from(seconds).unwrap_or(late);
    // SAFETY: not null; the caller's contract.
    unsafe { out.write(Timeb { time, millitm: (now / 10_000 % 1000) as u16, timezone: (zone.timezone / 60) as i16, dstflag }) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ftime64_s(out: *mut Timeb<i64>) -> i32 {
    // SAFETY: the caller's out pointer.
    unsafe { ftime(out, -1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ftime64(out: *mut Timeb<i64>) {
    // SAFETY: the caller's out pointer.
    unsafe { ftime(out, -1) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ftime32_s(out: *mut Timeb<i32>) -> i32 {
    // SAFETY: the caller's out pointer.
    unsafe { ftime(out, -1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ftime32(out: *mut Timeb<i32>) {
    // SAFETY: the caller's out pointer.
    unsafe { ftime(out, -1) };
}

/// A difference of times; a time before 1970 is an error (0, EINVAL).
fn difference(end: i64, start: i64) -> f64 {
    if end < 0 || start < 0 {
        set_errno(EINVAL);
        return 0.0;
    }
    (end - start) as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn _difftime64(end: i64, start: i64) -> f64 {
    difference(end, start)
}

#[unsafe(no_mangle)]
pub extern "C" fn _difftime32(end: i32, start: i32) -> f64 {
    difference(end.into(), start.into())
}

// -------------------------------------------------------------- the zone ----

/// The room for a zone's name (its terminator included).
const NAME: usize = 64;

const fn name(s: &[u8; 3]) -> [u8; NAME] {
    let mut n = [0; NAME];
    (n[0], n[1], n[2]) = (s[0], s[1], s[2]);
    n
}

static mut STANDARD: [u8; NAME] = name(b"PST");
static mut DAYLIGHT: [u8; NAME] = name(b"PDT");

#[unsafe(no_mangle)]
pub static mut _timezone: i32 = 8 * 3600;
#[unsafe(no_mangle)]
pub static mut _daylight: i32 = 1;
#[unsafe(no_mangle)]
pub static mut _dstbias: i32 = -3600;
#[unsafe(no_mangle)]
pub static mut _tzname: [*mut u8; 2] = [(&raw mut STANDARD).cast(), (&raw mut DAYLIGHT).cast()];

static ZONE_LOCK: sys::Lock = sys::Lock::new();
static ZONE_READ: AtomicBool = AtomicBool::new(false);

/// `_tzset`: sets the zone from `TZ`, or to the clock's.
#[unsafe(no_mangle)]
pub extern "C" fn _tzset() {
    ZONE_LOCK.with(|| {
        // SAFETY: NUL-terminated strings; the value is copied at once.
        let tz = unsafe {
            let p = crate::environment::getenv(c"TZ".as_ptr().cast());
            if p.is_null() { &[][..] } else { sys::cstr(p) }
        };
        let zone = if tz.is_empty() { Zone::utc() } else { Zone::parse(tz, ucrt()) };
        // SAFETY: the zone's variables, under their lock; programs read
        // them as plain variables.
        unsafe {
            (_timezone, _daylight, _dstbias) = (zone.offsets.timezone, zone.offsets.daylight, zone.offsets.dstbias);
            for (to, from) in [(&raw mut STANDARD, &zone.names[0]), (&raw mut DAYLIGHT, &zone.names[1])] {
                let mut text = [0; NAME];
                text[..from.len()].copy_from_slice(from);
                to.write(text);
            }
        }
        ZONE_READ.store(true, Ordering::Release);
    });
}

/// The zone, read from the environment if nothing has yet.
pub fn zone() -> Offsets {
    if !ZONE_READ.load(Ordering::Acquire) {
        _tzset();
    }
    // SAFETY: plain variables programs may set too.
    unsafe { Offsets { timezone: _timezone, daylight: _daylight, dstbias: _dstbias } }
}

/// The zone's names as units of narrow or wide text.
pub(crate) fn zone_names<C: Ch>() -> [alloc::vec::Vec<u16>; 2] {
    // SAFETY: NUL-terminated names.
    unsafe {
        _tzname.map(|n| {
            if size_of::<C>() == 1 {
                sys::cstr(n).iter().map(|&b| b.into()).collect()
            } else {
                let mut wide = sys::ansi_to_wide(n);
                wide.pop();
                wide
            }
        })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __timezone() -> *mut i32 {
    &raw mut _timezone
}

#[unsafe(no_mangle)]
pub extern "C" fn __daylight() -> *mut i32 {
    &raw mut _daylight
}

#[unsafe(no_mangle)]
pub extern "C" fn __dstbias() -> *mut i32 {
    &raw mut _dstbias
}

#[unsafe(no_mangle)]
pub extern "C" fn __tzname() -> *mut *mut u8 {
    (&raw mut _tzname).cast()
}

/// # Safety
/// `out` is null or writable.
unsafe fn give(out: *mut i32, value: i32) -> i32 {
    if out.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: not null; the caller's contract.
    unsafe { *out = value };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_timezone(out: *mut i32) -> i32 {
    // SAFETY: the caller's out pointer; a plain variable.
    unsafe { give(out, _timezone) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_daylight(out: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { give(out, _daylight) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_dstbias(out: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { give(out, _dstbias) }
}

/// `_get_tzname`: the size of name `index` (0 or 1) goes to `needed`, the
/// name to `buf`, unless both `buf` and `size` are 0. A name that does not
/// fit gives ERANGE, without errno.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_tzname(needed: *mut usize, buf: *mut u8, size: usize, index: i32) -> i32 {
    if buf.is_null() != (size == 0) {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's buffers; the names are NUL-terminated.
    unsafe {
        if !buf.is_null() {
            *buf = 0;
        }
        if needed.is_null() || !(0..2).contains(&index) {
            return invalid(EINVAL);
        }
        let name = sys::cstr(_tzname[index as usize]);
        *needed = name.len() + 1;
        if buf.is_null() {
            return 0;
        }
        if name.len() >= size {
            return ERANGE;
        }
        store(buf, name);
    }
    0
}

// ----------------------------------------------------------- the calendar ----

/// Writes `text` and a terminator.
///
/// # Safety
/// `buf` has room for them.
unsafe fn store<C: Ch>(buf: *mut C, text: &[u8]) {
    for (i, &b) in text.iter().chain(&[0]).enumerate() {
        // SAFETY: the caller's contract.
        unsafe { *buf.add(i) = C::from_u32(b.into()) };
    }
}

fn gmtime(t: i64) -> Option<Tm> {
    rt::gmtime(t, ucrt())
}

fn localtime(t: i64) -> Option<Tm> {
    rt::localtime(t, &zone(), ucrt())
}

fn localtime32(t: i64) -> Option<Tm> {
    if t > rt::localtime32_max(ucrt()) { None } else { localtime(t) }
}

/// `gmtime_s` and `localtime_s`; every field is -1 after an error.
///
/// # Safety
/// `out` is null or writable, `t` null or readable.
unsafe fn broken_down<T: Copy + Into<i64>>(out: *mut Tm, t: *const T, f: fn(i64) -> Option<Tm>) -> i32 {
    if out.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's pointers.
    unsafe {
        out.write(Tm::INVALID);
        if t.is_null() {
            return invalid(EINVAL);
        }
        match f((*t).into()) {
            Some(tm) => out.write(tm),
            None => return fail(EINVAL),
        }
    }
    0
}

/// `gmtime` and `localtime`: the same into the thread's `tm`.
///
/// # Safety
/// `t` is null or readable.
unsafe fn shared<T: Copy + Into<i64>>(t: *const T, f: fn(i64) -> Option<Tm>) -> *mut Tm {
    let out = &raw mut state::thread().tm;
    // SAFETY: the thread's own `tm`; the caller's pointer.
    if unsafe { broken_down(out, t, f) } == 0 { out } else { null_mut() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gmtime64(t: *const i64) -> *mut Tm {
    // SAFETY: the caller's pointer.
    unsafe { shared(t, gmtime) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gmtime32(t: *const i32) -> *mut Tm {
    // SAFETY: the caller's pointer.
    unsafe { shared(t, gmtime) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gmtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { broken_down(out, t, gmtime) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gmtime32_s(out: *mut Tm, t: *const i32) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { broken_down(out, t, gmtime) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _localtime64(t: *const i64) -> *mut Tm {
    // SAFETY: the caller's pointer.
    unsafe { shared(t, localtime) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _localtime32(t: *const i32) -> *mut Tm {
    // SAFETY: the caller's pointer.
    unsafe { shared(t, localtime32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _localtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { broken_down(out, t, localtime) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _localtime32_s(out: *mut Tm, t: *const i32) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { broken_down(out, t, localtime32) }
}

/// `mktime` and `_mkgmtime`: the time, at most `max`, or -1. On success the
/// fields are set right.
///
/// # Safety
/// `tm` is null or a readable and writable `tm`.
unsafe fn make(tm: *mut Tm, local: bool, max: i64) -> i64 {
    if tm.is_null() {
        invalid(EINVAL);
        return -1;
    }
    // SAFETY: the caller's `tm`.
    let fields = unsafe { *tm };
    let made = if local { rt::mktime(&fields, &zone(), ucrt()) } else { rt::mkgmtime(&fields, ucrt()) };
    let made = made.filter(|&(t, _)| t <= max);
    // SAFETY: as above.
    unsafe { *tm = made.map_or_else(|| rt::failed(&fields, ucrt()), |(_, right)| right) };
    made.map_or_else(|| { set_errno(EINVAL); -1 }, |(t, _)| t)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mktime64(tm: *mut Tm) -> i64 {
    // SAFETY: the caller's `tm`.
    unsafe { make(tm, true, i64::MAX) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mktime32(tm: *mut Tm) -> i32 {
    // SAFETY: the caller's `tm`.
    unsafe { make(tm, true, rt::localtime32_max(ucrt())) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mkgmtime64(tm: *mut Tm) -> i64 {
    // SAFETY: the caller's `tm`.
    unsafe { make(tm, false, i64::MAX) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mkgmtime32(tm: *mut Tm) -> i32 {
    // SAFETY: the caller's `tm`.
    unsafe { make(tm, false, i32::MAX.into()) as i32 }
}

// ------------------------------------------------------ asctime and ctime ----

type Text = Result<[u8; ASCTIME_LEN], i32>;

/// # Safety
/// `tm` is null or readable.
unsafe fn asctime_text(tm: *const Tm) -> Text {
    // SAFETY: the caller's contract.
    unsafe { tm.as_ref() }.and_then(|tm| rt::asctime(tm, ucrt())).ok_or_else(|| invalid(EINVAL))
}

/// # Safety
/// `t` is null or readable.
unsafe fn ctime_text<T: Copy + Into<i64>>(t: *const T, f: fn(i64) -> Option<Tm>) -> Text {
    // SAFETY: the caller's contract.
    let Some(&t) = (unsafe { t.as_ref() }) else { return Err(invalid(EINVAL)) };
    f(t.into()).and_then(|tm| rt::asctime(&tm, ucrt())).ok_or_else(|| fail(EINVAL))
}

/// The text in the thread's buffer (null for an error).
fn narrow(text: Text) -> *mut u8 {
    let buf = (&raw mut state::thread().time_text).cast::<u8>();
    // SAFETY: room for the text and its terminator.
    text.map_or(null_mut(), |t| unsafe { store(buf, &t); buf })
}

fn wide(text: Text) -> *mut u16 {
    let buf = (&raw mut state::thread().time_wtext).cast::<u16>();
    // SAFETY: as above.
    text.map_or(null_mut(), |t| unsafe { store(buf, &t); buf })
}

/// The `_s` forms: the text in the caller's buffer, which is empty after an
/// error.
///
/// # Safety
/// `buf` is null or has room for `size` characters.
unsafe fn text_s<C: Ch>(buf: *mut C, size: usize, text: impl FnOnce() -> Text) -> i32 {
    if buf.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's buffer, of the size it says.
    unsafe {
        *buf = C::NUL;
        if size <= ASCTIME_LEN {
            return invalid(EINVAL);
        }
        match text() {
            Ok(text) => store(buf, &text),
            Err(e) => return e,
        }
    }
    0
}

/// `asctime`, `ctime` and their kin, from a pointer to the time.
macro_rules! texts {
    ($($shared:ident, $in_buffer:ident: $char:ty, $keep:ident, $time:ty, $text:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $shared(t: *const $time) -> *mut $char {
            // SAFETY: the caller's time.
            $keep(unsafe { $text(t) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $in_buffer(buf: *mut $char, size: usize, t: *const $time) -> i32 {
            // SAFETY: the caller's buffer and time.
            unsafe { text_s(buf, size, || $text(t)) }
        }
    )*};
}

texts! {
    asctime, asctime_s: u8, narrow, Tm, asctime_text;
    _wasctime, _wasctime_s: u16, wide, Tm, asctime_text;
    _ctime64, _ctime64_s: u8, narrow, i64, |t| ctime_text(t, localtime);
    _wctime64, _wctime64_s: u16, wide, i64, |t| ctime_text(t, localtime);
    _ctime32, _ctime32_s: u8, narrow, i32, |t| ctime_text(t, localtime32);
    _wctime32, _wctime32_s: u16, wide, i32, |t| ctime_text(t, localtime32);
}

/// The clock's date (`mm/dd/yy`) or time (`hh:mm:ss`).
fn stamp(date: bool) -> [u8; 8] {
    let tm = gmtime(now_seconds()).unwrap_or_default();
    let (fields, separator) = if date { ([tm.mon + 1, tm.mday, tm.year % 100], b'/') } else { ([tm.hour, tm.min, tm.sec], b':') };
    let mut out = [separator; 8];
    for (i, v) in fields.into_iter().enumerate() {
        out[i * 3] = b'0' + (v / 10) as u8;
        out[i * 3 + 1] = b'0' + (v % 10) as u8;
    }
    out
}

/// # Safety
/// `buf` is null or has room for `size` characters.
unsafe fn stamp_s<C: Ch>(buf: *mut C, size: usize, date: bool) -> i32 {
    if buf.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's buffer, of the size it says.
    unsafe {
        *buf = C::NUL;
        if size < 9 {
            return invalid(ERANGE);
        }
        store(buf, &stamp(date));
    }
    0
}

macro_rules! stamps {
    ($($plain:ident, $in_buffer:ident: $char:ty, $date:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $plain(buf: *mut $char) -> *mut $char {
            // SAFETY: the caller's buffer has room for nine characters.
            if unsafe { stamp_s(buf, 9, $date) } == 0 { buf } else { null_mut() }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $in_buffer(buf: *mut $char, size: usize) -> i32 {
            // SAFETY: the caller's buffer.
            unsafe { stamp_s(buf, size, $date) }
        }
    )*};
}

stamps! {
    _strdate, _strdate_s: u8, true;
    _strtime, _strtime_s: u8, false;
    _wstrdate, _wstrdate_s: u16, true;
    _wstrtime, _wstrtime_s: u16, false;
}
