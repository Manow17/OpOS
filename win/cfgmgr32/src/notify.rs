//! News of devices. A program's wish is taken and kept, and it is never
//! told anything: the devices OpOS shows, none but the root, do not change.

use crate::cr;
use crate::node::locate;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_shelltext::Lock;

/// CM_NOTIFY_FILTER: what a program wants to hear of.
#[repr(C)]
pub struct Filter {
    size: u32,
    flags: u32,
    kind: u32,
    reserved: u32,
    /// By `kind`: an interface class's GUID, a handle, or a device's
    /// identifier.
    what: [u16; 200],
}

/// CM_NOTIFY_FILTER_TYPE_*.
const INTERFACE: u32 = 0;
const HANDLE: u32 = 1;
const INSTANCE: u32 = 2;
/// CM_NOTIFY_FILTER_FLAG_*: of all classes, of all devices.
const ALL_CLASSES: u32 = 1;
const ALL_DEVICES: u32 = 2;

/// The registrations, by their handles, and the last handle given.
static KEPT: Lock<(Vec<usize>, usize)> = Lock::new((Vec::new(), 0));

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetHandleInformation(handle: usize, flags: *mut u32) -> i32;
}

/// Whether something could match the filter. With "all" nothing else may
/// be named (measured).
fn check(filter: &Filter) -> Result<(), u32> {
    let none = filter.what.iter().all(|&c| c == 0);
    match (filter.kind, filter.flags) {
        (INTERFACE, 0) => Ok(()),
        (INTERFACE, ALL_CLASSES) | (INSTANCE, ALL_DEVICES) if none => Ok(()),
        (HANDLE, 0) => {
            let [a, b, c, d, ..] = filter.what.map(usize::from);
            let mut flags = 0;
            // SAFETY: a place for the flags; any number may be asked for.
            let open = unsafe { GetHandleInformation(a | b << 16 | c << 32 | d << 48, &mut flags) } != 0;
            if open { Ok(()) } else { Err(cr::INVALID_DATA) }
        }
        (INSTANCE, 0) => {
            let id = filter.what.split(|&c| c == 0).next().unwrap_or_default();
            if id.is_empty() || locate(id).is_err() { Err(cr::FAILURE) } else { Ok(()) }
        }
        _ => Err(cr::INVALID_DATA),
    }
}

/// CM_Register_Notification: kept until it is given back; `call` is never
/// called.
///
/// # Safety
/// `filter` is null or begins with its size, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Register_Notification(filter: *const Filter, _context: usize, call: *const c_void, out: *mut usize) -> u32 {
    if out.is_null() {
        return cr::FAILURE;
    }
    // SAFETY: the caller's word; a filter of the right size is whole.
    let checked = unsafe {
        out.write(0);
        if filter.is_null() || call.is_null() || (*filter).size as usize != size_of::<Filter>() { Err(cr::INVALID_DATA) } else { check(&*filter) }
    };
    cr::code(checked.map(|()| {
        let mut kept = KEPT.lock();
        kept.1 += 8;
        let handle = kept.1;
        kept.0.push(handle);
        // SAFETY: the caller's place.
        unsafe { out.write(handle) };
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Unregister_Notification(handle: usize) -> u32 {
    let mut kept = KEPT.lock();
    let Some(i) = kept.0.iter().position(|&h| h == handle) else { return cr::INVALID_DATA };
    kept.0.swap_remove(i);
    cr::SUCCESS
}
