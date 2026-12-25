//! OpOS's propsys.dll: values with a type, the keys they are kept under, and
//! a store for them in memory.
//!
//! * `value.rs`: what a PROPVARIANT or VARIANT says;
//! * `number.rs`, `text.rs`: that as a number, as a text;
//! * `convert.rs`: that as another PROPVARIANT, and new ones;
//! * `compare.rs`: which of two comes first;
//! * `key.rs`: property keys, their texts and names;
//! * `store.rs`: the store in memory;
//! * `sys.rs`: what this DLL calls, its errors.
//!
//! OpOS has no list of properties with names and descriptions: every key is
//! one that Windows does not know either, whose values are shown as they
//! are.
//!
//! Measured on Windows 11 (`win/tests/c/propval.c`).

#![no_std]

extern crate alloc;

mod compare;
mod convert;
mod key;
mod number;
mod store;
mod sys;
mod text;
mod value;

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
