//! OpOS's ole32.dll: COM within one process (Phase 7 piece 8).
//!
//! * `apartment.rs`: CoInitialize(Ex), CoUninitialize, OleInitialize and
//!   what else belongs to a thread: which apartment it is in, counted per
//!   thread, the MTA per process;
//! * `context.rs`: the object an apartment is seen as, and what belongs to
//!   calls between apartments (security, cancelling);
//! * `wait.rs`: CoWaitForMultipleHandles;
//! * `classes.rs`: class objects: CoGetClassObject and CoCreateInstance for
//!   in-process servers, CoRegisterClassObject, unloading;
//! * `marshal.rs`: interfaces between apartments: the free-threaded
//!   marshaler, interfaces in streams;
//! * `table.rs`: the global interface table, agile references;
//! * `memory.rs`: CoTaskMemAlloc and its relatives, CoGetMalloc;
//! * `names.rs`: GUIDs, CLSIDs and ProgIDs as text;
//! * `registry.rs`: what the registry says about classes;
//! * `propvariant.rs`: PropVariantClear, PropVariantCopy;
//! * `stream.rs`: CreateStreamOnHGlobal;
//! * `sys.rs`: imports, the lock, HRESULTs.
//!
//! **Left out** (ARCHITECTURE.md): proxies, so an interface goes to another
//! apartment only if its object marshals itself (the free-threaded
//! marshaler) or both are the same apartment; servers in other processes;
//! structured storage; the OLE clipboard and drag and drop.
//!
//! Errors and reference counts are Windows 11's, measured; the programs
//! `win/tests/c/com*` compare them.

#![no_std]

extern crate alloc;

mod apartment;
mod classes;
mod context;
mod marshal;
mod memory;
mod names;
mod propvariant;
mod registry;
mod stream;
mod sys;
mod table;
mod wait;

use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

const PROCESS_ATTACH: u32 = 1;
const THREAD_DETACH: u32 = 3;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    match reason {
        PROCESS_ATTACH => return i32::from(apartment::start()),
        THREAD_DETACH => apartment::thread_ends(),
        _ => {}
    }
    1
}

/// The personality routine that the prebuilt `alloc` crate names in its
/// unwind data (it was built for unwinding). ole32 is built with
/// panic=abort, so nothing ever unwinds and this is never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
