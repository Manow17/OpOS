//! OpOS's xinput1_4.dll: XInput as Windows 8 and later have it, around `opos-xinput`
//! (the ordinals are in build.rs).

#![no_std]

use core::arch::global_asm;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_xinput::{Battery, Capabilities, Keystroke, State, Vibration, api};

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

/// Ordinal 100, which has no name: XInputGetState with the guide button.
///
/// # Safety
/// As XInputGetState.
unsafe extern "system" fn get_state_guide(user: u32, state: *mut State) -> u32 {
    // SAFETY: the caller's pointer.
    unsafe { api::get_state(user, state, true) }
}

// A symbol the linker can export by ordinal alone: a `no_mangle` function
// would be exported by name too.
global_asm!(".globl xinput_ordinal_100", "xinput_ordinal_100:", "jmp {}", sym get_state_guide);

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
    unsafe { api::get_capabilities(user, flags, out, true) }
}

#[unsafe(no_mangle)]
pub extern "system" fn XInputEnable(enable: i32) {
    api::enable(enable != 0);
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputGetBatteryInformation(user: u32, device: u8, out: *mut Battery) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::get_battery(user, device, out) }
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputGetKeystroke(user: u32, _reserved: u32, out: *mut Keystroke) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::get_keystroke(user, out, false) }
}

/// # Safety
/// As the documented call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XInputGetAudioDeviceIds(user: u32, render: *mut u16, render_count: *mut u32, capture: *mut u16, capture_count: *mut u32) -> u32 {
    // SAFETY: the caller's pointers, as documented.
    unsafe { api::get_audio_ids(user, render, render_count, capture, capture_count) }
}
