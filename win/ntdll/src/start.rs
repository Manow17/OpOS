//! Where threads start and end.
//!
//! The kernel starts every thread of a Windows process at
//! `LdrInitializeThunk(start, parameter)`. The first one initialises the
//! process (the loader) and then runs the program's entry point; later ones
//! set up their TLS and tell the DLLs about themselves first. Either then
//! runs the APCs queued to it so far.

use crate::{ldr, nt};
use core::sync::atomic::Ordering;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrInitializeThunk(start: usize, parameter: usize) -> ! {
    if ldr::claim_process_init() {
        if let Err(status) = ldr::init_process() {
            opos_dllrt::log(format_args!("process initialisation failed: {:#010x}", status as u32));
            loop {
                // SAFETY: terminating ourselves.
                unsafe { nt::NtTerminateProcess(usize::MAX, status as u32 as usize) };
            }
        }
    } else {
        ldr::init_thread();
    }
    // APCs queued to the thread before it started (it was created
    // suspended) run now, before its start routine, as on Windows.
    // SAFETY: no arguments.
    unsafe { nt::NtTestAlert() };
    // SAFETY: the start routine the thread was created with.
    unsafe { RtlUserThreadStart(start, parameter) }
}

/// Runs `start(parameter)` and ends the thread with its result.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUserThreadStart(start: usize, parameter: usize) -> ! {
    // SAFETY: a thread start routine: `DWORD WINAPI f(LPVOID)`.
    let f: unsafe extern "system" fn(usize) -> u32 = unsafe { core::mem::transmute(start) };
    // SAFETY: as above.
    let status = unsafe { f(parameter) };
    RtlExitUserThread(status)
}

/// Ends the current thread; the last one ends the process (after the DLLs
/// are told).
#[unsafe(no_mangle)]
pub extern "system" fn RtlExitUserThread(status: u32) -> ! {
    if ldr::THREADS.fetch_sub(1, Ordering::AcqRel) <= 1 {
        ldr::LdrShutdownProcess();
        loop {
            // SAFETY: terminating ourselves.
            unsafe { nt::NtTerminateProcess(usize::MAX, status as usize) };
        }
    }
    ldr::LdrShutdownThread();
    loop {
        // SAFETY: terminating the current thread (-2).
        unsafe { nt::NtTerminateThread(usize::MAX - 1, status as usize) };
    }
}
