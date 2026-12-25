//! Values as numbers and truth values.
//!
//! Measured: a text must be a whole number and nothing else, decimal or
//! hexadecimal, and one with a minus is none without a sign; a floating
//! point number is rounded to the even one; TRUE is -1 of any size, for a
//! number without a sign its largest; a failure leaves 0.

use crate::sys::*;
use crate::value::{PropVariant, TRUE, Value, read};
use opos_com::{E_INVALIDARG, S_OK};
use opos_shelltext::zero_ended;

/// A whole number, with a minus or not. One too large for any type stays
/// too large.
fn whole(text: &[u16]) -> Option<(i128, bool)> {
    let minus = text.first() == Some(&u16::from(b'-'));
    let digits = &text[usize::from(minus)..];
    let (digits, base) = match digits {
        [zero, x, rest @ ..] if *zero == u16::from(b'0') && *x | 0x20 == u16::from(b'x') => (rest, 16),
        _ => (digits, 10),
    };
    if digits.is_empty() {
        return None;
    }
    let mut n = 0i128;
    for &c in digits {
        let digit = char::from_u32(c.into())?.to_digit(base)?;
        n = n.saturating_mul(base.into()).saturating_add(digit.into());
    }
    Some((if minus { -n } else { n }, minus))
}

/// A floating point number as a whole one.
fn rounded(d: f64) -> Result<i128, i32> {
    let (mut signed, mut unsigned) = (0, 0);
    // SAFETY: places for both.
    unsafe {
        if d < 0.0 {
            check(VarI8FromR8(d, &mut signed))?;
            return Ok(signed.into());
        }
        check(VarUI8FromR8(d, &mut unsigned))?;
    }
    Ok(unsigned.into())
}

/// `v` as a number from `least` to `most`. TRUE is only cut to the size, so
/// it comes back as it is.
fn integer(v: &Value, least: i128, most: i128) -> Result<i128, i32> {
    let (n, error) = match v {
        Value::Nothing => (0, E_ARITHMETIC_OVERFLOW),
        Value::Integer(n) => (*n, E_ARITHMETIC_OVERFLOW),
        Value::Bool(b) => return Ok((*b).into()),
        Value::Real(d) => (rounded(*d)?, DISP_E_OVERFLOW),
        Value::Text(t) => match whole(t) {
            Some((_, true)) if least == 0 => return Err(TYPE_E_TYPEMISMATCH),
            Some((n, _)) => (n, E_ARITHMETIC_OVERFLOW),
            None => return Err(TYPE_E_TYPEMISMATCH),
        },
        _ => return Err(TYPE_E_TYPEMISMATCH),
    };
    if (least..=most).contains(&n) { Ok(n) } else { Err(error) }
}

/// The whole numbers a value can become.
pub trait Whole: Copy + Default {
    fn of(v: &Value) -> Result<Self, i32>;
}

macro_rules! whole {
    ($($t:ty)*) => {$(
        impl Whole for $t {
            fn of(v: &Value) -> Result<Self, i32> {
                integer(v, <$t>::MIN.into(), <$t>::MAX.into()).map(|n| n as $t)
            }
        }
    )*};
}

whole!(i8 u8 i16 u16 i32 u32 i64 u64);

/// `v` as a floating point number: an empty text is 0.
pub fn real(v: &Value) -> Result<f64, i32> {
    Ok(match v {
        Value::Nothing => 0.0,
        Value::Integer(n) => *n as f64,
        Value::Bool(b) => (*b).into(),
        Value::Real(d) => *d,
        Value::Text(t) if t.is_empty() => 0.0,
        Value::Text(t) => match whole(t) {
            Some((n, _)) => n as f64,
            None if t.iter().any(|&c| c == u16::from(b' ')) => return Err(TYPE_E_TYPEMISMATCH),
            None => {
                let mut d = 0.0;
                // SAFETY: a string with its NUL, a place for the number.
                check(unsafe { VarR8FromStr(zero_ended(t).as_ptr(), LOCALE_USER_DEFAULT, 0, &mut d) }).map_err(|_| TYPE_E_TYPEMISMATCH)?;
                d
            }
        },
        _ => return Err(TYPE_E_TYPEMISMATCH),
    })
}

/// `v` as a truth value: any number but 0, only -1 of a VARIANT_BOOL, and a
/// text as OLE reads it.
pub fn truth(v: &Value) -> Result<bool, i32> {
    Ok(match v {
        Value::Nothing => false,
        Value::Integer(n) => *n != 0,
        Value::Bool(b) => *b == TRUE,
        Value::Real(d) => *d != 0.0,
        Value::Text(t) => {
            let mut b = 0;
            // SAFETY: a string with its NUL, a place for the answer.
            check(unsafe { VarBoolFromStr(zero_ended(t).as_ptr(), LOCALE_USER_DEFAULT, 0, &mut b) })?;
            b != 0
        }
        _ => return Err(TYPE_E_TYPEMISMATCH),
    })
}

/// Writes what `take` makes of a value; 0 if it fails.
///
/// # Safety
/// `v` is null or valid, `to` is null or takes the result.
unsafe fn give<T: Default>(v: *const PropVariant, to: *mut T, take: impl FnOnce(&Value) -> Result<T, i32>) -> i32 {
    if v.is_null() || to.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        let r = read(&*v).and_then(|v| take(&v));
        let status = r.as_ref().err().copied().unwrap_or(S_OK);
        to.write(r.unwrap_or_default());
        status
    }
}

/// # Safety
/// `v` is null or valid, `to` is null or takes a BOOL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToBoolean(v: *const PropVariant, to: *mut i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(v, to, |v| truth(v).map(i32::from)) }
}

/// # Safety
/// `v` is null or valid, `to` is null or takes the number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToInt16(v: *const PropVariant, to: *mut i16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(v, to, Whole::of) }
}

/// # Safety
/// `v` is null or valid, `to` is null or takes the number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToUInt32(v: *const PropVariant, to: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(v, to, Whole::of) }
}

/// # Safety
/// `v` is null or valid, `to` is null or takes the number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToInt64(v: *const PropVariant, to: *mut i64) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(v, to, Whole::of) }
}
