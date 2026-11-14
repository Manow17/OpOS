//! OpOS's vcruntime140_1.dll. Programs built with current compilers import
//! `__CxxFrameHandler4` from here; it is the same function as the one in
//! vcruntime140.dll that handles the older table layout (see build.rs).

#![no_std]

use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
