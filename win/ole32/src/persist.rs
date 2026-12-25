//! Objects in streams: OleSaveToStream, OleLoadFromStream and the class in
//! front of the object (WriteClassStm, ReadClassStm).
//!
//! Measured on Windows 11 (win/tests/c/comstore.c): the class is written only
//! when the object told it; the new object is asked for the wanted interface
//! twice, the second time after it has loaded itself; null pointers are
//! E_INVALIDARG, and so is a class that is null.

use crate::classes::CoCreateInstance;
use crate::stream::StreamTable;
use crate::sys::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::{Guid, Unknown, guid};

const IID_IPERSISTSTREAM: Guid = guid("00000109-0000-0000-C000-000000000046");
const CLSCTX_SERVER: u32 = 0x15;
const NO_CLASS: Guid = guid("00000000-0000-0000-0000-000000000000");

/// IPersistStream's table.
#[repr(C)]
struct PersistTable {
    unknown: Unknown,
    class: unsafe extern "system" fn(*mut c_void, *mut Guid) -> i32,
    is_dirty: unsafe extern "system" fn(*mut c_void) -> i32,
    load: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    save: unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> i32,
    most: unsafe extern "system" fn(*mut c_void, *mut u64) -> i32,
}

/// The functions behind an interface pointer.
///
/// # Safety
/// `object` is an interface pointer whose table is a `T`.
unsafe fn table<'a, T>(object: *mut c_void) -> &'a T {
    // SAFETY: the caller's word: every interface pointer points to a pointer
    // to its table.
    unsafe { &**object.cast::<*const T>() }
}

/// # Safety
/// `stream` is null or an IStream, `class` null or a CLSID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteClassStm(stream: *mut c_void, class: *const Guid) -> i32 {
    if stream.is_null() || class.is_null() {
        return E_INVALIDARG;
    }
    let mut n = 0;
    // SAFETY: the caller's word.
    let status = unsafe { (table::<StreamTable>(stream).write)(stream, class.cast(), size_of::<Guid>() as u32, &mut n) };
    if status >= 0 && n as usize != size_of::<Guid>() { STG_E_WRITEFAULT } else { status }
}

/// # Safety
/// `stream` is null or an IStream, `class` null or takes a CLSID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadClassStm(stream: *mut c_void, class: *mut Guid) -> i32 {
    if stream.is_null() || class.is_null() {
        return E_INVALIDARG;
    }
    let (mut n, mut read) = (0, NO_CLASS);
    // SAFETY: the caller's word.
    let status = unsafe { (table::<StreamTable>(stream).read)(stream, (&raw mut read).cast(), size_of::<Guid>() as u32, &mut n) };
    let whole = n as usize == size_of::<Guid>();
    // SAFETY: as above.
    unsafe { class.write(if status >= 0 && whole { read } else { NO_CLASS }) };
    if status >= 0 && !whole { STG_E_READFAULT } else { status }
}

/// # Safety
/// `object` is null or an IPersistStream, `stream` null or an IStream.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleSaveToStream(object: *mut c_void, stream: *mut c_void) -> i32 {
    if object.is_null() || stream.is_null() {
        return E_INVALIDARG;
    }
    let mut class = NO_CLASS;
    // SAFETY: the caller's word.
    unsafe {
        let own = table::<PersistTable>(object);
        let status = (own.class)(object, &mut class);
        if status != S_OK {
            return status;
        }
        let status = WriteClassStm(stream, &class);
        if status != S_OK { status } else { (own.save)(object, stream, 1) }
    }
}

/// # Safety
/// `stream` is null or an IStream, `iid` a GUID, `out` null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleLoadFromStream(stream: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word, here and below.
    unsafe { out.write(null_mut()) };
    let load = || {
        let mut class = NO_CLASS;
        let done = |status: i32| if status < 0 { Err(status) } else { Ok(()) };
        // SAFETY: as above; the object is a new one, held until it is given.
        unsafe {
            done(ReadClassStm(stream, &mut class))?;
            let mut object = null_mut();
            done(CoCreateInstance(&class, null_mut(), CLSCTX_SERVER, iid, &mut object))?;
            let object = Com::own(object).ok_or(E_NOINTERFACE)?;
            let stored = object.query(&IID_IPERSISTSTREAM)?;
            done((table::<PersistTable>(stored.raw()).load)(stored.raw(), stream))?;
            stored.query(&*iid)
        }
    };
    match load() {
        Ok(object) => {
            // SAFETY: the caller's word; the reference goes along.
            unsafe { out.write(core::mem::ManuallyDrop::new(object).raw()) };
            S_OK
        }
        Err(status) => status,
    }
}
