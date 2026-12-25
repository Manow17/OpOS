//! SAFEARRAY: an array that knows its dimensions and what lies in it.
//!
//! The descriptor begins 16 bytes into its block: the bytes in front hold
//! the elements' VARTYPE (the last four) or, for objects, their IID. The
//! elements lie in a block of their own. The bounds stand in the descriptor
//! from the last dimension to the first, and the first index is the one that
//! runs fastest.

use crate::element;
use crate::kind::{self, *};
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, E_UNEXPECTED, Guid, IID_IUNKNOWN, S_OK, guid};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bound {
    pub count: u32,
    pub first: i32,
}

/// The descriptor; `dims` bounds follow it.
#[repr(C)]
pub struct SafeArray {
    pub dims: u16,
    pub features: u16,
    /// The bytes of one element.
    pub size: u32,
    pub locks: AtomicU32,
    pub data: *mut u8,
    bounds: [Bound; 0],
}

/// Memory that is not the array's own: on the stack, static, in a structure.
const NOT_OWNED: u16 = 0x1 | 0x2 | 0x4;
const FIXED_SIZE: u16 = 0x10;
const HAS_IID: u16 = 0x40;
const HAS_VARTYPE: u16 = 0x80;
pub const BSTRS: u16 = 0x100;
pub const UNKNOWNS: u16 = 0x200;
pub const DISPATCHES: u16 = 0x400;
pub const VARIANTS: u16 = 0x800;
const VECTOR: u16 = 0x2000;
/// What a copy takes over: what lies in the array, not where it lies.
const CONTENTS: u16 = HAS_IID | HAS_VARTYPE | BSTRS | UNKNOWNS | DISPATCHES | VARIANTS;

const HIDDEN: usize = 16;
const IID_IDISPATCH: Guid = guid("00020400-0000-0000-C000-000000000046");

impl SafeArray {
    /// The bounds, the last dimension's first.
    pub fn bounds(&self) -> &[Bound] {
        // SAFETY: `dims` bounds follow the descriptor.
        unsafe { core::slice::from_raw_parts(self.bounds.as_ptr(), usize::from(self.dims)) }
    }

    fn bounds_mut(&mut self) -> &mut [Bound] {
        // SAFETY: as in `bounds`.
        unsafe { core::slice::from_raw_parts_mut(self.bounds.as_mut_ptr(), usize::from(self.dims)) }
    }

    /// How many elements there are.
    pub fn count(&self) -> usize {
        self.bounds().iter().map(|b| b.count as usize).fold(1, usize::saturating_mul)
    }

    /// The bytes of all elements, if an array can be that large.
    pub fn bytes(&self) -> Result<usize, i32> {
        let bytes = self.count().saturating_mul(self.size as usize);
        if bytes > i32::MAX as usize { Err(E_OUTOFMEMORY) } else { Ok(bytes) }
    }

    pub fn is_locked(&self) -> bool {
        self.locks.load(Ordering::Acquire) != 0
    }

    /// The descriptor of an array with the same contents, still without data.
    pub fn like(&self) -> Result<*mut SafeArray, i32> {
        let new = descriptor(self.dims)?;
        // SAFETY: both descriptors with what lies in front of them.
        unsafe {
            let from = (&raw const *self).byte_sub(HIDDEN) as *const u8;
            core::ptr::copy_nonoverlapping(from, new.byte_sub(HIDDEN).cast(), HIDDEN);
            (*new).features = self.features & CONTENTS;
            (*new).size = self.size;
            (*new).bounds_mut().copy_from_slice(self.bounds());
        }
        Ok(new)
    }

    /// The type in front of the descriptor.
    fn vartype(&self) -> *mut u32 {
        (&raw const *self as *mut u32).wrapping_sub(1)
    }

    fn iid(&self) -> *mut Guid {
        (&raw const *self as *mut Guid).wrapping_byte_sub(HIDDEN)
    }
}

/// An empty descriptor for so many dimensions.
fn descriptor(dims: u16) -> Result<*mut SafeArray, i32> {
    let bytes = HIDDEN + size_of::<SafeArray>() + usize::from(dims) * size_of::<Bound>();
    let block = opos_com::alloc(bytes) as *mut u8;
    if block.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: a new block of that size.
    unsafe {
        block.write_bytes(0, bytes);
        let array = block.add(HIDDEN) as *mut SafeArray;
        (*array).dims = dims;
        Ok(array)
    }
}

/// Zeroed memory for the elements; not null even without any.
fn data(bytes: usize) -> Result<*mut u8, i32> {
    let data = opos_com::alloc(bytes.max(1)) as *mut u8;
    if data.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: a new block of that size.
    unsafe { data.write_bytes(0, bytes) };
    Ok(data)
}

/// An array of `vt` with these bounds, the first dimension's first.
///
/// # Safety
/// `iid` is null or a GUID.
unsafe fn create(vt: u16, bounds: &[Bound], features: u16, iid: *const Guid) -> Result<*mut SafeArray, i32> {
    let size = kind::size(vt).filter(|_| !bounds.is_empty()).ok_or(E_INVALIDARG)?;
    let array = descriptor(u16::try_from(bounds.len()).map_err(|_| E_INVALIDARG)?)?;
    // SAFETY: the new descriptor; the caller's GUID.
    unsafe {
        let a = &mut *array;
        a.size = size as u32;
        a.features = features
            | match vt {
                BSTR => HAS_VARTYPE | BSTRS,
                VARIANT => HAS_VARTYPE | VARIANTS,
                UNKNOWN => HAS_IID | UNKNOWNS,
                DISPATCH => HAS_IID | DISPATCHES,
                _ => HAS_VARTYPE,
            };
        if a.features & HAS_IID == 0 {
            a.vartype().write(u32::from(vt));
        } else {
            let own = if vt == UNKNOWN { IID_IUNKNOWN } else { IID_IDISPATCH };
            a.iid().write(if iid.is_null() { own } else { iid.read_unaligned() });
        }
        for (to, from) in a.bounds_mut().iter_mut().zip(bounds.iter().rev()) {
            *to = *from;
        }
        match a.bytes().and_then(data) {
            Ok(data) => a.data = data,
            Err(e) => {
                free(array);
                return Err(e);
            }
        }
    }
    Ok(array)
}

/// So many elements in one dimension from 0.
pub fn vector(vt: u16, count: u32) -> Result<*mut SafeArray, i32> {
    // SAFETY: no GUID.
    unsafe { create(vt, &[Bound { count, first: 0 }], 0, core::ptr::null()) }
}

/// Frees a descriptor's block.
///
/// # Safety
/// `array` came from [`descriptor`].
unsafe fn free(array: *mut SafeArray) {
    // SAFETY: the caller's word.
    unsafe { opos_com::free(array.byte_sub(HIDDEN).cast()) };
}

/// The caller's array.
///
/// # Safety
/// `a` is null or a SAFEARRAY that lives as long as `'a`.
pub unsafe fn given<'a>(a: *const SafeArray) -> Result<&'a SafeArray, i32> {
    // SAFETY: the caller's word.
    unsafe { a.as_ref() }.ok_or(E_INVALIDARG)
}

pub fn status(result: Result<(), i32>) -> i32 {
    result.err().unwrap_or(S_OK)
}

/// Null for types no array holds, no dimensions, or no memory.
///
/// # Safety
/// `bounds` has `dims` bounds.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayCreate(vt: u16, dims: u32, bounds: *const Bound) -> *mut SafeArray {
    // SAFETY: the caller's word.
    unsafe { SafeArrayCreateEx(vt, dims, bounds, core::ptr::null()) }
}

/// # Safety
/// As [`SafeArrayCreate`]; `iid` is null or, for objects, a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayCreateEx(vt: u16, dims: u32, bounds: *const Bound, iid: *const Guid) -> *mut SafeArray {
    if bounds.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's word.
    unsafe {
        let bounds = core::slice::from_raw_parts(bounds, dims as usize);
        create(vt, bounds, 0, iid).unwrap_or(core::ptr::null_mut())
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SafeArrayCreateVector(vt: u16, first: i32, count: u32) -> *mut SafeArray {
    // SAFETY: no GUID.
    unsafe { SafeArrayCreateVectorEx(vt, first, count, core::ptr::null()) }
}

/// # Safety
/// `iid` as [`SafeArrayCreateEx`] wants it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayCreateVectorEx(vt: u16, first: i32, count: u32, iid: *const Guid) -> *mut SafeArray {
    // SAFETY: the caller's word.
    unsafe { create(vt, &[Bound { count, first }], VECTOR, iid).unwrap_or(core::ptr::null_mut()) }
}

/// A descriptor to fill in by hand.
///
/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayAllocDescriptor(dims: u32, out: *mut *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    unsafe { allocate_descriptor(dims, 0, 0, out) }
}

/// A descriptor to fill in by hand that knows its type.
///
/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayAllocDescriptorEx(vt: u16, dims: u32, out: *mut *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    unsafe { allocate_descriptor(dims, vt, HAS_VARTYPE, out) }
}

/// # Safety
/// `out` is writable.
unsafe fn allocate_descriptor(dims: u32, vt: u16, features: u16, out: *mut *mut SafeArray) -> i32 {
    let Some(dims) = u16::try_from(dims).ok().filter(|&n| n > 0 && !out.is_null()) else { return E_INVALIDARG };
    // SAFETY: the caller's word; the new descriptor.
    status(descriptor(dims).map(|array| unsafe {
        (*array).features = features;
        (*array).vartype().write(u32::from(vt));
        out.write(array);
    }))
}

/// Memory for a descriptor that was filled in by hand.
///
/// # Safety
/// `a` is null or a SAFEARRAY.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayAllocData(a: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { given(a) }.and_then(SafeArray::bytes).and_then(data).map(|data| unsafe { (*a).data = data }))
}

/// # Safety
/// `a` is null or a SAFEARRAY, whose elements are what its features say.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayDestroy(a: *mut SafeArray) -> i32 {
    if a.is_null() {
        return S_OK;
    }
    // SAFETY: the caller's word.
    match unsafe { SafeArrayDestroyData(a) } {
        S_OK => unsafe { SafeArrayDestroyDescriptor(a) },
        e => e,
    }
}

/// Frees what the elements hold and their memory, if it is the array's own.
///
/// # Safety
/// As [`SafeArrayDestroy`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayDestroyData(a: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let Some(array) = a.as_mut() else { return E_INVALIDARG };
        if array.is_locked() {
            return DISP_E_ARRAYISLOCKED;
        }
        if !array.data.is_null() {
            element::clear(array, 0, array.count());
            if array.features & NOT_OWNED == 0 {
                opos_com::free(array.data.cast());
                array.data = core::ptr::null_mut();
            }
        }
    }
    S_OK
}

/// # Safety
/// As [`SafeArrayDestroy`]; its data is gone or not its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayDestroyDescriptor(a: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let Some(array) = a.as_ref() else { return E_INVALIDARG };
        if array.is_locked() {
            return DISP_E_ARRAYISLOCKED;
        }
        if array.features & NOT_OWNED == 0 {
            free(a);
        }
    }
    S_OK
}

/// Gives the last dimension another bound: elements at the end go, or empty
/// ones come. A vector that grows is no vector any more, as on Windows.
///
/// # Safety
/// As [`SafeArrayDestroy`]; `bound` is null or a bound.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayRedim(a: *mut SafeArray, bound: *const Bound) -> i32 {
    // SAFETY: the caller's word; both blocks hold what is copied.
    unsafe {
        let (Some(array), Some(&bound)) = (a.as_mut(), bound.as_ref()) else { return E_INVALIDARG };
        if array.is_locked() || array.features & (FIXED_SIZE | NOT_OWNED) != 0 {
            return DISP_E_ARRAYISLOCKED;
        }
        let (old, before) = (array.bounds()[0], array.count());
        array.bounds_mut()[0] = bound;
        let (after, new) = (array.count(), array.bytes().and_then(data));
        array.bounds_mut()[0] = old;
        let new = match new {
            Ok(new) => new,
            Err(e) => return e,
        };
        if !array.data.is_null() {
            element::clear(array, after.min(before), before);
            core::ptr::copy_nonoverlapping(array.data, new, before.min(after) * array.size as usize);
            opos_com::free(array.data.cast());
        }
        array.bounds_mut()[0] = bound;
        array.data = new;
        if after > before {
            array.features &= !VECTOR;
        }
    }
    S_OK
}

/// # Safety
/// `a` is null or a SAFEARRAY.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetDim(a: *const SafeArray) -> u32 {
    // SAFETY: the caller's word.
    unsafe { given(a) }.map_or(0, |a| u32::from(a.dims))
}

/// # Safety
/// `a` is null or a SAFEARRAY.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetElemsize(a: *const SafeArray) -> u32 {
    // SAFETY: the caller's word.
    unsafe { given(a) }.map_or(0, |a| a.size)
}

/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
unsafe fn bound(a: *const SafeArray, dim: u32, out: *mut i32, value: fn(Bound) -> i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let Ok(array) = given(a) else { return E_INVALIDARG };
        if out.is_null() {
            return E_INVALIDARG;
        }
        // Dimensions count from 1, and lie the other way round.
        let from_end = u32::from(array.dims).checked_sub(dim).filter(|_| dim > 0);
        let Some(bound) = from_end.and_then(|i| array.bounds().get(i as usize)) else { return DISP_E_BADINDEX };
        out.write(value(*bound));
    }
    S_OK
}

/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetLBound(a: *const SafeArray, dim: u32, out: *mut i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { bound(a, dim, out, |b| b.first) }
}

/// The last index, one below the first in an empty dimension.
///
/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetUBound(a: *const SafeArray, dim: u32, out: *mut i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { bound(a, dim, out, |b| b.first.wrapping_add(b.count as i32).wrapping_sub(1)) }
}

/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetVartype(a: *const SafeArray, out: *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let Ok(array) = given(a) else { return E_INVALIDARG };
        let vt = match array.features {
            f if f & HAS_VARTYPE != 0 => array.vartype().read() as u16,
            f if f & BSTRS != 0 => BSTR,
            f if f & VARIANTS != 0 => VARIANT,
            f if f & UNKNOWNS != 0 => UNKNOWN,
            f if f & DISPATCHES != 0 => DISPATCH,
            _ => return E_INVALIDARG,
        };
        if out.is_null() {
            return E_INVALIDARG;
        }
        out.write(vt);
    }
    S_OK
}

/// The interface of an array's objects.
///
/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayGetIID(a: *const SafeArray, out: *mut Guid) -> i32 {
    // SAFETY: the caller's word.
    match unsafe { given(a) } {
        Ok(array) if array.features & HAS_IID != 0 && !out.is_null() => {
            // SAFETY: the caller's word; the IID lies in front.
            unsafe { out.write(array.iid().read()) };
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

/// # Safety
/// `a` is null or a SAFEARRAY; `iid` is null or a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArraySetIID(a: *mut SafeArray, iid: *const Guid) -> i32 {
    // SAFETY: the caller's word.
    match unsafe { given(a) } {
        Ok(array) if array.features & HAS_IID != 0 && !iid.is_null() => {
            // SAFETY: the caller's word; the IID lies in front.
            unsafe { array.iid().write(iid.read_unaligned()) };
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

/// Keeps the array where it is until [`SafeArrayUnlock`].
///
/// # Safety
/// `a` is null or a SAFEARRAY.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayLock(a: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    let Ok(array) = (unsafe { given(a) }) else { return E_INVALIDARG };
    let more = array.locks.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1));
    if more.is_ok() { S_OK } else { E_UNEXPECTED }
}

/// # Safety
/// `a` is null or a SAFEARRAY.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayUnlock(a: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    let Ok(array) = (unsafe { given(a) }) else { return E_INVALIDARG };
    let less = array.locks.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    if less.is_ok() { S_OK } else { E_UNEXPECTED }
}

/// # Safety
/// `a` is null or a SAFEARRAY; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayAccessData(a: *mut SafeArray, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        let status = SafeArrayLock(a);
        if status == S_OK {
            out.write((*a).data);
        }
        status
    }
}

/// # Safety
/// `a` is null or a SAFEARRAY.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SafeArrayUnaccessData(a: *mut SafeArray) -> i32 {
    // SAFETY: the caller's word.
    unsafe { SafeArrayUnlock(a) }
}
