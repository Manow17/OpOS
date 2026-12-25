//! OpOS's userenv.dll: the user's profile folder and environment.
//!
//! * `folders.rs`: where profiles are;
//! * `environment.rs`: the environment a user's programs start with;
//! * `policy.rs`: group policy and app containers, which are not there;
//! * `sys.rs`: imports, errors, the lock.
//!
//! Left out: loading, making and deleting profiles, lists of policies.

#![no_std]

extern crate alloc;

mod environment;
mod folders;
mod policy;
mod sys;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
