//! VariantCompare: which of two values comes first.
//!
//! Measured: nothing comes before numbers and numbers before texts, also a
//! text of digits; numbers compare by their value whatever their types, a
//! date by its days; texts without regard to case.

use crate::number::real;
use crate::value::{DATE, PropVariant, Value, read};
use alloc::vec::Vec;
use core::cmp::Ordering;
use opos_rtl::nls;

/// Where a value stands among those of other types.
fn rank(v: &Value) -> u8 {
    match v {
        Value::Nothing => 0,
        Value::Integer(_) | Value::Bool(_) | Value::Real(_) => 1,
        Value::Text(_) => 2,
        _ => 3,
    }
}

/// What `v` says to a comparison: a date is a number, and what cannot be
/// read comes last.
///
/// # Safety
/// `v` is valid.
unsafe fn seen(v: &PropVariant) -> Value {
    if v.vt == DATE {
        return Value::Real(f64::from_bits(v.data[0]));
    }
    // SAFETY: the caller's word.
    unsafe { read(v) }.unwrap_or(Value::Many(Vec::new()))
}

/// A text's units in capitals.
fn folded(text: &[u16]) -> impl Iterator<Item = u16> {
    text.iter().map(|&c| nls::upper(c))
}

fn order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Integer(a), Value::Integer(b)) => a.cmp(b),
        (Value::Text(a), Value::Text(b)) => folded(a).cmp(folded(b)),
        _ if rank(a) == 1 && rank(b) == 1 => {
            let number = |v: &Value| real(v).unwrap_or_default();
            number(a).partial_cmp(&number(b)).unwrap_or(Ordering::Equal)
        }
        _ => rank(a).cmp(&rank(b)),
    }
}

/// -1, 0 or 1. Two values of types that have no order are equal.
///
/// # Safety
/// `a` and `b` are valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantCompare(a: *const PropVariant, b: *const PropVariant) -> i32 {
    // SAFETY: the caller's word.
    unsafe { order(&seen(&*a), &seen(&*b)) as i32 }
}
