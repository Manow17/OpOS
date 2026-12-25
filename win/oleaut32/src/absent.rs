//! What OpOS does not have, and says so: type libraries, a table of running
//! objects, property pages, OLE's pictures and fonts. Each function answers
//! what Windows answers when the thing asked for is not there.

use crate::sys;
use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, E_NOTIMPL, Guid, S_OK};

const TYPE_E_REGISTRYACCESS: i32 = 0x8002_801C_u32 as i32;
const TYPE_E_LIBNOTREGISTERED: i32 = 0x8002_801D_u32 as i32;
const TYPE_E_CANTLOADLIBRARY: i32 = 0x8002_9C4A_u32 as i32;
const MK_E_UNAVAILABLE: i32 = 0x8004_01E3_u32 as i32;

/// Nothing where the caller wants an object, and why.
///
/// # Safety
/// `out` is null or writable.
unsafe fn none(out: *mut *mut c_void, why: i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { out.write(core::ptr::null_mut()) };
    why
}

/// OpOS reads no type libraries: none can be loaded.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadTypeLib(file: *const u16, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { LoadTypeLibEx(file, 0, out) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadTypeLibEx(file: *const u16, register: u32, out: *mut *mut c_void) -> i32 {
    const REGKIND_NONE: u32 = 2;
    if file.is_null() || register > REGKIND_NONE {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { none(out, TYPE_E_CANTLOADLIBRARY) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadRegTypeLib(_library: *const Guid, _major: u16, _minor: u16, _lcid: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, TYPE_E_LIBNOTREGISTERED) }
}

#[unsafe(no_mangle)]
pub extern "system" fn QueryPathOfRegTypeLib(_library: *const Guid, _major: u16, _minor: u16, _lcid: u32, _out: *mut *mut u16) -> i32 {
    TYPE_E_LIBNOTREGISTERED
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterTypeLib(library: *mut c_void, _path: *const u16, _help: *const u16) -> i32 {
    if library.is_null() { E_INVALIDARG } else { TYPE_E_REGISTRYACCESS }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnRegisterTypeLib(_library: *const Guid, _major: u16, _minor: u16, _lcid: u32, _system: u32) -> i32 {
    TYPE_E_REGISTRYACCESS
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDispTypeInfo(_methods: *const c_void, _lcid: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, E_NOTIMPL) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStdDispatch(_outer: *mut c_void, _object: *mut c_void, _info: *mut c_void, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, E_NOTIMPL) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetActiveObject(_class: *const Guid, _reserved: *mut c_void, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, MK_E_UNAVAILABLE) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterActiveObject(_object: *mut c_void, _class: *const Guid, _flags: u32, _key: *mut u32) -> i32 {
    MK_E_UNAVAILABLE
}

#[unsafe(no_mangle)]
pub extern "system" fn RevokeActiveObject(_key: u32, _reserved: *mut c_void) -> i32 {
    MK_E_UNAVAILABLE
}

/// No property pages: what Windows says when there is none to show.
#[unsafe(no_mangle)]
pub extern "system" fn OleCreatePropertyFrame(
    _owner: usize,
    _x: u32,
    _y: u32,
    _caption: *const u16,
    _objects: u32,
    _object: *mut *mut c_void,
    _pages: u32,
    _page: *const Guid,
    _lcid: u32,
    _reserved: u32,
    _more: *mut c_void,
) -> i32 {
    E_FAIL
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleLoadPicture(_stream: *mut c_void, _size: i32, _keep: i32, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, E_NOTIMPL) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleLoadPicturePath(
    _url: *const u16,
    _caller: *mut c_void,
    _reserved: u32,
    _colour: u32,
    _iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, E_NOTIMPL) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleCreatePictureIndirect(_picture: *const c_void, _iid: *const Guid, _own: i32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, E_NOTIMPL) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleCreateFontIndirect(_font: *const c_void, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(out, E_NOTIMPL) }
}

/// An OLE_COLOR as a COLORREF: system colours (0x800000nn) looked up,
/// colours of a palette and of an RGB as they are.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleTranslateColor(colour: u32, _palette: usize, out: *mut u32) -> i32 {
    /// COLOR_MENUBAR.
    const LAST: u32 = 30;
    let rgb = match (colour >> 24, colour & 0xFF_FFFF) {
        (0..=2, _) => colour,
        // SAFETY: a plain call.
        (0x80, index @ 0..=LAST) => unsafe { sys::GetSysColor(index as i32) },
        _ => return E_INVALIDARG,
    };
    if !out.is_null() {
        // SAFETY: the caller's word.
        unsafe { out.write(rgb) };
    }
    S_OK
}

/// The version Windows 10 and 11 answer.
#[unsafe(no_mangle)]
pub extern "system" fn OaBuildVersion() -> u32 {
    0x0032_1396
}
