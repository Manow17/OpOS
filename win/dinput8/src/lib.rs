//! OpOS's dinput8.dll: DirectInput 8 (Phase 7 piece 12).
//!
//! * `direct.rs`: IDirectInput8: which devices there are;
//! * `face.rs`: IDirectInputDevice8, the checks of its arguments;
//! * `device.rs`: a device as the program has set it up: its data format,
//!   its state and its buffered changes;
//! * `property.rs`: GetProperty and SetProperty;
//! * `source.rs`: what stands behind a device:
//!   * `worker.rs`: the system keyboard and mouse, from raw input;
//!   * `pads.rs`: controllers, from `\Device\Pads`;
//! * `effect.rs`: force feedback, played on a controller's two motors;
//! * `abi.rs`, `sys.rs`, `sync.rs`: dinput.h, the system's calls, a lock.
//!
//! What needs no system is in `opos-dinput` (`core`), tested on the host.
//! What DirectInput answers was measured on Windows 11
//! (`win/tests/c/di*.c` compare it). Not built: action mapping, effects
//! from files, and `dinput.dll`, the versions before 8.

#![no_std]

extern crate alloc;

mod abi;
mod device;
mod direct;
mod effect;
mod face;
mod pads;
mod property;
mod source;
mod sync;
mod sys;
mod worker;

use abi::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{Create, Guid};
use opos_dllmem as _;
use opos_dllrt as _;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// dinput8 is built with panic=abort, so nothing ever unwinds and this is
/// never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// How many objects programs hold.
static OBJECTS: AtomicU32 = AtomicU32::new(0);

/// One of [`OBJECTS`], for as long as it lives.
struct Alive(());

impl Alive {
    fn new() -> Alive {
        OBJECTS.fetch_add(1, Ordering::Relaxed);
        Alive(())
    }
}
impl Drop for Alive {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether a program made for `version` that lives in `module` can use
/// this DirectInput.
fn check_version(module: usize, version: u32) -> i32 {
    if module == 0 || !sys::is_module(module) {
        return DIERR_INVALIDPARAM;
    }
    match version {
        DIRECTINPUT_VERSION => S_OK,
        0 => DIERR_NOTINITIALIZED,
        ..DIRECTINPUT_VERSION => DIERR_BETADIRECTINPUTVERSION,
        _ => DIERR_OLDDIRECTINPUTVERSION,
    }
}

/// # Safety
/// The program's pointers: `iid` and `out` are valid, or `out` is null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectInput8Create(module: usize, version: u32, iid: *const Guid, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *out = null_mut();
        // Windows makes nothing for an outer object and calls it success.
        if !outer.is_null() {
            return S_OK;
        }
        match check_version(module, version) {
            S_OK => direct::create(true, &*iid, out),
            e => e,
        }
    }
}

const CLASSES: &[(Guid, Create)] = &[
    (CLSID_DIRECTINPUT8, |iid, out| direct::create(false, iid, out)),
    (CLSID_DIRECTINPUTDEVICE8, |iid, out| face::create(None, iid, out)),
];

/// # Safety
/// COM's contract for DllGetClassObject.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(class: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_com::get_class_object(CLASSES, class, iid, out) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    if OBJECTS.load(Ordering::Relaxed) == 0 { S_OK } else { S_FALSE }
}

/// OpOS's own classes need no registration (`opos_com::CLASSES`).
#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> i32 {
    S_OK
}

/// The format of DIJOYSTATE.
#[unsafe(no_mangle)]
pub extern "system" fn GetdfDIJoystick() -> *const DataFormat {
    &abi::JOYSTICK_FORMAT
}
