//! The shell's objects: folders, items, property stores, associations.
//!
//! OpOS has none of these COM objects. Each function says so with E_NOTIMPL
//! and a null pointer; one that is given the name of a file that is not
//! there says that, as Windows does, since programs ask for it.

use crate::idlist;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, E_NOTIMPL, E_POINTER, Guid};

/// Null in `out`, and `e`.
///
/// # Safety
/// `out` is null or takes a pointer.
unsafe fn nothing(out: *mut *mut c_void, e: i32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(core::ptr::null_mut()) };
    e
}

/// SHGetDesktopFolder: there is no IShellFolder.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDesktopFolder(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, E_NOTIMPL) }
}

/// SHCreateItemFromParsingName: the error for a file that is not there,
/// else E_NOTIMPL: there is no IShellItem.
///
/// # Safety
/// `name` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemFromParsingName(name: *const u16, bind: *mut c_void, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let mut list = core::ptr::null_mut();
    // SAFETY: the caller's word; the list is freed here.
    unsafe {
        let e = idlist::SHParseDisplayName(name, bind, &mut list, 0, core::ptr::null_mut());
        idlist::ILFree(list);
        nothing(out, if e < 0 { e } else { E_NOTIMPL })
    }
}

/// SHCreateItemFromIDList: there is no IShellItem.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemFromIDList(list: *const c_void, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, if list.is_null() { E_INVALIDARG } else { E_NOTIMPL }) }
}

/// SHCreateItemInKnownFolder: there is no IShellItem.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemInKnownFolder(_folder: *const Guid, _flags: u32, _name: *const u16, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, E_NOTIMPL) }
}

/// SHGetKnownFolderItem: there is no IShellItem.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderItem(_folder: *const Guid, _flags: u32, _token: usize, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, E_NOTIMPL) }
}

/// SHBindToParent: there is no IShellFolder.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBindToParent(_list: *const c_void, _iid: *const Guid, out: *mut *mut c_void, _last: *mut *const c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, E_NOTIMPL) }
}

/// SHGetPropertyStoreForWindow: windows have no property store.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPropertyStoreForWindow(_window: usize, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, E_NOTIMPL) }
}

/// SHCreateAssociationRegistration: associations are not the programs'.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateAssociationRegistration(_iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { nothing(out, E_NOTIMPL) }
}

/// SHOpenFolderAndSelectItems: the File Manager cannot be told what to show.
#[unsafe(no_mangle)]
pub extern "system" fn SHOpenFolderAndSelectItems(folder: *const c_void, _count: u32, _items: *const *const c_void, _flags: u32) -> i32 {
    if folder.is_null() { E_INVALIDARG } else { E_NOTIMPL }
}

/// SHBrowseForFolderW: there is no such dialog; null, no folder chosen.
#[unsafe(no_mangle)]
pub extern "system" fn SHBrowseForFolderW(_info: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

/// SHBrowseForFolderA: as SHBrowseForFolderW.
#[unsafe(no_mangle)]
pub extern "system" fn SHBrowseForFolderA(_info: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}
