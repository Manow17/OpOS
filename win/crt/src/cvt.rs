//! Floats as text without `printf`: `_ecvt`, `_fcvt`, `_gcvt` and their
//! `_s` forms.
//!
//! Measured on Windows: halves round away from zero; the UCRT rounds the
//! exact value, msvcrt.dll what is left after 17 digits. Infinities and
//! NaNs are digit strings of their own (`1#INF`, `1#IND` ...) that round
//! like numbers, byte by byte, except that the UCRT's `_gcvt` writes `inf`
//! and `nan(ind)`. `_gcvt` always writes the decimal point when places
//! were asked for, even if none is left (`1.`, `1.e+300`).
//!
//! The `_s` forms want a little more room than the text needs; which sizes
//! they refuse is measured too. Windows' `_gcvt_s` lets a text such as
//! `0.95` pass that is one byte longer than its buffer; here that is
//! ERANGE.

use crate::convert::write;
use crate::locale;
use crate::misc::invalid;
use crate::state::{self, EINVAL, ERANGE};
use crate::strsafe::reset;
use alloc::vec::Vec;
use core::ptr::null_mut;
use opos_rtl::num::Decimal;

/// The most digits `_ecvt` and `_fcvt` give.
const MOST: i64 = 347;
/// The size of the buffer they return.
pub(crate) const BUFFER: usize = MOST as usize + 1;

/// The special value `v` is, as the runtimes' digit strings call it.
fn special(v: f64) -> &'static [u8] {
    let bits = v.to_bits();
    if v.is_infinite() {
        b"1#INF"
    } else if bits == 0xFFF8_0000_0000_0000 {
        b"1#IND"
    } else if bits & (1 << 51) != 0 {
        b"1#QNAN"
    } else {
        b"1#SNAN"
    }
}

/// The digits of `v` that this runtime rounds from.
fn decimal(v: f64) -> Decimal {
    if !v.is_finite() {
        return Decimal::special(special(v));
    }
    let mut d = Decimal::from_f64(v);
    if !state::ucrt() {
        d.round_half_down(17);
    }
    d
}

/// Digits, where their decimal point is, and the sign.
struct Digits {
    text: Vec<u8>,
    point: i32,
    negative: bool,
}

/// What `count` counts.
#[derive(Clone, Copy)]
enum Count {
    /// Digits (`_ecvt`).
    Digits,
    /// Digits after the decimal point; before it if negative (`_fcvt`).
    Places,
}

/// How many digits `count` asks for of a number with its decimal point at
/// `point`.
fn asked(point: i32, count: i32, kind: Count) -> i64 {
    match kind {
        Count::Digits => count.into(),
        Count::Places => i64::from(point) + i64::from(count),
    }
}

/// `v` rounded to `count`, at most `most` digits.
fn digits(v: f64, count: i32, kind: Count, most: i64) -> Digits {
    let mut d = decimal(v);
    d.round_to(asked(d.exp, count, kind).min(most) as isize);
    let n = asked(d.exp, count, kind).clamp(0, most);
    Digits { text: (0..n as usize).map(|i| d.digit(i)).collect(), point: d.exp, negative: v.is_sign_negative() }
}

/// Stores the position of the decimal point and the sign.
///
/// # Safety
/// `point` and `sign` are writable.
unsafe fn report(d: &Digits, point: *mut i32, sign: *mut i32) {
    // SAFETY: the caller's contract.
    unsafe {
        *point = d.point;
        *sign = d.negative.into();
    }
}

/// `_ecvt` and `_fcvt`: the digits in a buffer of this thread.
///
/// # Safety
/// `point` and `sign` are null or writable.
unsafe fn plain(v: f64, count: i32, kind: Count, point: *mut i32, sign: *mut i32) -> *mut u8 {
    if point.is_null() || sign.is_null() {
        invalid(EINVAL);
        return null_mut();
    }
    let d = digits(v, count, kind, MOST);
    let out = state::thread().digits.as_mut_ptr();
    // SAFETY: the caller's pointers; at most MOST digits and a terminator.
    unsafe {
        report(&d, point, sign);
        write(&d.text, out);
    }
    out
}

/// `_ecvt_s` and `_fcvt_s`. The buffer must have room for one digit more
/// than those asked for.
///
/// # Safety
/// `out` is null or has room for `size` bytes; `point` and `sign` are null
/// or writable.
unsafe fn checked(out: *mut u8, size: usize, v: f64, count: i32, kind: Count, point: *mut i32, sign: *mut i32) -> i32 {
    if out.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's pointers; the text fits, as at most one digit
    // more than `needed - 2` comes out of rounding up.
    unsafe {
        if point.is_null() || sign.is_null() {
            return reset(out, EINVAL);
        }
        let needed = asked(decimal(v).exp, count, kind).max(0) as usize + 2;
        if size < needed {
            return reset(out, ERANGE);
        }
        let d = digits(v, count, kind, i64::MAX);
        report(&d, point, sign);
        write(&d.text, out);
    }
    0
}

/// `v` with `count` (not negative) significant digits as `_gcvt` writes
/// it, and the size `_gcvt_s` wants for it.
fn general(v: f64, count: usize) -> (Vec<u8>, usize) {
    let mut text = Vec::new();
    if v.is_sign_negative() {
        text.push(b'-');
    }
    if !v.is_finite() && state::ucrt() {
        let name: &[u8] = match special(v) {
            b"1#INF" => b"inf",
            b"1#IND" => b"nan(ind)",
            b"1#QNAN" => b"nan",
            _ => b"nan(snan)",
        };
        text.extend_from_slice(name);
        return (text, count + 1);
    }
    let mut d = decimal(v);
    let dot = locale::current().decimal_point;
    // The notation follows from the value before it is rounded.
    let places = count as i64 - i64::from(d.exp);
    let needed;
    if d.exp < 0 || places < 0 {
        d.round_to(count as isize);
        needed = count.max(1) + 9;
        text.extend_from_slice(&d.digits[..d.len.min(count.min(1))]);
        if count > 1 {
            text.push(dot);
            text.extend_from_slice(&d.digits[1..d.len]);
        }
        exponent(d.exp - 1, &mut text);
    } else {
        needed = text.len() + count + 2;
        d.round_to(count as isize);
        if d.exp <= 0 {
            text.push(b'0');
        }
        let whole = d.exp.max(0) as usize;
        text.extend((0..whole).map(|i| d.digit(i)));
        if places > 0 {
            text.push(dot);
            text.extend_from_slice(d.digits[..d.len].get(whole..).unwrap_or(&[]));
        }
    }
    (text, needed)
}

/// `e+006`: three digits at least.
fn exponent(e: i32, text: &mut Vec<u8>) {
    text.push(b'e');
    text.push(if e < 0 { b'-' } else { b'+' });
    let e = e.unsigned_abs();
    text.extend([e / 100, e / 10 % 10, e % 10].map(|d| b'0' + d as u8));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ecvt(v: f64, count: i32, point: *mut i32, sign: *mut i32) -> *mut u8 {
    // SAFETY: forwarded.
    unsafe { plain(v, count, Count::Digits, point, sign) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fcvt(v: f64, count: i32, point: *mut i32, sign: *mut i32) -> *mut u8 {
    // SAFETY: forwarded.
    unsafe { plain(v, count, Count::Places, point, sign) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ecvt_s(out: *mut u8, size: usize, v: f64, count: i32, point: *mut i32, sign: *mut i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { checked(out, size, v, count, Count::Digits, point, sign) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fcvt_s(out: *mut u8, size: usize, v: f64, count: i32, point: *mut i32, sign: *mut i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { checked(out, size, v, count, Count::Places, point, sign) }
}

/// `_gcvt`: the text in `out`, which the program made large enough; null
/// for a negative count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gcvt(v: f64, count: i32, out: *mut u8) -> *mut u8 {
    if out.is_null() {
        invalid(EINVAL);
        return null_mut();
    }
    let Ok(count) = usize::try_from(count) else {
        // SAFETY: the caller's buffer.
        unsafe { reset(out, ERANGE) };
        return null_mut();
    };
    // SAFETY: the caller's buffer.
    unsafe { write(&general(v, count).0, out) };
    out
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gcvt_s(out: *mut u8, size: usize, v: f64, count: i32) -> i32 {
    if out.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    if let Ok(count) = usize::try_from(count) {
        let (text, needed) = general(v, count);
        if size >= needed && size > text.len() {
            // SAFETY: the text and its terminator fit.
            unsafe { write(&text, out) };
            return 0;
        }
    }
    // SAFETY: the caller's buffer has room for a terminator.
    unsafe { reset(out, ERANGE) }
}
