//! OpOS's hid.dll.
//!
//! * [`hidp`]: the HidP_* functions, thin wrappers over `opos-hidp`, which
//!   works on OpOS's own preparsed data (GetRawInputDeviceInfo hands it
//!   out).
//! * [`hidd`]: the HidD_* functions, which talk to an open HID device.
//!   OpOS opens none for programs, so they answer as Windows's do for a
//!   handle that is no HID device's.

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;

pub mod hidd;
pub mod hidp;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
