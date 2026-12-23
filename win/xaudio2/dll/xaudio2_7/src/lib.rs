//! OpOS's xaudio2_7.dll: XAudio2 as COM classes, which `opos-xaudio2` has.

#![no_std]

use core::ffi::c_void;
use opos_com::{Create, Guid, get_class_object, guid};
use opos_xaudio2::fx::{CLSID_REVERB_7, CLSID_VOLUME_METER_7, ReverbLayout, create_reverb, create_volume_meter_7};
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

/// The engine; the debug engine's class is not in this DLL on Windows either.
const CLSID_XAUDIO2: Guid = guid("5A508685-A254-4FBA-9B82-9A24B00306AF");

static CLASSES: &[(Guid, Create)] = &[
    (CLSID_XAUDIO2, opos_xaudio2::create_7),
    (CLSID_VOLUME_METER_7, |iid, out| opos_xaudio2::effect_class(create_volume_meter_7(), iid, out)),
    (CLSID_REVERB_7, |iid, out| opos_xaudio2::effect_class(create_reverb(ReverbLayout::V7), iid, out)),
];

/// DllGetClassObject.
///
/// # Safety
/// `clsid` and `iid` point to GUIDs, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { get_class_object(CLASSES, clsid, iid, out) }
}

/// The DLL stays loaded.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    1 // S_FALSE
}

/// The classes are registered already: ole32 knows them.
#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> i32 {
    0
}

/// And they stay.
#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> i32 {
    0
}
