//! What lies in a SAFEARRAY: elements that hold strings, objects or
//! variants, one by one and all together, and arrays as a whole: copies, and
//! arrays of bytes as strings.

use crate::array::{self, BSTRS, DISPATCHES, SafeArray, UNKNOWNS, VARIANTS, given, status};
use crate::bstr;
use crate::kind::{DISP_E_BADINDEX, DISP_E_TYPEMISMATCH, UI1};
use crate::variant::{self, Variant};
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, S_OK};

/// How elements are copied and freed.
enum Element {
    Text,
    Object,
    Variant,
    Plain,
}

fn element(a: &SafeArray) -> Element {
    match a.features {
        f if f & BSTRS != 0 => Element::Text,
        f if f & (UNKNOWNS | DISPATCHES) != 0 => Element::Object,
        f if f & VARIANTS != 0 => Element::Variant,
        _ => Element::Plain,
    }
}

/// Frees what the elements from `from` up to `to` hold and leaves zeros.
///
/// # Safety
/// The elements lie in the array and are what its features say.
pub unsafe fn clear(a: &SafeArray, from: usize, to: usize) {
    let size = a.size as usize;
    // SAFETY: the caller's word.
    unsafe {
        let first = a.data.add(from * size);
        for i in 0..to - from {
            let at = first.add(i * size);
            match element(a) {
                Element::Text => bstr::SysFreeString((at as *const *mut u16).read_unaligned()),
                Element::Object => variant::release((at as *const *mut c_void).read_unaligned()),
                Element::Variant => _ = variant::clear(&mut *(at as *mut Variant)),
                Element::Plain => break,
            }
        }
        first.write_bytes(0, (to - from) * size);
    }
}

/// Copies one element, with what it holds, to memory that holds nothing.
///
/// # Safety
/// `from` is an element of `a`, `to` has room for one.
unsafe fn copy(a: &SafeArray, from: *const u8, to: *mut u8) -> Result<(), i32> {
    // SAFETY: the caller's word.
    unsafe {
        match element(a) {
            Element::Text => {
                let new = bstr::copy((from as *const *const u16).read_unaligned())?;
                (to as *mut *mut u16).write_unaligned(new);
            }
            Element::Object => {
                let object = (from as *const *mut c_void).read_unaligned();
                variant::hold(object);
                (to as *mut *mut c_void).write_unaligned(object);
            }
            Element::Variant => {
                let new = variant::copy(&(from as *const Variant).read_unaligned())?;
                (to as *mut Variant).write_unaligned(new);
            }
            Element::Plain => core::ptr::copy_nonoverlapping(from, to, a.size as usize),
        }
    }
    Ok(())
}

/// Copies all elements to memory that holds nothing: zeros where one fails.
///
/// # Safety
/// `to` has room for as many zeroed elements as `a` has.
unsafe fn copy_all(a: &SafeArray, to: *mut u8) -> Result<(), i32> {
    let (count, size) = (a.count(), a.size as usize);
    if a.data.is_null() {
        return Ok(());
    }
    // SAFETY: the caller's word.
    unsafe {
        if matches!(element(a), Element::Plain) {
            core::ptr::copy_nonoverlapping(a.data, to, count * size);
            return Ok(());
        }
        (0..count).try_for_each(|i| copy(a, a.data.add(i * size), to.add(i * size)))
    }
}

/// A copy of the array; none of none.
///
/// # Safety
/// `a` is null or a SAFEARRAY.
pub unsafe fn copy_array(a: *const SafeArray) -> Result<*mut SafeArray, i32> {
    // SAFETY: the caller's word; the new array is not known to anyone yet.
    unsafe {
        let Some(from) = a.as_ref() else { return Ok(core::ptr::null_mut()) };
        let new = from.like()?;
        let made = match array::SafeArrayAllocData(new) {
            S_OK => copy_all(from, (*new).data),
            e => Err(e),
        };
        match made {
            Ok(()) => Ok(new),
            Err(e) => {
                array::SafeArrayDestroy(new);
                Err(e)
            }
        }
    }
}

/// Where the element with these indices lies, the first dimension's first.
///
/// # Safety
/// `indices` is null or has one index for each dimension.
unsafe fn find(a: &SafeArray, indices: *const i32) -> Result<*mut u8, i32> {
    if indices.is_null() || a.data.is_null() {
        return Err(E_INVALIDARG);
    }
    let (mut at, mut step) = (0, a.size as usize);
    for (i, bound) in a.bounds().iter().rev().enumerate() {
        // SAFETY: the caller's word.
        let index = i64::from(unsafe { indices.add(i).read() }) - i64::from(bound.first);
        if index < 0 || index >= i64::from(bound.count) {
            return Err(DISP_E_BADINDEX);
        }
        at += index as usize * step;
        step *= bound.count as usize;
    }
    // SAFETY: every index is within its bounds, so the sum is within the data.
    Ok(unsafe { a.data.add(at) })
}

/// # Safety
/// `a` is null or a SAFEARRAY; `indices` is null or has one index for each
/// dimension; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayPtrOfIndex(a: *mut SafeArray, indices: *const i32, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    status(unsafe { given(a) }.and_then(|a| unsafe { find(a, indices) }).map(|at| unsafe { out.write(at) }))
}

/// Copies an element out; what `out` held is not freed. A string that is
/// not there comes out as an empty one, as on Windows.
///
/// # Safety
/// As [`SafeArrayPtrOfIndex`]; `out` has room for an element.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetElement(a: *mut SafeArray, indices: *const i32, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    status(unsafe { given(a) }.and_then(|a| unsafe {
        let from = find(a, indices)?;
        if matches!(element(a), Element::Text) && (from as *const *const u16).read_unaligned().is_null() {
            let empty = bstr::new(&[]);
            (out as *mut *mut u16).write_unaligned(empty);
            return if empty.is_null() { Err(E_OUTOFMEMORY) } else { Ok(()) };
        }
        copy(a, from, out)
    }))
}

/// Copies an element in, in place of the old one. Strings and objects are
/// given themselves, everything else by a pointer.
///
/// # Safety
/// As [`SafeArrayPtrOfIndex`]; `from` is what the array's type wants.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayPutElement(a: *mut SafeArray, indices: *const i32, from: *const u8) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { given(a) }.and_then(|a| unsafe { put(a, find(a, indices)?, from) }))
}

/// # Safety
/// `at` is an element of `a`; `from` as [`SafeArrayPutElement`] says.
unsafe fn put(a: &SafeArray, at: *mut u8, from: *const u8) -> Result<(), i32> {
    let itself = matches!(element(a), Element::Text | Element::Object);
    if from.is_null() && !itself {
        return Err(E_INVALIDARG);
    }
    let from = if itself { (&raw const from).cast::<u8>() } else { from };
    // SAFETY: the caller's word. The new element is made before the old one
    // goes: it may come from there.
    unsafe {
        if matches!(element(a), Element::Plain) {
            return copy(a, from, at);
        }
        let mut new = Variant::EMPTY;
        copy(a, from, (&raw mut new).cast())?;
        let index = at.offset_from(a.data) as usize / a.size as usize;
        clear(a, index, index + 1);
        core::ptr::copy_nonoverlapping((&raw const new).cast(), at, a.size as usize);
    }
    Ok(())
}

/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayCopy(a: *mut SafeArray, out: *mut *mut SafeArray) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        out.write(core::ptr::null_mut());
        status(copy_array(a).map(|new| out.write(new)))
    }
}

/// Copies the elements to an array of the same shape, in place of its own.
/// Neither the first indices nor the types are compared.
///
/// # Safety
/// `from` and `to` are null or SAFEARRAYs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayCopyData(from: *mut SafeArray, to: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let (Ok(from), Ok(to)) = (given(from), given(to)) else { return E_INVALIDARG };
        let same = from.size == to.size && from.dims == to.dims && !to.data.is_null();
        let mut bounds = from.bounds().iter().zip(to.bounds());
        if !same || !bounds.all(|(a, b)| a.count == b.count) {
            return E_INVALIDARG;
        }
        // Another kind of contents would later be freed as what it is not.
        if core::mem::discriminant(&element(from)) != core::mem::discriminant(&element(to)) {
            return E_INVALIDARG;
        }
        if !core::ptr::eq(from, to) {
            clear(to, 0, to.count());
            return status(copy_all(from, to.data));
        }
    }
    S_OK
}

/// An array of a string's bytes; empty for a null string.
///
/// # Safety
/// `s` is null or a BSTR.
pub unsafe fn from_string(s: *const u16) -> Result<*mut SafeArray, i32> {
    // SAFETY: the caller's word.
    let bytes = unsafe { bstr::SysStringByteLen(s) };
    let array = array::vector(UI1, bytes)?;
    // SAFETY: the new array has so many bytes.
    unsafe { core::ptr::copy(s as *const u8, (*array).data, bytes as usize) };
    Ok(array)
}

/// A string of an array's bytes.
///
/// # Safety
/// `a` is null or a SAFEARRAY.
pub unsafe fn to_string(a: *const SafeArray) -> Result<*mut u16, i32> {
    // SAFETY: the caller's word.
    unsafe {
        let Some(array) = a.as_ref() else { return Ok(core::ptr::null_mut()) };
        if array.dims != 1 || array.size != 1 {
            return Err(DISP_E_TYPEMISMATCH);
        }
        let new = bstr::from_bytes(array.data, array.count());
        if new.is_null() { Err(E_OUTOFMEMORY) } else { Ok(new) }
    }
}

/// # Safety
/// `s` is null or a BSTR; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VectorFromBstr(s: *const u16, out: *mut *mut SafeArray) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { status(from_string(s).map(|a| out.write(a))) }
}

/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BstrFromVector(a: *mut SafeArray, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        out.write(core::ptr::null_mut());
        status(to_string(a).map(|s| out.write(s)))
    }
}
