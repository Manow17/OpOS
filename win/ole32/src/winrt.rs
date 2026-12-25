//! The Windows Runtime's start, its classes and errors. OpOS has none of its
//! classes: activation answers REGDB_E_CLASSNOTREG, which programs take for
//! an older Windows and go on without. (Windows has these functions in
//! combase.dll; the API sets lead here.)
//!
//! Errors told with RoOriginateError and its kin are not kept for a
//! debugger or another component, and the functions say so (FALSE).
//!
//! Measured on Windows 11 (`win/tests/c/winrtstr.c`).

use crate::apartment::{self, CoInitializeEx, CoUninitialize};
use crate::hstring::{self, Header};
use crate::sys::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::Guid;

const COINIT_MULTITHREADED: u32 = 0;
const COINIT_APARTMENTTHREADED: u32 = 2;

/// RoInitialize: `kind` is RO_INIT_SINGLETHREADED or RO_INIT_MULTITHREADED.
#[unsafe(no_mangle)]
pub extern "system" fn RoInitialize(kind: u32) -> i32 {
    match kind {
        0 => CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED),
        1 => CoInitializeEx(null_mut(), COINIT_MULTITHREADED),
        _ => E_INVALIDARG,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RoUninitialize() {
    CoUninitialize();
}

/// No class of that name.
///
/// # Safety
/// `class` is a string, `out` null or the caller's.
unsafe fn no_class(class: *mut Header, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word.
    let unnamed = unsafe {
        out.write_unaligned(null_mut());
        hstring::text(class).is_empty()
    };
    match apartment::current() {
        _ if unnamed => E_INVALIDARG,
        None => CO_E_NOTINITIALIZED,
        Some(_) => REGDB_E_CLASSNOTREG,
    }
}

/// # Safety
/// `class` is a string, `out` null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetActivationFactory(class: *mut Header, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: passed on.
    unsafe { no_class(class, out) }
}

/// # Safety
/// `class` is a string, `out` null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoActivateInstance(class: *mut Header, out: *mut *mut c_void) -> i32 {
    // SAFETY: passed on.
    unsafe { no_class(class, out) }
}

/// A program's own classes: not supported.
#[unsafe(no_mangle)]
pub extern "system" fn RoRegisterActivationFactories(_classes: usize, _callbacks: usize, _count: u32, _cookie: usize) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn RoRevokeActivationFactories(_cookie: usize) {}

/// # Safety
/// `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetApartmentIdentifier(out: *mut u64) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mut token = 0;
    // SAFETY: our word and the caller's. (The context's address is as good a
    // number for the apartment as any.)
    unsafe {
        let hr = crate::context::CoGetContextToken(&mut token);
        if hr >= 0 {
            out.write_unaligned(token as u64);
        }
        hr
    }
}

/// Nobody is told of an apartment's end.
#[unsafe(no_mangle)]
pub extern "system" fn RoRegisterForApartmentShutdown(_callback: usize, _id: usize, _cookie: usize) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn RoUnregisterForApartmentShutdown(_cookie: usize) -> i32 {
    E_INVALIDARG
}

#[unsafe(no_mangle)]
pub extern "system" fn RoGetBufferMarshaler(_out: usize) -> i32 {
    E_NOTIMPL
}

// ---------------------------------------------------------- errors ----

/// # Safety
/// `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRestrictedErrorInfo(out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(null_mut()) };
    S_FALSE
}

/// Forgets the thread's error, which there is none of.
#[unsafe(no_mangle)]
pub extern "system" fn SetRestrictedErrorInfo(_info: usize) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateError(_error: i32, _message: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateErrorW(_error: i32, _length: u32, _message: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateLanguageException(_error: i32, _message: usize, _exception: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RoTransformError(_old: i32, _new: i32, _message: usize) -> i32 {
    0
}

/// RO_ERROR_REPORTING_*: nothing is reported anyway.
#[unsafe(no_mangle)]
pub extern "system" fn RoSetErrorReportingFlags(_flags: u32) -> i32 {
    S_OK
}
