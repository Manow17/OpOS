//! OpOS's ole32.dll: COM's apartments, classes and memory, on the objects
//! of `opos-com`.
//!
//! * `apartment.rs`: CoInitialize, CoInitializeEx, CoUninitialize,
//!   OleInitialize, OleUninitialize, CoInitializeSecurity;
//! * `classes.rs`: CoCreateInstance, CoGetClassObject;
//! * `memory.rs`: CoTaskMemAlloc, CoTaskMemRealloc, CoTaskMemFree;
//! * `nt.rs`: what it calls in kernel32 and advapi32.
//!
//! Results and their order were measured on Windows 11
//! (`win/tests/c/comstubs.c` compares them). Phase 7 piece 8 makes the rest
//! of ole32.

#![no_std]

extern crate alloc;

mod apartment;
mod classes;
mod memory;
mod nt;

use opos_dllmem as _;
use opos_dllrt as _;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

const DLL_PROCESS_ATTACH: u32 = 1;
const DLL_THREAD_DETACH: u32 = 3;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    match reason {
        DLL_PROCESS_ATTACH => i32::from(apartment::attach()),
        DLL_THREAD_DETACH => {
            apartment::thread_ends();
            1
        }
        _ => 1,
    }
}

/// The personality routine that the unwind data of `alloc`'s prebuilt code
/// names. ole32 is built with panic=abort, so nothing ever unwinds and this
/// is never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
