//! VARIANT: a value with its type.
//!
//! Measured on Windows: VariantClear leaves the value's bits, only the type
//! goes; a conversion that fails leaves the target as it was; NULL becomes
//! only NULL, an error only an error. OpOS converts neither DECIMAL nor what
//! an object's default property says: both are a mismatch.

use crate::array;
use crate::kind::{self, *};
use crate::value::{self, Place, Value};
use crate::{bstr, element};
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, Guid, S_OK, Unknown, guid};

/// A VARIANT. A DECIMAL covers all but `vt` of the first 16 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Variant {
    pub vt: u16,
    pub reserved: [u16; 3],
    pub data: [u64; 2],
}

const VARIANT_REF: u16 = VARIANT | BYREF;
const BYTES: u16 = ARRAY | UI1;
const LOCALE_USER_DEFAULT: u32 = 0x400;
const VARIANT_ALPHABOOL: u16 = 2;
const VARIANT_LOCALBOOL: u16 = 16;

impl Variant {
    pub const EMPTY: Self = Self { vt: EMPTY, reserved: [0; 3], data: [0; 2] };

    pub fn new(vt: u16, bits: u64) -> Self {
        Self { vt, reserved: [0; 3], data: [bits, 0] }
    }

    fn pointer<T>(&self) -> *mut T {
        self.data[0] as usize as *mut T
    }
}

/// An object's IUnknown.
///
/// # Safety
/// `object` points to a living COM object.
pub unsafe fn unknown<'a>(object: *mut c_void) -> &'a Unknown {
    // SAFETY: the caller's word: the first word is the table, and every
    // table begins with IUnknown's.
    unsafe { &**(object as *const *const Unknown) }
}

/// Holds an object once more, if there is one.
///
/// # Safety
/// `object` is null or a living COM object.
pub unsafe fn hold(object: *mut c_void) {
    if !object.is_null() {
        // SAFETY: the caller's word.
        unsafe { (unknown(object).add_ref)(object) };
    }
}

/// Lets an object go, if there is one.
///
/// # Safety
/// `object` is null or a COM object the caller holds.
pub unsafe fn release(object: *mut c_void) {
    if !object.is_null() {
        // SAFETY: the caller's word.
        unsafe { (unknown(object).release)(object) };
    }
}

/// Frees what the variant holds and makes it EMPTY.
///
/// # Safety
/// `v` holds what its type says.
pub unsafe fn clear(v: &mut Variant) -> i32 {
    if !kind::is_variant(v.vt) {
        return DISP_E_BADVARTYPE;
    }
    // SAFETY: the caller's word; what a reference points to is not ours.
    unsafe {
        match v.vt {
            vt if vt & BYREF != 0 => {}
            vt if vt & ARRAY != 0 => {
                let status = array::SafeArrayDestroy(v.pointer());
                if status != S_OK {
                    return status;
                }
            }
            BSTR => bstr::SysFreeString(v.pointer()),
            DISPATCH | UNKNOWN => release(v.pointer()),
            _ => {}
        }
    }
    v.vt = EMPTY;
    S_OK
}

/// A copy that holds everything itself; references stay references.
///
/// # Safety
/// `v` holds what its type says.
pub unsafe fn copy(v: &Variant) -> Result<Variant, i32> {
    if !kind::is_variant(v.vt) {
        return Err(DISP_E_BADVARTYPE);
    }
    let mut new = *v;
    // SAFETY: the caller's word.
    unsafe {
        match v.vt {
            vt if vt & BYREF != 0 => {}
            vt if vt & ARRAY != 0 => new.data[0] = element::copy_array(v.pointer())? as usize as u64,
            BSTR => new.data[0] = bstr::copy(v.pointer())? as usize as u64,
            DISPATCH | UNKNOWN => hold(v.pointer()),
            _ => {}
        }
    }
    Ok(new)
}

/// What a reference points to, still held by its owner; a variant that is no
/// reference as it is.
///
/// # Safety
/// `v` holds what its type says.
unsafe fn target(v: &Variant) -> Result<Variant, i32> {
    if !kind::is_variant(v.vt) {
        return Err(DISP_E_BADVARTYPE);
    }
    if v.vt & BYREF == 0 {
        return Ok(*v);
    }
    let (from, vt) = (v.pointer::<u8>(), v.vt & !BYREF);
    if from.is_null() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word: a value of the type lies there.
    unsafe {
        if v.vt == VARIANT_REF {
            let inner = (from as *const Variant).read_unaligned();
            // One step only.
            return if inner.vt == VARIANT_REF { Err(E_INVALIDARG) } else { target(&inner) };
        }
        let mut new = Variant::EMPTY;
        // An array's reference points to the pointer to the array.
        let size = if vt & ARRAY != 0 { size_of::<usize>() } else { kind::size(vt).ok_or(DISP_E_BADVARTYPE)? };
        if vt == DECIMAL {
            core::ptr::copy_nonoverlapping(from, (&raw mut new).cast(), size);
        } else {
            core::ptr::copy_nonoverlapping(from, (&raw mut new.data).cast(), size);
        }
        new.vt = vt;
        Ok(new)
    }
}

/// Clears `to` and puts the new value there.
///
/// # Safety
/// `to` holds what its type says.
unsafe fn replace(to: *mut Variant, new: Result<Variant, i32>) -> i32 {
    let mut new = match new {
        Ok(new) => new,
        Err(e) => return e,
    };
    // SAFETY: the caller's word.
    unsafe {
        let status = clear(&mut *to);
        if status == S_OK {
            to.write(new);
        } else {
            clear(&mut new);
        }
        status
    }
}

/// # Safety
/// `v` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantInit(v: *mut Variant) {
    // SAFETY: the caller's word.
    unsafe { v.write(Variant::EMPTY) };
}

/// # Safety
/// `v` is an initialized VARIANT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantClear(v: *mut Variant) -> i32 {
    // SAFETY: the caller's word.
    unsafe { clear(&mut *v) }
}

/// # Safety
/// `to` and `from` are initialized VARIANTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantCopy(to: *mut Variant, from: *const Variant) -> i32 {
    if to.cast_const() == from {
        return S_OK;
    }
    // SAFETY: the caller's word.
    unsafe { replace(to, copy(&*from)) }
}

/// Copies the value a reference points to.
///
/// # Safety
/// As [`VariantCopy`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantCopyInd(to: *mut Variant, from: *const Variant) -> i32 {
    // SAFETY: the caller's word.
    unsafe { replace(to, target(&*from).and_then(|v| copy(&v))) }
}

/// # Safety
/// As [`VariantCopy`]; both may be the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantChangeType(to: *mut Variant, from: *const Variant, flags: u16, vt: u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { VariantChangeTypeEx(to, from, LOCALE_USER_DEFAULT, flags, vt) }
}

/// # Safety
/// As [`VariantChangeType`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantChangeTypeEx(to: *mut Variant, from: *const Variant, lcid: u32, flags: u16, vt: u16) -> i32 {
    let place = Place { lcid, words: flags & (VARIANT_ALPHABOOL | VARIANT_LOCALBOOL) != 0, flags: 0 };
    // SAFETY: the caller's word.
    unsafe { replace(to, change(&*from, vt, &place)) }
}

/// The value as a new variant of type `vt`.
///
/// # Safety
/// `v` holds what its type says.
pub unsafe fn change(v: &Variant, vt: u16, place: &Place) -> Result<Variant, i32> {
    if !kind::is_variant(vt) {
        return Err(DISP_E_BADVARTYPE);
    }
    // SAFETY: the caller's word.
    let v = unsafe { target(v)? };
    // SAFETY: as above; `v` lives until the end.
    unsafe {
        match (v.vt, vt) {
            (_, VARIANT) => Err(DISP_E_TYPEMISMATCH),
            (_, vt) if vt & BYREF != 0 => Err(DISP_E_TYPEMISMATCH),
            // A null string becomes an empty one, below.
            (from, to) if from == to && to != BSTR => copy(&v),
            (NULL | ERROR, _) => Err(DISP_E_TYPEMISMATCH),
            (_, EMPTY | NULL) => Ok(Variant::new(vt, 0)),
            (BSTR, BYTES) => element::from_string(v.pointer()).map(|a| Variant::new(BYTES, a as usize as u64)),
            (BYTES, BSTR) => element::to_string(v.pointer()).map(|s| Variant::new(BSTR, s as usize as u64)),
            (UNKNOWN | DISPATCH, UNKNOWN | DISPATCH) => ask(v.pointer(), vt),
            (EMPTY, BSTR) => simple(&Value::Text(alloc::vec::Vec::new()), BSTR, vt, place),
            (EMPTY, _) => simple(&Value::Int(0), I4, vt, place),
            (from, _) => simple(&value::read(from, v.data[0]).ok_or(DISP_E_TYPEMISMATCH)?, from, vt, place),
        }
    }
}

fn simple(value: &Value, from: u16, vt: u16, place: &Place) -> Result<Variant, i32> {
    let value = value::convert(value, from, vt, place)?;
    Ok(Variant::new(vt, value::bits(vt, &value)?))
}

/// The object as an IUnknown or an IDispatch.
///
/// # Safety
/// `object` is null or a living COM object.
unsafe fn ask(object: *mut c_void, vt: u16) -> Result<Variant, i32> {
    const IID_IDISPATCH: Guid = guid("00020400-0000-0000-C000-000000000046");
    let mut new = core::ptr::null_mut();
    if !object.is_null() {
        let iid = if vt == DISPATCH { IID_IDISPATCH } else { opos_com::IID_IUNKNOWN };
        // SAFETY: the caller's word.
        let status = unsafe { (unknown(object).query)(object, &iid, &mut new) };
        if status < 0 {
            return Err(status);
        }
    }
    Ok(Variant::new(vt, new as usize as u64))
}
