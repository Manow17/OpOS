//! What a DLL of COM proxies and stubs (made by the MIDL compiler) imports.
//!
//! OpOS has no calls between COM apartments or processes, so no such DLL's
//! proxies are ever made: it loads, but has no class to give and cannot be
//! registered. The memory functions are COM's.

use core::ffi::c_void;
use opos_com::{CLASS_E_CLASSNOTAVAILABLE, E_NOTIMPL, E_POINTER, Guid, S_OK, alloc, free};

/// NdrOleAllocate: CoTaskMemAlloc.
#[unsafe(no_mangle)]
pub extern "system" fn NdrOleAllocate(size: usize) -> *mut c_void {
    alloc(size)
}

/// NdrOleFree: CoTaskMemFree.
///
/// # Safety
/// `p` is null or such memory, not used any more.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrOleFree(p: *mut c_void) {
    // SAFETY: the caller's word.
    unsafe { free(p) };
}

/// NdrDllGetClassObject: there are no proxies to make.
///
/// # Safety
/// `object` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrDllGetClassObject(_class: *const Guid, _interface: *const Guid, object: *mut *mut c_void, _files: usize, _own_class: *const Guid, _factory: usize) -> i32 {
    if object.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer.
    unsafe { object.write(core::ptr::null_mut()) };
    CLASS_E_CLASSNOTAVAILABLE
}

/// NdrDllCanUnloadNow: nothing of the DLL is in use.
#[unsafe(no_mangle)]
pub extern "system" fn NdrDllCanUnloadNow(_factory: usize) -> i32 {
    S_OK
}

/// NdrDllRegisterProxy: what would never be used is not registered.
#[unsafe(no_mangle)]
pub extern "system" fn NdrDllRegisterProxy(_module: usize, _files: usize, _own_class: *const Guid) -> i32 {
    E_NOTIMPL
}

/// NdrDllUnregisterProxy: nothing was registered.
#[unsafe(no_mangle)]
pub extern "system" fn NdrDllUnregisterProxy(_module: usize, _files: usize, _own_class: *const Guid) -> i32 {
    E_NOTIMPL
}

/// IUnknown_QueryInterface_Proxy: in the tables of proxies, which are never
/// made.
///
/// # Safety
/// `object` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IUnknown_QueryInterface_Proxy(_this: usize, _interface: *const Guid, object: *mut *mut c_void) -> i32 {
    if object.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer.
    unsafe { object.write(core::ptr::null_mut()) };
    E_NOTIMPL
}

/// IUnknown_AddRef_Proxy: in the tables of proxies, which are never made.
#[unsafe(no_mangle)]
pub extern "system" fn IUnknown_AddRef_Proxy(_this: usize) -> u32 {
    0
}

/// IUnknown_Release_Proxy: in the tables of proxies, which are never made.
#[unsafe(no_mangle)]
pub extern "system" fn IUnknown_Release_Proxy(_this: usize) -> u32 {
    0
}
