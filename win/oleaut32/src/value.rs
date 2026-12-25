//! Simple values, and how one type becomes another.
//!
//! Measured on Windows: fractions go to the nearest whole number, halves to
//! the even one; what does not fit overflows, but between types of the same
//! size the bits stay (UI2 65535 is I2 -1); a BOOL goes into every integer
//! with its bits; an INT never becomes an I8 or UI8. Two of Windows's
//! results are its own slips and not copied: `&H100000000` as a small
//! integer (0 there, an overflow here) and `0E300` (not quite 0 there).

use crate::kind::{self, *};
use crate::{bstr, date, number};
use alloc::vec::Vec;
use number::Number;
use opos_com::{E_OUTOFMEMORY, S_OK};

/// CURRENCY counts these.
const UNITS: f64 = 10_000.0;
const PLACES: i64 = 4;

/// A value; its VARTYPE travels beside it.
pub enum Value {
    /// Of every integer type.
    Int(i128),
    /// R4, R8 and DATE.
    Real(f64),
    Cy(i64),
    Bool(i16),
    Text(Vec<u16>),
}

/// What a conversion depends on besides the value.
pub struct Place {
    pub lcid: u32,
    /// BOOL as "True" and "False", not as "-1" and "0".
    pub words: bool,
    /// VAR_TIMEVALUEONLY and VAR_DATEVALUEONLY.
    pub flags: u32,
}

/// The value of a type that lies in these bits.
///
/// # Safety
/// For BSTR the bits are null or a BSTR.
pub unsafe fn read(vt: u16, bits: u64) -> Option<Value> {
    if let Some(shape) = kind::integer(vt) {
        return Some(Value::Int(cut(i128::from(bits), shape)));
    }
    Some(match vt {
        R4 => Value::Real(f64::from(f32::from_bits(bits as u32))),
        R8 | DATE => Value::Real(f64::from_bits(bits)),
        CY => Value::Cy(bits as i64),
        BOOL => Value::Bool(bits as i16),
        // SAFETY: the caller's word.
        BSTR => Value::Text(unsafe { bstr::text(bits as usize as *const u16) }.to_vec()),
        _ => return None,
    })
}

/// The bits of a value of the type; a new BSTR for a text.
pub fn bits(vt: u16, value: &Value) -> Result<u64, i32> {
    Ok(match value {
        Value::Int(n) => *n as u64,
        Value::Real(v) if vt == R4 => u64::from((*v as f32).to_bits()),
        Value::Real(v) => v.to_bits(),
        Value::Cy(units) => *units as u64,
        Value::Bool(b) => *b as u16 as u64,
        Value::Text(s) => {
            let new = bstr::new(s);
            if new.is_null() {
                return Err(E_OUTOFMEMORY);
            }
            new as usize as u64
        }
    })
}

/// Converts the value in `from`'s bits and writes it where the caller wants
/// it, unless it fails.
///
/// # Safety
/// As [`read`]; `out` has room for a value of type `to`.
pub unsafe fn give(bits_of: u64, from: u16, to: u16, place: &Place, out: *mut u8) -> i32 {
    // SAFETY: the caller's word.
    let Some(value) = (unsafe { read(from, bits_of) }) else { return DISP_E_TYPEMISMATCH };
    match convert(&value, from, to, place).and_then(|v| bits(to, &v)) {
        Ok(bits) => {
            let size = kind::size(to).unwrap_or(0);
            // SAFETY: the caller's word; integers begin with their low bytes.
            unsafe { core::ptr::copy_nonoverlapping(bits.to_le_bytes().as_ptr(), out, size.min(8)) };
            S_OK
        }
        Err(e) => e,
    }
}

/// The value as type `to`.
pub fn convert(value: &Value, from: u16, to: u16, place: &Place) -> Result<Value, i32> {
    if to == BSTR {
        return text(value, from, place).map(Value::Text);
    }
    if let Value::Text(s) = value {
        return from_text(s, to, place);
    }
    if let Some(shape) = kind::integer(to) {
        return integer(value, from, to, shape).map(Value::Int);
    }
    Ok(match to {
        R4 => Value::Real(to_float(real(value))?),
        R8 => Value::Real(real(value)),
        DATE => Value::Real(date::check(real(value)).ok_or(DISP_E_OVERFLOW)?),
        CY => Value::Cy(currency(value)?),
        BOOL => match value {
            Value::Bool(b) => Value::Bool(*b),
            _ => Value::Bool(-i16::from(real(value) != 0.0)),
        },
        _ => return Err(DISP_E_TYPEMISMATCH),
    })
}

/// The low bits, with their sign.
fn cut(n: i128, (bits, signed): (u32, bool)) -> i128 {
    let above = 128 - bits;
    if signed { n << above >> above } else { ((n as u128) << above >> above) as i128 }
}

fn fit(n: i128, shape: (u32, bool)) -> Result<i128, i32> {
    if cut(n, shape) == n { Ok(n) } else { Err(DISP_E_OVERFLOW) }
}

fn integer(value: &Value, from: u16, to: u16, shape: (u32, bool)) -> Result<i128, i32> {
    match value {
        Value::Bool(b) => Ok(cut(i128::from(*b), shape)),
        Value::Int(_) if from == INT && matches!(to, I8 | UI8) => Err(DISP_E_TYPEMISMATCH),
        Value::Int(n) if kind::integer(from).is_some_and(|s| s.0 == shape.0) => Ok(cut(*n, shape)),
        Value::Int(n) => fit(*n, shape),
        _ => fit(rounded(value, 0)?, shape),
    }
}

/// The value in units of `10^-places`.
fn rounded(value: &Value, places: i64) -> Result<i128, i32> {
    if let Value::Cy(units) = value {
        // Whole units of 1/10000, rounded as every other number.
        let (units, whole) = (i128::from(*units), i128::from(*units).div_euclid(10_000));
        let (rest, half) = (units.rem_euclid(10_000), 5_000);
        return Ok(whole + i128::from(rest > half || rest == half && whole % 2 != 0));
    }
    number::Digits::of(real(value)).and_then(|d| d.whole(places)).ok_or(DISP_E_OVERFLOW)
}

fn currency(value: &Value) -> Result<i64, i32> {
    let units = match value {
        Value::Cy(units) => return Ok(*units),
        Value::Int(n) => n * 10_000,
        Value::Bool(b) => i128::from(*b) * 10_000,
        _ => rounded(value, PLACES)?,
    };
    i64::try_from(units).map_err(|_| DISP_E_OVERFLOW)
}

/// The nearest double (texts go another way).
fn real(value: &Value) -> f64 {
    match value {
        Value::Int(n) => *n as f64,
        Value::Real(v) => *v,
        Value::Cy(units) => *units as f64 / UNITS,
        Value::Bool(b) => f64::from(*b),
        Value::Text(_) => 0.0,
    }
}

fn to_float(v: f64) -> Result<f64, i32> {
    let float = v as f32;
    if float.is_finite() { Ok(f64::from(float)) } else { Err(DISP_E_OVERFLOW) }
}

fn from_text(s: &[u16], to: u16, place: &Place) -> Result<Value, i32> {
    if to == BOOL {
        for (word, is) in [("True", -1), ("False", 0), ("#TRUE#", -1), ("#FALSE#", 0)] {
            if opos_shelltext::same(s, &opos_shelltext::utf16(word)) {
                return Ok(Value::Bool(is));
            }
        }
    }
    // OpOS reads no dates.
    if to == DATE || (kind::integer(to).is_none() && !matches!(to, R4 | R8 | CY | BOOL)) {
        return Err(DISP_E_TYPEMISMATCH);
    }
    let digits = match number::parse(s, &number::marks(place.lcid))? {
        Number::Plain(digits) => digits,
        Number::Bits(bits) => return convert(&Value::Int(pattern(bits, to)?), EMPTY, to, place),
    };
    if let Some(shape) = kind::integer(to) {
        return fit(digits.whole(0).ok_or(DISP_E_OVERFLOW)?, shape).map(Value::Int);
    }
    Ok(match to {
        R4 => Value::Real(digits.float()?),
        R8 => Value::Real(digits.double()?),
        CY => Value::Cy(digits.whole(PLACES).and_then(|n| i64::try_from(n).ok()).ok_or(DISP_E_OVERFLOW)?),
        _ => Value::Bool(-i16::from(digits.double()? != 0.0)),
    })
}

/// The number a text's bits mean for a type: small types with a sign take
/// 16 bits with their sign, all others but the unsigned 32, and more only
/// where they fit.
fn pattern(bits: u64, to: u16) -> Result<i128, i32> {
    let (short, long) = (u16::try_from(bits), u32::try_from(bits));
    match (to, short, long) {
        (UI1 | UI2 | UI4 | UINT | UI8, ..) => Ok(i128::from(bits)),
        (I8, ..) => Ok(i128::from(bits as i64)),
        (I1 | I2, Ok(short), _) => Ok(i128::from(short as i16)),
        (_, _, Ok(long)) => Ok(i128::from(long as i32)),
        (I1 | I2 | I4 | INT, ..) => Err(DISP_E_OVERFLOW),
        _ => Ok(i128::from(bits as i64)),
    }
}

fn text(value: &Value, from: u16, place: &Place) -> Result<Vec<u16>, i32> {
    let decimal = || number::decimal_mark(place.lcid);
    Ok(match value {
        Value::Text(s) => s.clone(),
        Value::Int(n) => number::whole(*n),
        Value::Bool(b) if place.words => opos_shelltext::utf16(if *b != 0 { "True" } else { "False" }),
        Value::Bool(b) => number::whole(i128::from(*b)),
        Value::Cy(units) => number::currency(*units, decimal()),
        Value::Real(v) if from == DATE => return date::text(*v, place),
        Value::Real(v) if from == R4 => number::write(*v, number::FLOAT_DIGITS, decimal()),
        Value::Real(v) => number::write(*v, number::DOUBLE_DIGITS, decimal()),
    })
}
