//! OpOS's uxtheme.dll: visual styles of controls. There are none to draw
//! with (`theme.rs` says why); buffered painting and the parent's
//! background work.
//!
//! * `theme.rs`: themes, which are not there;
//! * `system.rs`: the system's colours, sizes, fonts, the dark mode;
//! * `parent.rs`: what is behind a control;
//! * `buffered.rs`: painting into a bitmap first;
//! * `sys.rs`: imports, errors, the lock.
//!
//! Left out: panning feedback (needs touch), animations' timing, immersive
//! colours.

#![no_std]

extern crate alloc;

mod buffered;
mod parent;
mod sys;
mod system;
mod theme;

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
        buffered::forget_thread();
    }
    1
}
