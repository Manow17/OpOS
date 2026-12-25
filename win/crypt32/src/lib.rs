//! OpOS's crypt32.dll: certificates, their stores, chains and encodings.
//!
//! It fails closed: nothing is called valid that was not checked, and what
//! is not there says so (`absent`).

#![no_std]

extern crate alloc;

mod absent;
mod chain;
mod context;
mod decode;
mod der;
mod encode;
mod find;
mod key;
mod layout;
mod name;
mod oid;
mod out;
mod policy;
mod property;
mod query;
mod sign;
mod store;
mod sys;
mod text;
mod usage;
mod x509;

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
