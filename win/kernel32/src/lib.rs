//! OpOS's kernel32.dll: the Win32 base API, built on ntdll.
//!
//! Functions are grouped by area: [`process`] (processes, modules, command
//! line, exit), [`file`] (handles and file I/O), [`memory`] (heaps), and
//! [`error`] (last-error values). Each sets the thread's last error the way
//! Windows documents it.

#![no_std]

extern crate alloc;

use opos_dllmem as _;
use opos_dllrt as _;

pub mod actctx;
pub mod affinity;
pub mod apiquery;
pub mod atoms;
pub mod attrlist;
pub mod beep;
pub mod calendar;
pub mod child;
pub mod comm;
pub mod computer;
pub mod conbuf;
pub mod confont;
pub mod console;
pub mod copy;
pub mod cpusets;
pub mod culture;
pub mod cycles;
pub mod datefmt;
pub mod delayload;
pub mod directory;
pub mod dllpath;
pub mod drives;
pub mod env;
pub mod errmode;
pub mod error;
pub mod fault;
pub mod fiber;
pub mod file;
pub mod fileinfo;
pub mod find;
pub mod firmware;
pub mod folders;
pub mod global;
pub mod heap;
pub mod inifile;
pub mod io;
pub mod job;
pub mod locked;
pub mod locking;
pub mod mappedname;
pub mod mapping;
pub mod memory;
pub mod message;
pub mod mitigation;
pub mod modules;
pub mod moving;
pub mod msgformat;
pub mod muldiv;
pub mod naming;
pub mod nls;
pub mod notify;
pub mod nt;
pub mod numfmt;
pub mod objects;
pub mod out;
pub mod package;
pub mod path;
pub mod pathcch;
pub mod pipe;
pub mod pipepeer;
pub mod pool;
pub mod power;
pub mod powerreq;
pub mod priority;
pub mod probing;
pub mod process;
pub mod procinfo;
pub mod procquery;
pub mod profile;
pub mod programs;
pub mod remote;
pub mod residence;
pub mod resource;
pub mod search;
pub mod session;
pub mod snapshot;
pub mod sync;
pub mod system;
pub mod textform;
pub mod thread;
pub mod threadopt;
pub mod timerq;
pub mod timezone;
pub mod tls;
pub mod toolhelp;
pub mod topology;
pub mod uilang;
pub mod unsupported;
pub mod version;
pub mod volume;
pub mod wer;
pub mod wow64;
pub mod xstate;

/// The heap that kernel32's own Rust code allocates from (the process heap).
struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is requested by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { nt::RtlAllocateHeap(nt::process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

opos_dllmem::no_unwinding!();

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    match reason {
        // DLL_PROCESS_ATTACH (on the first thread)
        1 => {
            system::init();
            process::init();
            console::init();
            tls::thread_attach();
        }
        // DLL_THREAD_ATTACH
        2 => tls::thread_attach(),
        // DLL_THREAD_DETACH
        3 => {
            actctx::thread_detach();
            tls::thread_detach();
        }
        // DLL_PROCESS_DETACH (on the exiting thread)
        0 => tls::thread_detach(),
        _ => {}
    }
    1
}
