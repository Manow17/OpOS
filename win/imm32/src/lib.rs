//! OpOS's imm32.dll: input methods. There are none; programs find what they
//! find on Windows with a layout that has none.
//!
//! * `context.rs`: input contexts and the windows they belong to;
//! * `state.rs`: what a context remembers;
//! * `method.rs`: what an input method would answer;
//! * `sys.rs`: imports, errors, the lock.
//!
//! Left out: what input methods themselves call (ImmLockIMC and its kin),
//! soft keyboards, hot keys' settings, the undocumented Ctf functions.

#![no_std]

extern crate alloc;

mod context;
mod method;
mod state;
mod sys;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const DLL_THREAD_DETACH: u32 = 3;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    if reason == DLL_THREAD_DETACH {
        context::forget_thread();
    }
    1
}
