//! The two reserved values a provider answers with: "mixed" for a text
//! attribute that differs within the range, and "not supported". They are
//! objects without methods, told apart by their address.

use core::ffi::c_void;
use opos_com::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, Guid, IID_IUNKNOWN, S_OK, Unknown};

/// An object that lives as long as the DLL; the number keeps the two apart.
#[repr(C)]
struct Reserved {
    table: &'static Unknown,
    number: usize,
}

static TABLE: Unknown = Unknown { query, add_ref: counted, release: counted };
static MIXED: Reserved = Reserved { table: &TABLE, number: 0 };
static NOT_SUPPORTED: Reserved = Reserved { table: &TABLE, number: 1 };

/// Itself for IUnknown, and nothing else.
///
/// # Safety
/// `iid` is null or a GUID, `out` null or a place for a pointer.
unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers, checked for null.
    unsafe {
        let same = !iid.is_null() && iid.read_unaligned() == IID_IUNKNOWN;
        out.write(if same { this } else { core::ptr::null_mut() });
        if same { S_OK } else { E_NOINTERFACE }
    }
}

/// AddRef and Release: nothing is counted, it is always 1.
unsafe extern "system" fn counted(_this: *mut c_void) -> u32 {
    1
}

/// Gives `value`.
///
/// # Safety
/// `out` is null or takes a pointer.
unsafe fn give(value: &'static Reserved, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's place. Nobody writes through the pointer: the
    // only methods are those above.
    unsafe { out.write((&raw const *value).cast_mut().cast()) };
    S_OK
}

/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UiaGetReservedMixedAttributeValue(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(&MIXED, out) }
}

/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UiaGetReservedNotSupportedValue(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(&NOT_SUPPORTED, out) }
}
