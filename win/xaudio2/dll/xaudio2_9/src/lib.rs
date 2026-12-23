//! OpOS's xaudio2_9.dll: XAudio2's functions, its effects and X3DAudio, all
//! of them in `opos-xaudio2`.

#![no_std]

use core::ffi::c_void;
use opos_com::Guid;
use opos_xaudio2::fx::{self, ReverbLayout};
use opos_xaudio2::x3d::{self, DspSettings, Emitter, Listener};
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

/// XAudio2Create.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XAudio2Create(out: *mut *mut c_void, flags: u32, processor: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_xaudio2::create(out, flags, processor) }
}

/// XAudio2CreateV2_9, the same.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XAudio2CreateV2_9(out: *mut *mut c_void, flags: u32, processor: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_xaudio2::create(out, flags, processor) }
}

/// XAudio2CreateWithVersionInfo: the version a program was built for changes
/// nothing.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn XAudio2CreateWithVersionInfo(out: *mut *mut c_void, flags: u32, processor: u32, _version: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_xaudio2::create(out, flags, processor) }
}

/// CreateAudioVolumeMeter.
///
/// # Safety
/// `out` takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAudioVolumeMeter(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_xaudio2::give_effect(out, fx::create_volume_meter) }
}

/// CreateAudioReverb of 2.9.
///
/// # Safety
/// `out` takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAudioReverb(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_xaudio2::give_effect(out, || fx::create_reverb(ReverbLayout::Win10)) }
}

/// CreateAudioReverb of 2.8.
///
/// # Safety
/// `out` takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAudioReverbV2_8(out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { opos_xaudio2::give_effect(out, || fx::create_reverb(ReverbLayout::V8)) }
}

/// CreateFX.
///
/// # Safety
/// `clsid` points to a GUID, `init` is null or the class's data, `out`
/// takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFX(clsid: *const Guid, out: *mut *mut c_void, init: *const c_void, len: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { fx::create_fx(clsid, init, len, out) }
}

/// X3DAudioInitialize.
///
/// # Safety
/// `handle` takes 20 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn X3DAudioInitialize(mask: u32, speed_of_sound: f32, handle: *mut [u8; 20]) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { x3d::initialize(mask, speed_of_sound, handle) }
}

/// X3DAudioCalculate.
///
/// # Safety
/// `handle` is from X3DAudioInitialize, the others are X3DAudio's
/// structures, with the arrays that they need for `flags`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn X3DAudioCalculate(handle: *const [u8; 20], listener: *const Listener, emitter: *const Emitter, flags: u32, settings: *mut DspSettings) {
    // SAFETY: the caller's contract.
    unsafe { x3d::calculate(handle, listener, emitter, flags, settings) };
}
