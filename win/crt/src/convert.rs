//! String to number (`atoi`, `strtol`, `strtod` ...) and number to string
//! (`_itoa`, `_itoa_s` ...), narrow and wide. Floats as text are in
//! [`crate::cvt`].
//!
//! The parsing itself is [`opos_rtl::num`]. The runtimes differ in a few
//! visible ways: msvcrt's `atoi`/`atol`/`_atoi64` wrap around on overflow
//! where UCRT's saturate like `strtol`, and only UCRT's `strtod` reads
//! hexadecimal floats, `inf` and `nan`.

use crate::locale::{self, LocaleT};
use crate::misc::invalid;
use crate::state::{self, EINVAL, ERANGE, set_errno};
use crate::string::Ch;
use crate::strsafe::reset;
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

/// A number as text: at most 64 binary digits, or a sign and 19 decimal
/// ones.
struct Digits {
    text: [u8; 64],
    start: usize,
}

impl Digits {
    /// `v` in `radix` (lower-case letters), with a leading '-' when
    /// `negative`; None for a radix that is not 2 to 36.
    fn new(mut v: u64, negative: bool, radix: i32) -> Option<Self> {
        if !(2..=36).contains(&radix) {
            return None;
        }
        let radix = radix as u64;
        let mut d = Digits { text: [0; 64], start: 64 };
        loop {
            let digit = (v % radix) as u8;
            d.push(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 });
            v /= radix;
            if v == 0 {
                break;
            }
        }
        if negative {
            d.push(b'-');
        }
        Some(d)
    }

    /// Puts `c` in front.
    fn push(&mut self, c: u8) {
        self.start -= 1;
        self.text[self.start] = c;
    }

    fn text(&self) -> &[u8] {
        &self.text[self.start..]
    }
}

/// Writes ASCII `text` and a terminator to `out`.
///
/// # Safety
/// `out` has room for them.
pub(crate) unsafe fn write<C: Ch + From<u8>>(text: &[u8], out: *mut C) {
    for (i, &c) in text.iter().enumerate() {
        // SAFETY: the caller's contract.
        unsafe { *out.add(i) = C::from(c) };
    }
    // SAFETY: as above.
    unsafe { *out.add(text.len()) = C::NUL };
}

/// `_itoa` and its kin: a bad radix is EINVAL and gives an empty string.
///
/// # Safety
/// `out` has room for the text and the terminator (at most 65 units).
unsafe fn unchecked<C: Ch + From<u8>>(digits: Option<Digits>, out: *mut C) -> *mut C {
    if digits.is_none() {
        set_errno(EINVAL);
    }
    // SAFETY: the caller's contract.
    unsafe { write(digits.as_ref().map_or(&[][..], Digits::text), out) };
    out
}

/// `_itoa_s` and its kin: a bad radix is EINVAL, a text that does not fit
/// ERANGE; both leave an empty string.
///
/// # Safety
/// `out` is null or has room for `size` units.
unsafe fn checked<C: Ch + From<u8>>(digits: Option<Digits>, out: *mut C, size: usize) -> i32 {
    if out.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: room for at least one unit, and for the text if it fits.
    unsafe {
        match digits {
            None => reset(out, EINVAL),
            Some(d) if d.text().len() >= size => reset(out, ERANGE),
            Some(d) => {
                write(d.text(), out);
                0
            }
        }
    }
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
    ($($name:ident $wname:ident $sname:ident $wsname:ident($t:ty) = $bits:expr, $signed:expr;)*) => {$(
        itoa!(@ $name $sname u8 $t, $bits, $signed);
        itoa!(@ $wname $wsname u16 $t, $bits, $signed);
    )*};
    (@ $name:ident $sname:ident $c:ident $t:ty, $bits:expr, $signed:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(v: $t, out: *mut $c, radix: i32) -> *mut $c {
            let (m, neg) = if $signed { split(v as i64, $bits, radix as u32) } else { (v as u64, false) };
            // SAFETY: the caller's buffer (33 or 65 units as documented).
            unsafe { unchecked(Digits::new(m, neg, radix), out) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sname(v: $t, out: *mut $c, size: usize, radix: i32) -> i32 {
            let (m, neg) = if $signed { split(v as i64, $bits, radix as u32) } else { (v as u64, false) };
            // SAFETY: the caller's buffer of `size` units.
            unsafe { checked(Digits::new(m, neg, radix), out, size) }
        }
    };
}

itoa! {
    _itoa _itow _itoa_s _itow_s(i32) = 32, true;
    _ltoa _ltow _ltoa_s _ltow_s(i32) = 32, true;
    _ultoa _ultow _ultoa_s _ultow_s(u32) = 32, false;
    _i64toa _i64tow _i64toa_s _i64tow_s(i64) = 64, true;
    _ui64toa _ui64tow _ui64toa_s _ui64tow_s(u64) = 64, false;
}
