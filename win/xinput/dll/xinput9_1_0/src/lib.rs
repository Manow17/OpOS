//! OpOS's xinput9_1_0.dll: XInput as Windows Vista brought it, the smallest version, around `opos-xinput`
//! (the ordinals are in build.rs).

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;
use opos_xinput::{Capabilities, State, Vibration, api};

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    const DLL_PROCESS_DETACH: u32 = 0;
    if reason == DLL_PROCESS_DETACH {
        api::detach();
    }
    1
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputGetState(user: u32, state: *mut State) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::get_state(user, state, false) }
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputSetState(user: u32, vibration: *const Vibration) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::set_state(user, vibration) }
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputGetCapabilities(user: u32, flags: u32, out: *mut Capabilities) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::get_capabilities(user, flags, out, false) }
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputGetDSoundAudioDeviceGuids(user: u32, render: *mut u128, capture: *mut u128) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::get_dsound_guids(user, render, capture, true) }
}
