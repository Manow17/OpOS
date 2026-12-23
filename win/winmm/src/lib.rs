//! OpOS's winmm.dll (Phase 7 piece 15): Windows's multimedia functions.
//!
//! * `time.rs`: timeGetTime, timeBeginPeriod, timeSetEvent and relatives;
//! * `joy.rs`: the joystick functions, on the controllers of `opos-pads`;
//! * `wave.rs`: waveOut, each open device a stream of `opos-audioclient`;
//! * `riff.rs`, `mmio.rs`: RIFF files (the walking of chunks, and the
//!   mmio functions with their buffers and I/O procedures);
//! * `sound.rs`: PlaySound and sndPlaySound;
//! * `beep.rs`: what kernel32's Beep plays;
//! * `absent.rs`: waveIn, midi, mixer, aux and MCI, which find no devices;
//! * `errors.rs`: the texts of MMSYSERR_* and its relatives;
//! * `sys.rs`: what winmm calls in the system's other DLLs.
//!
//! What Windows answers was measured on Windows 11 and is compared by
//! `win/tests/c/mm*.c`.

#![no_std]

extern crate alloc;

mod absent;
mod beep;
mod errors;
mod joy;
mod mmio;
mod riff;
mod sound;
mod sys;
mod time;
mod wave;

use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: usize, reason: u32, _reserved: usize) -> i32 {
    if reason == sys::DLL_PROCESS_ATTACH {
        // SAFETY: winmm wants no thread notifications.
        unsafe { sys::DisableThreadLibraryCalls(module) };
    }
    1
}

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division. winmm is built with
/// panic=abort, so nothing unwinds and this is never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
