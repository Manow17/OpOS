//! PROPVARIANT: PropVariantClear, PropVariantCopy, FreePropVariantArray.
//!
//! Measured on Windows 11 for every type (win/tests/c/compropv.c):
//!
//! * PropVariantClear leaves 24 zero bytes, also when it fails; a type it
//!   does not know (STG_E_INVALIDPARAMETER) keeps what it points to. VARIANT
//!   and VT_ILLEGAL are fine and nothing is freed;
//! * PropVariantCopy writes nothing unless all of it worked. An unknown type
//!   is DISP_E_BADVARTYPE; a VARIANT that is not in a vector, and vectors of
//!   some known types, are STG_E_INVALIDPARAMETER;
//! * a vector without elements, or without a pointer to them, is copied as
//!   an empty one; a VT_BYREF as it is, with the same pointer; a BSTR only
//!   to its first NUL;
//! * a CLSID with VT_ARRAY or VT_BYREF cannot be copied, but clearing it
//!   frees what it points to as if it were a plain CLSID.
//!
//! A BSTR is task memory: 4 unused bytes, its length in bytes, the text and
//! a NUL. That and SAFEARRAYs are oleaut32's: its own functions do the work
//! where a program has loaded it. Without it BSTRs are done here, and
//! arrays, which can only have come from there, are TYPE_E_CANTLOADLIBRARY.

use crate::sys::*;
use core::ffi::{CStr, c_void};
use core::ptr::null_mut;
use opos_com::{Face, Unknown};

/// PROPVARIANT: the type and the value, which is a number, a pointer, a
/// count and a pointer, or two pointers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PropVariant {
    vt: u16,
    reserved: [u16; 3],
    first: usize,
    second: usize,
}
const _: () = assert!(size_of::<PropVariant>() == 24);

const EMPTY: PropVariant = PropVariant { vt: 0, reserved: [0; 3], first: 0, second: 0 };

/// BLOB and BSTRBLOB.
#[repr(C)]
struct Blob {
    size: u32,
    data: *mut c_void,
}
const _: () = assert!(size_of::<Blob>() == 16);

/// CLIPDATA; `size` counts the format's 4 bytes too.
#[repr(C)]
struct Clip {
    size: u32,
    format: i32,
    data: *mut c_void,
}
const _: () = assert!(size_of::<Clip>() == 16);

/// VERSIONEDSTREAM.
#[repr(C)]
struct Versioned {
    version: [u8; 16],
    stream: *mut c_void,
}
const _: () = assert!(size_of::<Versioned>() == 24);

/// IRecordInfo's table, as far as it is used.
#[repr(C)]
struct RecordTable {
    unknown: Unknown,
    _init: usize,
    clear: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    copy: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
    _guid: usize,
    _name: usize,
    size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

const VT_VECTOR: u16 = 0x1000;
const VT_ARRAY: u16 = 0x2000;
const VT_BYREF: u16 = 0x4000;
const VT_BYREF_ARRAY: u16 = VT_BYREF | VT_ARRAY;
const VT_ILLEGAL: u16 = 0xFFFF;
/// The type without VT_VECTOR, VT_ARRAY, VT_BYREF.
const VT_TYPEMASK: u16 = 0x0FFF;

const VT_CLSID: u16 = 72;

/// What stands in a value or in an element of a vector.
#[derive(Clone, Copy)]
enum Item {
    /// So many bytes that own nothing.
    Plain(usize),
    /// A pointer to a string of bytes, of units, a BSTR.
    Bytes,
    Units,
    Bstr,
    /// The structs of these names.
    Blob,
    Clip,
    Variant,
}

/// What a PROPVARIANT's type makes of its value.
enum Shape {
    /// Nothing to copy but the value itself, nothing to free.
    Value,
    One(Item),
    /// A Blob that may not lack its data.
    FullBlob,
    /// A pointer to one item.
    Boxed(Item),
    Vector(Item),
    Object,
    Versioned,
    Record,
    Array,
    /// Is not copied (with this error); clearing it is fine.
    Uncopied(i32),
    /// Neither, and this is the copy's error.
    Unknown(i32),
}

/// What a vector of `vt` has for elements.
fn element(vt: u16) -> Option<Item> {
    Some(match vt {
        16 | 17 => Item::Plain(1),              // I1, UI1
        2 | 11 | 18 => Item::Plain(2),          // I2, BOOL, UI2
        3 | 4 | 10 | 19 => Item::Plain(4),      // I4, R4, ERROR, UI4
        5..=7 | 20 | 21 | 64 => Item::Plain(8), // R8, CY, DATE, I8, UI8, FILETIME
        VT_CLSID => Item::Plain(16),
        8 => Item::Bstr,
        12 => Item::Variant,
        30 => Item::Bytes,         // LPSTR
        31 => Item::Units,         // LPWSTR
        71 => Item::Clip,          // CF
        VT_TYPEMASK => Item::Blob, // BSTR_BLOB
        _ => return None,
    })
}

fn shape(vt: u16) -> Shape {
    let base = vt & VT_TYPEMASK;
    let in_variant = matches!(base, 2..=14 | 16..=23 | 36);
    match vt - base {
        0 => match base {
            0..=7 | 10 | 11 | 14 | 16..=23 | 64 => Shape::Value,
            9 | 13 | 66..=69 => Shape::Object, // DISPATCH, UNKNOWN, STREAM, STORAGE, STREAMED_OBJECT, STORED_OBJECT
            8 => Shape::One(Item::Bstr),
            12 => Shape::Uncopied(STG_E_INVALIDPARAMETER),
            30 => Shape::One(Item::Bytes),
            31 => Shape::One(Item::Units),
            36 => Shape::Record,
            65 | 70 => Shape::FullBlob, // BLOB, BLOB_OBJECT
            71 => Shape::Boxed(Item::Clip),
            VT_CLSID => Shape::Boxed(Item::Plain(16)),
            73 => Shape::Versioned,
            VT_TYPEMASK => Shape::One(Item::Blob),
            _ => Shape::Unknown(DISP_E_BADVARTYPE),
        },
        VT_VECTOR => match (element(base), base) {
            (Some(item), _) => Shape::Vector(item),
            (_, 0 | 1 | 65..=70 | 73) => Shape::Unknown(STG_E_INVALIDPARAMETER),
            _ => Shape::Unknown(DISP_E_BADVARTYPE),
        },
        VT_ARRAY if in_variant => Shape::Array,
        VT_BYREF | VT_BYREF_ARRAY if in_variant => Shape::Value,
        _ if vt == VT_ILLEGAL => Shape::Uncopied(DISP_E_BADVARTYPE),
        _ => Shape::Unknown(DISP_E_BADVARTYPE),
    }
}

impl Item {
    fn size(self) -> usize {
        match self {
            Item::Plain(n) => n,
            Item::Bytes | Item::Units | Item::Bstr => size_of::<usize>(),
            Item::Blob => size_of::<Blob>(),
            Item::Clip => size_of::<Clip>(),
            Item::Variant => size_of::<PropVariant>(),
        }
    }

    /// Copies the item at `from` and all it owns to `to`; after an error
    /// nothing of the copy is left to free.
    unsafe fn copy(self, from: *const c_void, to: *mut c_void) -> Result<(), i32> {
        // SAFETY: the caller's item, whose pointers are good for what the
        // type and the sizes in it say.
        unsafe {
            match self {
                Item::Plain(n) => to.copy_from_nonoverlapping(from, n),
                Item::Bytes => {
                    let s = from.cast::<*const u8>().read();
                    let n = if s.is_null() { 0 } else { CStr::from_ptr(s.cast()).count_bytes() + 1 };
                    to.cast::<*mut c_void>().write(duplicate(s.cast(), n)?);
                }
                Item::Units => {
                    let s = from.cast::<*const u16>().read();
                    let n = if s.is_null() { 0 } else { wide(s).len() + 1 };
                    to.cast::<*mut c_void>().write(duplicate(s.cast(), 2 * n)?);
                }
                Item::Bstr => to.cast::<*mut u16>().write(copy_bstr(from.cast::<*const u16>().read())?),
                Item::Blob => {
                    let Blob { size, data } = from.cast::<Blob>().read();
                    let size = if data.is_null() { 0 } else { size };
                    to.cast::<Blob>().write(Blob { size, data: duplicate(data, size as usize)? });
                }
                Item::Clip => {
                    let Clip { size, format, data } = from.cast::<Clip>().read();
                    if data.is_null() && size > 4 {
                        return Err(STG_E_INVALIDPARAMETER);
                    }
                    to.cast::<Clip>().write(Clip { size, format, data: duplicate(data, size.saturating_sub(4) as usize)? });
                }
                Item::Variant => to.cast::<PropVariant>().write(copy(&from.cast::<PropVariant>().read())?),
            }
        }
        Ok(())
    }

    /// Frees what the item at `p` owns.
    unsafe fn free(self, p: *mut c_void) -> Result<(), i32> {
        // SAFETY: as in `copy`.
        unsafe {
            match self {
                Item::Plain(_) => {}
                Item::Bytes | Item::Units => opos_com::free(p.cast::<*mut c_void>().read()),
                Item::Bstr => free_bstr(p.cast::<*mut u16>().read()),
                Item::Blob => opos_com::free((*p.cast::<Blob>()).data),
                Item::Clip => opos_com::free((*p.cast::<Clip>()).data),
                Item::Variant => return free(&p.cast::<PropVariant>().read()),
            }
        }
        Ok(())
    }

    /// Frees `n` items and then their block; the last error counts.
    unsafe fn free_all(self, p: *mut c_void, n: usize) -> Result<(), i32> {
        let mut all = Ok(());
        // SAFETY: as in `copy`.
        unsafe {
            if !p.is_null() {
                for i in 0..n {
                    all = self.free(p.byte_add(i * self.size())).and(all);
                }
            }
            opos_com::free(p);
        }
        all
    }

    /// A new block with copies of the `n` items at `from`; null for null.
    unsafe fn copy_all(self, from: *const c_void, n: usize) -> Result<*mut c_void, i32> {
        if from.is_null() {
            return Ok(null_mut());
        }
        let to = block(n * self.size())?;
        for i in 0..n {
            let at = i * self.size();
            // SAFETY: as in `copy`; the new block holds `n` items, of which
            // `i` are written.
            unsafe {
                if let Err(e) = self.copy(from.byte_add(at), to.byte_add(at)) {
                    _ = self.free_all(to, i);
                    return Err(e);
                }
            }
        }
        Ok(to)
    }
}

/// New task memory.
fn block(n: usize) -> Result<*mut c_void, i32> {
    let p = opos_com::alloc(n);
    if p.is_null() { Err(STG_E_INSUFFICIENTMEMORY) } else { Ok(p) }
}

/// The `n` bytes at `p` in new task memory; null for null.
unsafe fn duplicate(p: *const c_void, n: usize) -> Result<*mut c_void, i32> {
    if p.is_null() {
        return Ok(null_mut());
    }
    let new = block(n)?;
    // SAFETY: the caller's bytes, and as many new ones.
    unsafe { new.copy_from_nonoverlapping(p, n) };
    Ok(new)
}

// ----------------------------------------------------------- oleaut32 ----

/// A function of oleaut32, if that is loaded.
fn automation(name: &CStr) -> Option<usize> {
    // SAFETY: NUL-terminated names.
    let f = unsafe {
        let module = GetModuleHandleW(wide_z("oleaut32.dll").as_ptr());
        if module == 0 { 0 } else { GetProcAddress(module, name.as_ptr().cast()) }
    };
    (f != 0).then_some(f)
}

/// A copy of a BSTR, up to its first NUL.
unsafe fn copy_bstr(s: *const u16) -> Result<*mut u16, i32> {
    if s.is_null() {
        return Ok(null_mut());
    }
    // SAFETY: a BSTR ends with a NUL. The function is SysAllocString.
    unsafe {
        if let Some(f) = automation(c"SysAllocString") {
            let new = core::mem::transmute::<usize, unsafe extern "system" fn(*const u16) -> *mut u16>(f)(s);
            return if new.is_null() { Err(STG_E_INSUFFICIENTMEMORY) } else { Ok(new) };
        }
        let units = wide(s).len();
        let new = block(8 + 2 * units + 2)?.cast::<u32>();
        new.write(0);
        new.add(1).write(2 * units as u32);
        let text = new.add(2).cast::<u16>();
        text.copy_from_nonoverlapping(s, units + 1);
        Ok(text)
    }
}

unsafe fn free_bstr(s: *mut u16) {
    if s.is_null() {
        return;
    }
    // SAFETY: the caller gives the BSTR up. The function is SysFreeString.
    unsafe {
        match automation(c"SysFreeString") {
            Some(f) => core::mem::transmute::<usize, unsafe extern "system" fn(*mut u16)>(f)(s),
            None => opos_com::free(s.byte_sub(8).cast()),
        }
    }
}

unsafe fn copy_array(a: *const c_void) -> Result<*mut c_void, i32> {
    let mut new = null_mut();
    if !a.is_null() {
        let f = automation(c"SafeArrayCopy").ok_or(TYPE_E_CANTLOADLIBRARY)?;
        // SAFETY: the function is SafeArrayCopy, the array the caller's.
        check(unsafe { core::mem::transmute::<usize, unsafe extern "system" fn(*const c_void, *mut *mut c_void) -> i32>(f)(a, &mut new) })?;
    }
    Ok(new)
}

unsafe fn free_array(a: *mut c_void) -> Result<(), i32> {
    if a.is_null() {
        return Ok(());
    }
    let f = automation(c"SafeArrayDestroy").ok_or(TYPE_E_CANTLOADLIBRARY)?;
    // SAFETY: the function is SafeArrayDestroy, and the caller gives the
    // array up.
    check(unsafe { core::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> i32>(f)(a) })
}

fn check(status: i32) -> Result<(), i32> {
    if status < 0 { Err(status) } else { Ok(()) }
}

// ------------------------------------------------------------- whole ----

/// The table of the interface at `p`.
unsafe fn table<V>(p: *mut c_void) -> &'static V {
    // SAFETY: an interface pointer points to a pointer to its table.
    unsafe { (*p.cast::<Face<V>>()).table }
}

unsafe fn add_ref(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: the program's object.
        unsafe { (table::<Unknown>(p).add_ref)(p) };
    }
}

unsafe fn release(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: the program's object, and a reference that it gives up.
        unsafe { (table::<Unknown>(p).release)(p) };
    }
}

/// A copy with everything it owns. The object's calls are Windows's.
unsafe fn copy(from: &PropVariant) -> Result<PropVariant, i32> {
    let mut to = *from;
    let (first, second) = (from.first as *mut c_void, from.second as *mut c_void);
    // SAFETY: the caller's PROPVARIANT is what its type says.
    unsafe {
        match shape(from.vt) {
            Shape::Value => {}
            Shape::FullBlob if from.first as u32 != 0 && second.is_null() => return Err(STG_E_INVALIDPARAMETER),
            Shape::FullBlob => Item::Blob.copy((&raw const from.first).cast(), (&raw mut to.first).cast())?,
            Shape::One(Item::Blob) if second.is_null() => {}
            Shape::One(item) => item.copy((&raw const from.first).cast(), (&raw mut to.first).cast())?,
            Shape::Boxed(item) => to.first = item.copy_all(first, 1)? as usize,
            Shape::Vector(_) if from.first as u32 == 0 || second.is_null() => (to.first, to.second) = (from.first >> 32 << 32, 0),
            Shape::Vector(item) => to.second = item.copy_all(second, from.first as u32 as usize)? as usize,
            Shape::Object => add_ref(first),
            Shape::Versioned => {
                to.first = duplicate(first, size_of::<Versioned>())? as usize;
                if !first.is_null() {
                    add_ref((*first.cast::<Versioned>()).stream);
                }
            }
            Shape::Record => {
                if !first.is_null() {
                    to.first = copy_record(first, second)? as usize;
                }
                add_ref(second);
            }
            Shape::Array => to.first = copy_array(first)? as usize,
            Shape::Uncopied(e) | Shape::Unknown(e) => return Err(e),
        }
    }
    Ok(to)
}

/// A copy of a record, made by its IRecordInfo.
unsafe fn copy_record(record: *mut c_void, info: *mut c_void) -> Result<*mut c_void, i32> {
    if info.is_null() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the program's record and what knows about it.
    unsafe {
        let t = table::<RecordTable>(info);
        let mut size = 0;
        check((t.size)(info, &mut size))?;
        let new = block(size as usize)?;
        new.write_bytes(0, size as usize);
        check((t.copy)(info, record, new)).inspect_err(|_| opos_com::free(new))?;
        Ok(new)
    }
}

/// Frees everything a PROPVARIANT owns.
unsafe fn free(v: &PropVariant) -> Result<(), i32> {
    let (first, second) = (v.first as *mut c_void, v.second as *mut c_void);
    // SAFETY: the caller's PROPVARIANT is what its type says.
    unsafe {
        match shape(v.vt) {
            Shape::Value | Shape::Uncopied(_) => {}
            Shape::FullBlob => opos_com::free(second),
            Shape::One(item) => item.free((&raw const v.first).cast_mut().cast())?,
            Shape::Boxed(item) => item.free_all(first, 1)?,
            Shape::Vector(item) => item.free_all(second, v.first as u32 as usize)?,
            Shape::Object => release(first),
            Shape::Versioned => {
                if !first.is_null() {
                    release((*first.cast::<Versioned>()).stream);
                    opos_com::free(first);
                }
            }
            Shape::Record => {
                if !first.is_null() && !second.is_null() {
                    (table::<RecordTable>(second).clear)(second, first);
                    opos_com::free(first);
                }
                release(second);
            }
            Shape::Array => free_array(first)?,
            Shape::Unknown(_) if v.vt & VT_TYPEMASK == VT_CLSID && v.vt & !VT_TYPEMASK & !VT_BYREF_ARRAY == 0 => opos_com::free(first),
            Shape::Unknown(_) => return Err(STG_E_INVALIDPARAMETER),
        }
    }
    Ok(())
}

/// PropVariantClear.
///
/// # Safety
/// `v` is null or a PROPVARIANT that owns what its type says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantClear(v: *mut PropVariant) -> i32 {
    if v.is_null() {
        return S_OK;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let old = v.read();
        (*v).vt = 0; // for a Release that looks at it
        let result = free(&old);
        v.write(EMPTY);
        result.err().unwrap_or(S_OK)
    }
}

/// PropVariantCopy: what `to` had before is not freed.
///
/// # Safety
/// `from` is null or a PROPVARIANT that is what its type says; `to` is null
/// or takes one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantCopy(to: *mut PropVariant, from: *const PropVariant) -> i32 {
    if to.is_null() || from.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        match copy(&from.read()) {
            Ok(new) => to.write(new),
            Err(e) => return e,
        }
    }
    S_OK
}

/// FreePropVariantArray: clears all of them, whatever fails.
///
/// # Safety
/// `v` points to `n` PROPVARIANTs as for PropVariantClear, or is null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreePropVariantArray(n: u32, v: *mut PropVariant) -> i32 {
    if v.is_null() && n != 0 {
        return E_INVALIDARG;
    }
    let mut status = S_OK;
    for i in 0..n as usize {
        // SAFETY: the caller's contract.
        if unsafe { PropVariantClear(v.add(i)) } < 0 {
            status = STG_E_INVALIDPARAMETER;
        }
    }
    status
}
