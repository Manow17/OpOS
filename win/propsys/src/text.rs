//! Values as texts, and texts as GUIDs.
//!
//! Measured: a time is `2020/01/01:12:00:00.000`, a vector its elements with
//! `; ` between; a buffer too small gets what fits. Floating point numbers
//! have up to 15 digits here, where Windows shows some with 18.

use crate::key::no_name;
use crate::sys::*;
use crate::value::{PropVariant, VECTOR, Value, read};
use alloc::format;
use alloc::vec::Vec;
use opos_com::{CO_E_NOTINITIALIZED, E_INVALIDARG, Guid};
use opos_shelltext::{Unit, utf16, zero_ended};

/// `{XXXXXXXX-...}`.
pub fn braces(id: &Guid) -> Vec<u16> {
    let mut text = [0; 39];
    // SAFETY: room for the text and its NUL.
    unsafe { StringFromGUID2(id, text.as_mut_ptr(), text.len() as i32) };
    text[..38].to_vec()
}

fn real(d: f64) -> Result<Vec<u16>, i32> {
    let mut text = core::ptr::null_mut();
    // SAFETY: a place for the BSTR, which is freed after it is read.
    unsafe {
        check(VarBstrFromR8(d, LOCALE_USER_DEFAULT, 0, &mut text))?;
        let units = u16::read(text);
        SysFreeString(text);
        Ok(units)
    }
}

pub fn text(v: &Value) -> Result<Vec<u16>, i32> {
    Ok(match v {
        Value::Nothing => Vec::new(),
        Value::Integer(n) => utf16(&format!("{n}")),
        Value::Bool(b) => utf16(&format!("{b}")),
        Value::Real(d) => real(*d)?,
        Value::Text(t) => t.clone(),
        Value::Time([year, month, _, day, hour, minute, second, milli]) => {
            utf16(&format!("{year:04}/{month:02}/{day:02}:{hour:02}:{minute:02}:{second:02}.{milli:03}"))
        }
        Value::Id(id) => braces(id),
        Value::Many(all) => {
            let mut whole = Vec::new();
            for (i, v) in all.iter().enumerate() {
                if i > 0 {
                    whole.extend(utf16("; "));
                }
                whole.extend(text(v)?);
            }
            whole
        }
    })
}

/// The text of a value that a program passes.
///
/// # Safety
/// `v` is null or valid.
unsafe fn of(v: *const PropVariant) -> Result<Vec<u16>, i32> {
    if v.is_null() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word.
    text(&unsafe { read(&*v) }?)
}

/// # Safety
/// `v` is null or valid, `to` is null or takes `room` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToString(v: *const PropVariant, to: *mut u16, room: u32) -> i32 {
    if to.is_null() || room == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    let (text, to) = unsafe { (of(v), core::slice::from_raw_parts_mut(to, room as usize)) };
    let status = match &text {
        Ok(text) if text.len() < to.len() => 0,
        Ok(_) => E_INSUFFICIENT_BUFFER,
        Err(e) => *e,
    };
    opos_shelltext::fill(&text.unwrap_or_default(), to);
    status
}

/// Gives a value's text in the memory that `keep` puts it in, null if there
/// is none.
///
/// # Safety
/// `v` is null or valid, `out` is null or takes a pointer.
unsafe fn give(v: *const PropVariant, out: *mut *mut u16, keep: fn(&[u16]) -> Result<*mut u16, i32>) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        out.write(core::ptr::null_mut());
        told(of(v).and_then(|text| keep(&text)).map(|new| out.write(new)))
    }
}

/// # Safety
/// `v` is null or valid, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToStringAlloc(v: *const PropVariant, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(v, out, task_string) }
}

/// # Safety
/// `v` is null or valid, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToBSTR(v: *const PropVariant, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(v, out, bstr) }
}

/// PSFormatForDisplayAlloc: a property without a description is shown as
/// its value stands there. COM must run in the thread, as for its name.
///
/// # Safety
/// `v` is null or valid, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSFormatForDisplayAlloc(_key: *const Guid, v: *const PropVariant, _flags: u32, out: *mut *mut u16) -> i32 {
    if no_name() == CO_E_NOTINITIALIZED {
        return CO_E_NOTINITIALIZED;
    }
    // SAFETY: the caller's word.
    unsafe { give(v, out, task_string) }
}

/// A value as a GUID: one, its text, or nothing for all zeros.
pub fn id(v: &Value) -> Result<Guid, i32> {
    let mut id = Guid { a: 0, b: 0, c: 0, d: [0; 8] };
    match v {
        Value::Nothing => {}
        Value::Id(there) => id = *there,
        // Null would be a GUID of zeros to IIDFromString, an empty text not.
        // SAFETY: a string with its NUL, a place for the GUID.
        Value::Text(t) => check(unsafe { IIDFromString(zero_ended(t).as_ptr(), &mut id) }).map_err(|_| E_INVALIDARG)?,
        _ => return Err(E_INVALIDARG),
    }
    Ok(id)
}

/// A vector is none, however many elements it has.
///
/// # Safety
/// `v` is null or valid, `to` is null or takes a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToGUID(v: *const PropVariant, to: *mut Guid) -> i32 {
    if v.is_null() || to.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        let r = if (*v).vt & VECTOR != 0 { Err(E_INVALIDARG) } else { read(&*v).map_err(|_| E_INVALIDARG).and_then(|v| id(&v)) };
        to.write(r.unwrap_or(Guid { a: 0, b: 0, c: 0, d: [0; 8] }));
        told(r.map(|_| ()))
    }
}
