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
//! * `persist.rs`: objects that write themselves into a stream;
//! * `dragdrop.rs`: RegisterDragDrop, ReleaseStgMedium;
//! * `bindctx.rs`: CreateBindCtx;
//! * `hstring.rs`, `winrt.rs`: the Windows Runtime's strings, start and
//!   errors; it has no classes here;
//! * `sys.rs`: imports, the lock, HRESULTs.
//!
//! **Left out** (ARCHITECTURE.md): proxies, so an interface goes to another
//! apartment only if its object marshals itself (the free-threaded
//! marshaler) or both are the same apartment; servers in other processes;
//! structured storage; the running object table; the OLE clipboard and
//! dragging itself.
//!
//! Errors and reference counts are Windows 11's, measured; the programs
//! `win/tests/c/com*` compare them.

#![no_std]

extern crate alloc;

mod apartment;
mod bindctx;
mod classes;
mod context;
mod dragdrop;
mod hstring;
mod marshal;
mod memory;
mod names;
mod persist;
mod propvariant;
mod registry;
mod stream;
mod sys;
mod table;
mod wait;
mod winrt;

use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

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
