//! CreateBindCtx: what a moniker's binding carries along: options, objects
//! to be kept until it ends, objects by name.
//!
//! Measured on Windows 11 (win/tests/c/oledrag.c): the reserved number is
//! not looked at; names are told apart by case; a name's second object
//! takes the first's place; a missing one is E_FAIL; EnumObjectParam is
//! not implemented there either. The running object table is not here.

use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use opos_com::{Face, Guid, Head, IID_IUNKNOWN, Kind, UNKNOWN, Unknown, guid};

const IID_IBINDCTX: Guid = guid("0000000E-0000-0000-C000-000000000046");
const MK_E_NOTBOUND: i32 = 0x8004_01E9_u32 as i32;

#[repr(C)]
struct Table {
    unknown: Unknown,
    register_bound: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    revoke_bound: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    release_bound: unsafe extern "system" fn(*mut c_void) -> i32,
    set_options: unsafe extern "system" fn(*mut c_void, *const u8) -> i32,
    get_options: unsafe extern "system" fn(*mut c_void, *mut u8) -> i32,
    running: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    register_param: unsafe extern "system" fn(*mut c_void, *const u16, *mut c_void) -> i32,
    get_param: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32,
    enum_param: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    revoke_param: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
}

static TABLE: Table = Table {
    unknown: UNKNOWN,
    register_bound,
    revoke_bound,
    release_bound,
    set_options,
    get_options,
    running,
    register_param,
    get_param,
    enum_param,
    revoke_param,
};

static KIND: Kind = Kind { faces: &[(IID_IUNKNOWN, offset_of!(Context, face)), (IID_IBINDCTX, offset_of!(Context, face))], destroy };

/// BIND_OPTS3: its size, then what is known of it: flags, mode, deadline,
/// track flags, class context, locale, server and window.
const OPTIONS: usize = 48;

struct Data {
    options: [u8; OPTIONS],
    bound: Vec<Com>,
    params: Vec<(Vec<u16>, Com)>,
}

#[repr(C)]
struct Context {
    head: Head,
    face: Face<Table>,
    data: Lock<Data>,
}

unsafe fn destroy(object: *mut Head) {
    // SAFETY: made by CreateBindCtx, and the last reference is gone.
    drop(unsafe { Box::from_raw(object.cast::<Context>()) });
}

/// The context behind interface pointer `this`.
unsafe fn data<'a>(this: *mut c_void) -> &'a Lock<Data> {
    // SAFETY: the callers pass a living Context's face.
    unsafe { &(*(*this.cast::<Face<Table>>()).object.cast::<Context>()).data }
}

/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBindCtx(_reserved: u32, out: *mut *mut c_void) -> i32 {
    const STGM_READWRITE: u32 = 2;
    const CLSCTX_SERVER: u32 = 0x15;
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mut options = [0u8; OPTIONS];
    // SAFETY: a plain call.
    let locale = unsafe { GetThreadLocale() };
    for (at, v) in [(8, STGM_READWRITE), (20, CLSCTX_SERVER), (24, locale)] {
        options[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let context = Box::into_raw(Box::new(Context {
        head: Head { refs: AtomicU32::new(1), kind: &KIND },
        face: Face { table: &TABLE, object: null_mut() },
        data: Lock::new(Data { options, bound: Vec::new(), params: Vec::new() }),
    }));
    // SAFETY: the new object, and the caller's pointer.
    unsafe {
        (*context).face.object = &raw const (*context).head;
        out.write((&raw mut (*context).face).cast());
    }
    S_OK
}

unsafe extern "system" fn register_bound(this: *mut c_void, object: *mut c_void) -> i32 {
    // SAFETY: a living context and the caller's object.
    unsafe {
        if let Some(o) = Com::share(object) {
            data(this).lock().bound.push(o);
        }
    }
    S_OK
}

unsafe extern "system" fn revoke_bound(this: *mut c_void, object: *mut c_void) -> i32 {
    // SAFETY: a living context.
    let found = unsafe {
        let mut d = data(this).lock();
        d.bound.iter().position(|b| b.raw() == object).map(|i| d.bound.remove(i))
    };
    if found.is_some() { S_OK } else { MK_E_NOTBOUND }
}

unsafe extern "system" fn release_bound(this: *mut c_void) -> i32 {
    // SAFETY: a living context. (The objects go with the lock open.)
    let all = unsafe { core::mem::take(&mut data(this).lock().bound) };
    drop(all);
    S_OK
}

/// The size a program gives its options, as far as they are known.
unsafe fn size_of_options(o: *const u8) -> Option<usize> {
    if o.is_null() {
        return None;
    }
    // SAFETY: the caller's structure begins with its size.
    let n = unsafe { o.cast::<u32>().read_unaligned() } as usize;
    (n >= 4).then_some(n.min(OPTIONS))
}

unsafe extern "system" fn set_options(this: *mut c_void, o: *const u8) -> i32 {
    // SAFETY: a living context, and the caller's options of their size.
    unsafe {
        let Some(n) = size_of_options(o) else { return E_INVALIDARG };
        core::ptr::copy_nonoverlapping(o.add(4), data(this).lock().options.as_mut_ptr().add(4), n - 4);
    }
    S_OK
}

unsafe extern "system" fn get_options(this: *mut c_void, o: *mut u8) -> i32 {
    // SAFETY: as above.
    unsafe {
        let Some(n) = size_of_options(o) else { return E_INVALIDARG };
        core::ptr::copy_nonoverlapping(data(this).lock().options.as_ptr().add(4), o.add(4), n - 4);
    }
    S_OK
}

unsafe extern "system" fn running(_this: *mut c_void, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { GetRunningObjectTable(0, out) }
}

/// There is no running object table: no program shares its objects.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRunningObjectTable(_reserved: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(null_mut()) };
    E_NOTIMPL
}

unsafe extern "system" fn register_param(this: *mut c_void, key: *const u16, object: *mut c_void) -> i32 {
    // SAFETY: a living context, the caller's string and object.
    let old = unsafe {
        if key.is_null() {
            return E_INVALIDARG;
        }
        let (key, Some(object)) = (wide(key).to_vec(), Com::share(object)) else { return E_INVALIDARG };
        let mut d = data(this).lock();
        match d.params.iter_mut().find(|p| p.0 == key) {
            Some(p) => Some(core::mem::replace(&mut p.1, object)),
            None => {
                d.params.push((key, object));
                None
            }
        }
    };
    drop(old);
    S_OK
}

unsafe extern "system" fn get_param(this: *mut c_void, key: *const u16, out: *mut *mut c_void) -> i32 {
    // SAFETY: a living context, the caller's string and pointer.
    unsafe {
        if key.is_null() || out.is_null() {
            return E_INVALIDARG;
        }
        out.write(null_mut());
        let key = wide(key);
        let found = data(this).lock().params.iter().find(|p| p.0 == key).map(|p| p.1.clone());
        let Some(o) = found else { return E_FAIL };
        out.write(o.give());
    }
    S_OK
}

unsafe extern "system" fn enum_param(_this: *mut c_void, _out: *mut *mut c_void) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn revoke_param(this: *mut c_void, key: *const u16) -> i32 {
    // SAFETY: a living context and the caller's string.
    let found = unsafe {
        if key.is_null() {
            return E_INVALIDARG;
        }
        let key = wide(key);
        let mut d = data(this).lock();
        d.params.iter().position(|p| p.0 == key).map(|i| d.params.remove(i))
    };
    if found.is_some() { S_OK } else { E_FAIL }
}
