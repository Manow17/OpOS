//! New PROPVARIANTs: of another type, of a VARIANT, of plain values.
//!
//! Measured: a change that fails leaves an empty value; nothing becomes the
//! new type's nothing. Changes to vectors and to times are refused here.

use crate::number::{Whole, real, truth};
use crate::sys::*;
use crate::text::{id, text};
use crate::value::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, Guid, S_FALSE, S_OK};
use opos_shelltext::{to_ansi, wide};

/// The bytes of a GUID.
fn bytes(id: &Guid) -> &[u8] {
    // SAFETY: a GUID is 16 bytes without gaps.
    unsafe { core::slice::from_raw_parts((&raw const *id).cast(), size_of::<Guid>()) }
}

/// `v` as a value of type `vt`.
fn change(v: &Value, vt: u16) -> Result<PropVariant, i32> {
    let bits = match vt {
        EMPTY | NULL => 0,
        I1 => i8::of(v)? as u64,
        UI1 => u8::of(v)?.into(),
        I2 => i16::of(v)? as u64,
        UI2 => u16::of(v)?.into(),
        I4 | INT => i32::of(v)? as u64,
        UI4 | UINT => u32::of(v)?.into(),
        I8 => i64::of(v)? as u64,
        UI8 => u64::of(v)?,
        BOOL => (if truth(v)? { TRUE } else { 0 }) as u64,
        R4 => (real(v)? as f32).to_bits().into(),
        R8 => real(v)?.to_bits(),
        BSTR => bstr(&text(v)?)? as usize as u64,
        LPWSTR => task_string(&text(v)?)? as usize as u64,
        LPSTR => {
            let mut narrow = to_ansi(&text(v)?);
            narrow.push(0);
            task_copy(&narrow)? as usize as u64
        }
        CLSID if matches!(v, Value::Integer(_) | Value::Bool(_) | Value::Real(_)) => return Err(TYPE_E_TYPEMISMATCH),
        CLSID => task_copy(bytes(&id(v)?))? as usize as u64,
        _ => return Err(TYPE_E_TYPEMISMATCH),
    };
    Ok(PropVariant::new(vt, bits))
}

/// # Safety
/// `out` is null or takes a PROPVARIANT, `v` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantChangeType(out: *mut PropVariant, v: *const PropVariant, _flags: u32, vt: u16) -> i32 {
    if out.is_null() || v.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        if (*v).vt == vt {
            return PropVariantCopy(out, v);
        }
        let r = read(&*v).and_then(|v| change(&v, vt));
        out.write(*r.as_ref().unwrap_or(&PropVariant::EMPTY));
        told(r.map(|_| ()))
    }
}

/// VariantToPropVariant: the same value, copied. An array, which would be a
/// vector, and references are refused.
///
/// # Safety
/// `v` is null or valid, `out` is null or takes a PROPVARIANT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToPropVariant(v: *const PropVariant, out: *mut PropVariant) -> i32 {
    if v.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word; a VARIANT of one of these types is the
    // PROPVARIANT of that type.
    unsafe {
        out.write(PropVariant::EMPTY);
        if (*v).vt > UINT { TYPE_E_TYPEMISMATCH } else { PropVariantCopy(out, v) }
    }
}

/// InitVariantFromBuffer: an array of the bytes.
///
/// # Safety
/// `from` has `size` bytes, `out` takes a VARIANT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromBuffer(from: *const u8, size: u32, out: *mut PropVariant) -> i32 {
    // SAFETY: a new array of that size, open while it is written; the
    // caller's word.
    unsafe {
        out.write(PropVariant::EMPTY);
        let array = SafeArrayCreateVector(UI1, 0, size);
        if array.is_null() {
            return E_OUTOFMEMORY;
        }
        let mut data = core::ptr::null_mut();
        let status = SafeArrayAccessData(array, &mut data);
        if status < 0 {
            return status;
        }
        core::ptr::copy_nonoverlapping(from, data, size as usize);
        SafeArrayUnaccessData(array);
        out.write(PropVariant::new(ARRAY | UI1, array as usize as u64));
    }
    S_OK
}

/// Writes a new value, or an empty one.
///
/// # Safety
/// `out` takes a PROPVARIANT.
unsafe fn init(out: *mut PropVariant, new: Result<PropVariant, i32>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { out.write(*new.as_ref().unwrap_or(&PropVariant::EMPTY)) };
    told(new.map(|_| ()))
}

/// # Safety
/// `id` is a GUID, `out` takes a PROPVARIANT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromCLSID(id: *const Guid, out: *mut PropVariant) -> i32 {
    // SAFETY: the caller's word.
    unsafe { init(out, task_copy(bytes(&*id)).map(|new| PropVariant::new(CLSID, new as usize as u64))) }
}

/// # Safety
/// `time` is a FILETIME, `out` takes a PROPVARIANT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromFileTime(time: *const u64, out: *mut PropVariant) -> i32 {
    // SAFETY: the caller's word; a FILETIME may lie on any 4 bytes.
    unsafe { init(out, Ok(PropVariant::new(FILETIME, time.read_unaligned()))) }
}

/// # Safety
/// `list` has `count` strings with a NUL, `out` takes a PROPVARIANT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromStringVector(list: *const *const u16, count: u32, out: *mut PropVariant) -> i32 {
    let copies = |count: usize| -> Result<*mut c_void, i32> {
        let mut new = Vec::with_capacity(count);
        for i in 0..count {
            // SAFETY: the caller's word.
            match task_string(unsafe { wide(list.add(i).read()) }) {
                Ok(s) => new.push(s),
                Err(e) => {
                    // SAFETY: the copies made so far, which nobody else has.
                    new.into_iter().for_each(|s: *mut u16| unsafe { opos_com::free(s.cast()) });
                    return Err(e);
                }
            }
        }
        let all: Vec<u8> = new.iter().flat_map(|s| s.addr().to_le_bytes()).collect();
        task_copy(&all)
    };
    let new = copies(count as usize).map(|list| PropVariant { data: [count.into(), list as usize as u64], ..PropVariant::new(VECTOR | LPWSTR, 0) });
    // SAFETY: the caller's word.
    unsafe { init(out, new) }
}

/// PSCoerceToCanonicalValue: a property without a description has no form
/// of its own; the value stays, S_FALSE.
#[unsafe(no_mangle)]
pub extern "system" fn PSCoerceToCanonicalValue(_key: *const Guid, _v: *mut PropVariant) -> i32 {
    S_FALSE
}
