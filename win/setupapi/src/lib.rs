//! OpOS's setupapi.dll: lists of devices, and INF files.
//!
//! OpOS shows programs no devices: a list can be made, looked through and
//! thrown away as on Windows, but it is always empty, and no device's data
//! is ever one of its own. INF files are read as Windows reads them;
//! nothing here installs what they describe.
//!
//! * `set.rs`: lists of devices and of their interfaces;
//! * `device.rs`: what is asked of one device: it is not there;
//! * `class.rs`: classes of devices: none is known;
//! * `parse.rs`: the text of an INF file; `inf.rs`: open INF files;
//!   `field.rs`: what stands in their lines;
//! * `sys.rs`: imports, errors, tables of handles.
//!
//! The CM_ functions are cfgmgr32's, as on Windows. Left out: installing
//! (files, services, registry entries, drivers), file queues, disk prompts,
//! cabinets, wizards.

#![no_std]

extern crate alloc;

mod class;
mod device;
mod field;
mod inf;
mod parse;
mod set;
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
