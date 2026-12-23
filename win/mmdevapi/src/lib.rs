//! OpOS's mmdevapi.dll: the audio devices.
//!
//! * `enumerator.rs`: IMMDeviceEnumerator, one for the process, and
//!   IMMDeviceCollection;
//! * `device.rs`: IMMDevice and IMMEndpoint;
//! * `props.rs`: a device's IPropertyStore;
//! * `notify.rs`: telling IMMNotificationClients of changes;
//! * `activate.rs`: ActivateAudioInterfaceAsync;
//! * `endpoint.rs`: the outputs as endpoints: ids, states, the default;
//! * `object.rs`: making objects and reaching them (see `opos_com`);
//! * `os.rs`: what it calls in kernel32, ole32 and audioses.
//!
//! What a device is activated as (clients, volumes, sessions) is made by
//! audioses.dll, loaded for the first of them. There are no microphones:
//! lists of them are empty, and there is no default one.

#![no_std]

extern crate alloc;

mod activate;
mod device;
mod endpoint;
mod enumerator;
mod notify;
mod object;
mod os;
mod props;

use core::ffi::c_void;
use opos_com::{Create, Guid, S_FALSE, get_class_object, guid};
use opos_dllmem as _;
use opos_dllrt as _;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

const CLSID_MM_DEVICE_ENUMERATOR: Guid = guid("BCDE0395-E52F-467C-8E3D-C4579291692E");

static CLASSES: &[(Guid, Create)] = &[(CLSID_MM_DEVICE_ENUMERATOR, enumerator::create)];

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// # Safety
/// `clsid` and `iid` are null or GUIDs; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { get_class_object(CLASSES, clsid, iid, out) }
}

/// Never: the enumerator is there for good, and threads run in this DLL.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    S_FALSE
}

/// The personality routine that the unwind data of `alloc`'s prebuilt code
/// names. mmdevapi is built with panic=abort, so nothing ever unwinds and
/// this is never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
