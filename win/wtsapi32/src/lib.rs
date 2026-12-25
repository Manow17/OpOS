//! OpOS's wtsapi32.dll: the session a program runs in. OpOS has one, number
//! 1, at the machine's own screen; it is never remote, locked or left.
//!
//! * `query.rs`: what is known of the session;
//! * `list.rs`: the list of sessions;
//! * `notify.rs`: windows that want to hear of changes;
//! * `sys.rs`: what this DLL calls, memory for the caller.
//!
//! Other computers' sessions are not reached: as on Windows without remote
//! desktops, the server's handle is not looked at.
//!
//! Measured on Windows 11 (`win/tests/c/wtsinfo.c`).

#![no_std]

extern crate alloc;

mod list;
mod notify;
mod query;
mod sys;

use opos_dllmem as _;
use opos_dllrt as _;
use sys::fail;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

// A user's token is for the system alone.
opos_shelltext::refused! {
    fail(ERROR_PRIVILEGE_NOT_HELD) => i32;
    WTSQueryUserToken(u32, Any);
}

opos_shelltext::refused! {
    fail(ERROR_NOT_SUPPORTED) => i32;
    WTSSendMessageW(usize, u32, Any, u32, Any, u32, u32, u32, Any, i32);
    WTSEnumerateProcessesW(usize, u32, u32, Any, Any);
}
