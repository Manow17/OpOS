//! String to number (`atoi`, `strtol`, `strtod` ...) and number to string
//! (`_itoa` ...), narrow and wide.
//!
//! The parsing itself is [`opos_rtl::num`]. The runtimes differ in a few
//! visible ways: msvcrt's `atoi`/`atol`/`_atoi64` wrap around on overflow
//! where UCRT's saturate like `strtol`, and only UCRT's `strtod` reads
//! hexadecimal floats, `inf` and `nan`.

use crate::locale::{self, LocaleT};
use crate::state::{self, EINVAL, ERANGE, set_errno};
use opos_rtl::num::{is_space, parse_float, parse_float32, parse_int};

/// Unit `i` of a NUL-terminated string (narrow or wide).
fn at8(s: *const u8) -> impl Fn(usize) -> u32 {
    // SAFETY: the parsers stop at the terminator.
    move |i| u32::from(unsafe { *s.add(i) })
}

fn at16(s: *const u16) -> impl Fn(usize) -> u32 {
    // SAFETY: as above.
    move |i| u32::from(unsafe { *s.add(i) })
}

/// The integer at `at` as `bits`-bit signed/unsigned, with errno and the
/// end position.
fn int(at: impl Fn(usize) -> u32, base: i32, bits: u32, signed: bool, end: &mut usize) -> u64 {
    let r = parse_int(at, base);
    *end = r.used;
    if r.bad_base {
        set_errno(EINVAL);
        return 0;
    }
    if r.used == 0 {
        return 0;
    }
    let (v, range) = if signed { let (v, e) = r.signed(bits); (v as u64, e) } else { r.unsigned(bits, state::ucrt()) };
    if range {
        set_errno(ERANGE);
    }
    v
}

/// `atoi` and friends: msvcrt accumulates with wrap-around (no errno),
/// UCRT saturates like `strtol`.
fn ato(at: impl Fn(usize) -> u32, bits: u32) -> i64 {
    if state::ucrt() {
        let mut end = 0;
        return int(at, 10, bits, true, &mut end) as i64;
    }
    let r = parse_int(&at, 10);
    if r.used == 0 {
        return 0;
    }
    // Recompute the digits with wrapping (the parser saturates).
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    if at(i) == 0x2B || at(i) == 0x2D {
        i += 1;
    }
    let mut v = 0u64;
    while (0x30..=0x39).contains(&at(i)) {
        v = v.wrapping_mul(10).wrapping_add(u64::from(at(i) - 0x30));
        i += 1;
    }
    let v = if r.negative { v.wrapping_neg() } else { v };
    if bits == 32 { i64::from(v as u32 as i32) } else { v as i64 }
}

/// The decimal point of locale `l` (null: the current one).
fn dp(l: *const LocaleT) -> u8 {
    locale::of(l).decimal_point
}

fn float(at: impl Fn(usize) -> u32, end: &mut usize, dp: u8) -> f64 {
    let r = parse_float(at, state::ucrt(), dp);
    *end = r.used;
    if r.range {
        set_errno(ERANGE);
    }
    r.value
}

// --------------------------------------------------------------- narrow ----

type S = *const u8;

/// Stores `s + used` in `end` if it is not null.
///
/// # Safety
/// `end` is null or writable; `used` is within the string.
unsafe fn set_end<C>(end: *mut *mut C, s: *const C, used: usize) {
    if !end.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *end = s.add(used) as *mut C };
    }
}

macro_rules! strto {
    ($($name:ident $wname:ident -> $t:ty = ($bits:expr, $signed:expr);)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(s: S, end: *mut *mut u8, base: i32) -> $t {
            let mut used = 0;
            let v = int(at8(s), base, $bits, $signed, &mut used);
            // SAFETY: the caller's string and end pointer.
            unsafe { set_end(end, s, used) };
            v as $t
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $wname(s: *const u16, end: *mut *mut u16, base: i32) -> $t {
            let mut used = 0;
            let v = int(at16(s), base, $bits, $signed, &mut used);
            // SAFETY: as above.
            unsafe { set_end(end, s, used) };
            v as $t
        }
    )*};
}

strto! {
    strtol wcstol -> i32 = (32, true);
    strtoul wcstoul -> u32 = (32, false);
    strtoll wcstoll -> i64 = (64, true);
    strtoull wcstoull -> u64 = (64, false);
    _strtoi64 _wcstoi64 -> i64 = (64, true);
    _strtoui64 _wcstoui64 -> u64 = (64, false);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtod(s: S, end: *mut *mut u8) -> f64 {
    // SAFETY: forwarded.
    unsafe { _strtod_l(s, end, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strtod_l(s: S, end: *mut *mut u8, l: *const LocaleT) -> f64 {
    let mut used = 0;
    let v = float(at8(s), &mut used, dp(l));
    // SAFETY: the caller's string and end pointer.
    unsafe { set_end(end, s, used) };
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtof(s: S, end: *mut *mut u8) -> f32 {
    // SAFETY: forwarded.
    unsafe { _strtof_l(s, end, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strtof_l(s: S, end: *mut *mut u8, l: *const LocaleT) -> f32 {
    // Rounded once, straight to float (strtod then a cast rounds twice).
    let (v, used, range) = parse_float32(at8(s), state::ucrt(), dp(l));
    if range {
        set_errno(ERANGE);
    }
    // SAFETY: the caller's string and end pointer.
    unsafe { set_end(end, s, used) };
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstod(s: *const u16, end: *mut *mut u16) -> f64 {
    // SAFETY: forwarded.
    unsafe { _wcstod_l(s, end, core::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcstod_l(s: *const u16, end: *mut *mut u16, l: *const LocaleT) -> f64 {
    let mut used = 0;
    let v = float(at16(s), &mut used, dp(l));
    // SAFETY: as above.
    unsafe { set_end(end, s, used) };
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn atoi(s: S) -> i32 {
    ato(at8(s), 32) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn atol(s: S) -> i32 {
    ato(at8(s), 32) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn atoll(s: S) -> i64 {
    ato(at8(s), 64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _atoi64(s: S) -> i64 {
    ato(at8(s), 64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn atof(s: S) -> f64 {
    let mut used = 0;
    float(at8(s), &mut used, dp(core::ptr::null()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _atof_l(s: S, l: *const LocaleT) -> f64 {
    let mut used = 0;
    float(at8(s), &mut used, dp(l))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtoi(s: *const u16) -> i32 {
    ato(at16(s), 32) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtol(s: *const u16) -> i32 {
    ato(at16(s), 32) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtoi64(s: *const u16) -> i64 {
    ato(at16(s), 64)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtof(s: *const u16) -> f64 {
    let mut used = 0;
    float(at16(s), &mut used, dp(core::ptr::null()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wtof_l(s: *const u16, l: *const LocaleT) -> f64 {
    let mut used = 0;
    float(at16(s), &mut used, dp(l))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcstof_l(s: *const u16, end: *mut *mut u16, l: *const LocaleT) -> f32 {
    let (v, used, range) = parse_float32(at16(s), state::ucrt(), dp(l));
    if range {
        set_errno(ERANGE);
    }
    // SAFETY: the caller's string and end pointer.
    unsafe { set_end(end, s, used) };
    v
}

/// The integer conversions do not depend on the locale: their `_l` forms
/// are the plain ones.
macro_rules! ignore_locale {
    ($($lname:ident = $name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $lname($($a: $t,)* _l: *const LocaleT) -> $r {
            // SAFETY: forwarded.
            unsafe { $name($($a),*) }
        }
    )*};
}

ignore_locale! {
    _strtol_l = strtol(s: S, end: *mut *mut u8, base: i32) -> i32;
    _strtoul_l = strtoul(s: S, end: *mut *mut u8, base: i32) -> u32;
    _strtoll_l = strtoll(s: S, end: *mut *mut u8, base: i32) -> i64;
    _strtoull_l = strtoull(s: S, end: *mut *mut u8, base: i32) -> u64;
    _strtoi64_l = _strtoi64(s: S, end: *mut *mut u8, base: i32) -> i64;
    _strtoui64_l = _strtoui64(s: S, end: *mut *mut u8, base: i32) -> u64;
    _wcstol_l = wcstol(s: *const u16, end: *mut *mut u16, base: i32) -> i32;
    _wcstoul_l = wcstoul(s: *const u16, end: *mut *mut u16, base: i32) -> u32;
    _wcstoll_l = wcstoll(s: *const u16, end: *mut *mut u16, base: i32) -> i64;
    _wcstoull_l = wcstoull(s: *const u16, end: *mut *mut u16, base: i32) -> u64;
    _wcstoi64_l = _wcstoi64(s: *const u16, end: *mut *mut u16, base: i32) -> i64;
    _wcstoui64_l = _wcstoui64(s: *const u16, end: *mut *mut u16, base: i32) -> u64;
    _atoi_l = atoi(s: S) -> i32;
    _atol_l = atol(s: S) -> i32;
    _atoll_l = atoll(s: S) -> i64;
    _atoi64_l = _atoi64(s: S) -> i64;
    _wtoi_l = _wtoi(s: *const u16) -> i32;
    _wtol_l = _wtol(s: *const u16) -> i32;
    _wtoi64_l = _wtoi64(s: *const u16) -> i64;
}

// -------------------------------------------------------- number to text ----

/// Writes `v` in `radix` (2-36, lower-case letters) with a leading '-'
/// when `negative`, NUL-terminated, at `out`.
///
/// # Safety
/// `out` has room for the digits, the sign and the terminator (at most 66
/// units).
unsafe fn digits<C: Copy + From<u8>>(mut v: u64, negative: bool, radix: u32, out: *mut C) -> *mut C {
    if !(2..=36).contains(&radix) {
        set_errno(EINVAL);
        // SAFETY: room for the terminator.
        unsafe { *out = C::from(0) };
        return out;
    }
    let mut tmp = [0u8; 66];
    let mut n = 0;
    loop {
        let d = (v % u64::from(radix)) as u8;
        tmp[n] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
        n += 1;
        v /= u64::from(radix);
        if v == 0 {
            break;
        }
    }
    let mut i = 0;
    // SAFETY: the caller's buffer is large enough.
    unsafe {
        if negative {
            *out = C::from(b'-');
            i = 1;
        }
        for k in (0..n).rev() {
            *out.add(i) = C::from(tmp[k]);
            i += 1;
        }
        *out.add(i) = C::from(0);
    }
    out
}

/// Signed conversions use a sign only in base 10; other bases show the
/// two's complement bits of the type's width.
fn split(v: i64, bits: u32, radix: u32) -> (u64, bool) {
    if radix == 10 && v < 0 {
        (v.unsigned_abs(), true)
    } else if bits == 32 {
        (u64::from(v as u32), false)
    } else {
        (v as u64, false)
    }
}

macro_rules! itoa {
    ($($name:ident $wname:ident($t:ty) = $bits:expr, $signed:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(v: $t, out: *mut u8, radix: i32) -> *mut u8 {
            let (m, neg) = if $signed { split(v as i64, $bits, radix as u32) } else { (v as u64, false) };
            // SAFETY: the caller's buffer (33 or 65 bytes as documented).
            unsafe { digits(m, neg, radix as u32, out) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $wname(v: $t, out: *mut u16, radix: i32) -> *mut u16 {
            let (m, neg) = if $signed { split(v as i64, $bits, radix as u32) } else { (v as u64, false) };
            // SAFETY: as above.
            unsafe { digits(m, neg, radix as u32, out) }
        }
    )*};
}

itoa! {
    _itoa _itow(i32) = 32, true;
    _ltoa _ltow(i32) = 32, true;
    _ultoa _ultow(u32) = 32, false;
    _i64toa _i64tow(i64) = 64, true;
    _ui64toa _ui64tow(u64) = 64, false;
}
