//! OpOS's audioses.dll: WASAPI's audio clients, clocks, volumes and
//! sessions.
//!
//! Programs reach it through `mmdevapi.dll`, whose IMMDevice::Activate asks
//! `OpOSAudioActivate` for every interface that is not the device's own:
//!
//! * `client.rs`: IAudioClient, 2 and 3, over `stream.rs`, what a client
//!   and its services share; `format.rs` (what a stream takes), the
//!   services `render.rs`, `capture.rs`, `clock.rs` and `adjust.rs` (another
//!   rate); `ticker.rs` keeps the events of stopped streams coming, as
//!   Windows does;
//! * `session.rs`: a session's control, `volume.rs` its volumes and the
//!   streams', `manager.rs` the managers and the list of sessions, over what
//!   `state.rs` knows, with `events.rs` telling programs what changed;
//! * `endpoint.rs`: the device's volume, `meter.rs` the peaks;
//! * `object.rs`, `os.rs`, `hr.rs`: COM objects, locks, events and threads,
//!   WASAPI's results.

#![no_std]

extern crate alloc;

mod adjust;
mod capture;
mod client;
mod clock;
mod endpoint;
mod events;
mod format;
mod hr;
mod manager;
mod meter;
mod object;
mod os;
mod render;
mod session;
mod state;
mod stream;
mod teststream; // OpOS's own test exports; piece 22 removes them
mod ticker;
mod volume;

use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_ACCESSDENIED, E_HANDLE, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, Guid, S_FALSE};
use opos_dllmem as _;
use opos_dllrt as _;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The id of the device something was last activated on, which is part of
/// its sessions' names.
static DEVICE: os::Lock<Vec<u16>> = os::Lock::new(Vec::new());

fn device_id() -> Vec<u16> {
    DEVICE.lock().clone()
}

/// What a program is told of one of the audio devices' statuses.
fn hresult(status: i32) -> i32 {
    match status as u32 {
        0xC000_0008 => E_HANDLE,
        0xC000_000D => E_INVALIDARG,
        0xC000_0017 | 0xC000_009A => E_OUTOFMEMORY,
        0xC000_0022 => E_ACCESSDENIED,
        // The device is not ready, not there or not connected.
        0xC000_00A3 | 0xC000_000E | 0xC000_009D => hr::DEVICE_INVALIDATED,
        0xC000_0225 => 0x8007_0490_u32 as i32, // ERROR_NOT_FOUND
        other => (other | 0x1000_0000) as i32, // HRESULT_FROM_NT
    }
}

/// IMMDevice::Activate for the interfaces this DLL has: `iid` of output
/// `output`, whose id is the text `id`.
///
/// # Safety
/// `iid` is a GUID, `id` null or a text that ends with a zero, `out` null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSAudioActivate(iid: *const Guid, output: u32, id: *const u16, _params: *const c_void, out: *mut *mut c_void) -> i32 {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word, here and below.
    let iid = unsafe {
        out.write(core::ptr::null_mut());
        &*iid
    };
    if !id.is_null() {
        // SAFETY: the text goes on until its zero.
        let units = (0..).map(|i| unsafe { id.add(i).read_unaligned() }).take_while(|&c| c != 0);
        *DEVICE.lock() = units.collect();
    }
    let mut result = client::activate(output, iid, out);
    for part in [manager::activate, endpoint::activate] {
        if result == E_NOINTERFACE {
            result = part(iid, out);
        }
    }
    result
}

/// Never: programs keep what this DLL's threads call.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    S_FALSE
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// The personality routine that the unwind data of `alloc`'s prebuilt code
/// names. audioses is built with panic=abort, so nothing ever unwinds and
/// this is never called. Inlined, it crashes rustc 1.99.1 (LLVM 23.1.1) at
/// this DLL's link-time optimization.
#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
