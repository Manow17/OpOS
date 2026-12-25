//! What shlwapi does for COM objects: QISearch, and the strings of the
//! shell's folders (STRRET).
//!
//! Measured on Windows 11: QISearch answers IUnknown with the table's first
//! interface; a STRRET's own string is taken out of it by StrRetToStr and
//! StrRetToBuf, and without one, or with a kind that does not exist, both
//! are E_FAIL. StrRetToBuf cuts what does not fit and says S_OK.

use crate::unit::{Unit, both, put_within};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, Guid, IID_IUNKNOWN, S_OK, Unknown, alloc as task_alloc, free as task_free};

/// QITAB: an interface and where in the object it is. A null one ends the
/// table.
#[repr(C)]
pub struct Entry {
    iid: *const Guid,
    offset: u32,
}

/// QISearch: IUnknown::QueryInterface over a table.
///
/// # Safety
/// `this` is an object with the interfaces that `table` says; `iid` is a
/// GUID; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QISearch(this: *mut c_void, table: *const Entry, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word: the table ends with a null, and an
    // interface begins with its table's pointer.
    unsafe {
        out.write(core::ptr::null_mut());
        let asked = iid.read_unaligned();
        let mut entry = table;
        while !(*entry).iid.is_null() {
            if asked == IID_IUNKNOWN || (*entry).iid.read_unaligned() == asked {
                let face = this.byte_add((*entry).offset as usize);
                ((**face.cast::<*const Unknown>()).add_ref)(face);
                out.write(face);
                return S_OK;
            }
            entry = entry.add(1);
        }
    }
    E_NOINTERFACE
}

/// STRRET: its kind and, from byte 8 on, a pointer, an offset or the ANSI
/// text itself.
#[repr(C)]
pub struct StrRet {
    kind: u32,
    value: Value,
}

#[repr(C)]
union Value {
    text: *mut u16,
    offset: u32,
    ansi: [u8; 260],
}

const STRRET_WSTR: u32 = 0;
const STRRET_OFFSET: u32 = 1;
const STRRET_CSTR: u32 = 2;

both! {
    StrRetToStrA StrRetToStrW = to_str(from: *mut StrRet, item: *const u8, out: *mut *mut C) -> i32;
    StrRetToBufA StrRetToBufW = to_buffer(from: *mut StrRet, item: *const u8, to: *mut C, units: u32) -> i32;
}

/// Takes the text out of a STRRET.
///
/// # Safety
/// `from` is a STRRET that a folder filled for `item`.
unsafe fn take(from: *mut StrRet, item: *const u8) -> Option<Vec<u16>> {
    // SAFETY: the caller's word: the kind says which value there is.
    unsafe {
        let value = &mut (*from).value;
        match (*from).kind {
            STRRET_WSTR if !value.text.is_null() => {
                let text = u16::text(value.text);
                task_free(value.text.cast());
                value.text = core::ptr::null_mut();
                Some(text)
            }
            STRRET_OFFSET if !item.is_null() => Some(u8::text(item.add(value.offset as usize))),
            STRRET_CSTR => Some(u8::text((&raw const value.ansi).cast())),
            _ => None,
        }
    }
}

/// The text in task memory.
unsafe fn to_str<C: Unit>(from: *mut StrRet, item: *const u8, out: *mut *mut C) -> i32 {
    if from.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's STRRET and pointer; the block takes the text and
    // its NUL.
    unsafe {
        out.write(core::ptr::null_mut());
        let Some(text) = take(from, item) else { return E_FAIL };
        let block: *mut C = task_alloc((text.len() + 1) * size_of::<C>()).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        C::put(block, &text);
        out.write(block);
    }
    S_OK
}

unsafe fn to_buffer<C: Unit>(from: *mut StrRet, item: *const u8, to: *mut C, units: u32) -> i32 {
    if from.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's STRRET and buffer.
    unsafe {
        let text = take(from, item);
        put_within(to, units as usize, text.as_deref().unwrap_or(&[]));
        if text.is_some() { S_OK } else { E_FAIL }
    }
}
