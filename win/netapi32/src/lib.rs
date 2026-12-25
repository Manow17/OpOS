//! OpOS's netapi32.dll: what the computer is in its network. It is in no
//! domain, but in the workgroup every Windows is in at first; it shares
//! nothing, and its accounts are not told or changed.
//!
//! * `buffer.rs`: the memory all answers come in;
//! * `station.rs`: the computer, its workgroup, its domain;
//! * `accounts.rs`: users, groups, shares.
//!
//! Other computers are not reached: a server's name other than this
//! computer's leads nowhere (ERROR_BAD_NETPATH).
//!
//! Measured on Windows 11 (`win/tests/c/netinfo.c`).

#![no_std]

extern crate alloc;

mod accounts;
mod buffer;
mod station;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const NERR_SUCCESS: u32 = 0;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_BAD_NETPATH: u32 = 53;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_LEVEL: u32 = 124;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
