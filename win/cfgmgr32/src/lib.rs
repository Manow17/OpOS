//! OpOS's cfgmgr32.dll: the tree of devices.
//!
//! OpOS shows programs no devices, so the tree is its root alone: the root
//! has an identifier and a state, but neither parent, child nor sibling,
//! and no list has more in it than the root. Asking for anything else fails
//! as on Windows for a device that is not there.
//!
//! * `node.rs`: one node: finding it, its neighbours, what is known of it;
//! * `list.rs`: lists of devices and of their interfaces;
//! * `change.rs`: what would change a device: refused;
//! * `notify.rs`: wishes to be told of changes;
//! * `cr.rs`: the return codes.
//!
//! Left out: what installs devices, resources, hardware profiles.

#![no_std]

extern crate alloc;

mod change;
mod cr;
mod list;
mod node;
mod notify;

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

/// 4.0, as Windows says since NT 4.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Get_Version() -> u16 {
    0x400
}
