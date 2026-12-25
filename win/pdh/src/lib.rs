//! OpOS's pdh.dll: performance counters. Windows's are written by its
//! drivers and services; OpOS has none, so a query opens and closes, but no
//! counter can be added to it, and an empty query has no data to collect.
//!
//! * `query.rs`: the queries;
//! * `counter.rs`: names of counters, and what is read of one.
//!
//! Measured on Windows 11 (`win/tests/c/counters.c`).

#![no_std]

extern crate alloc;

mod counter;
mod query;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const PDH_NO_DATA: i32 = 0x8000_07D5_u32 as i32;
const PDH_CSTATUS_NO_OBJECT: i32 = 0xC000_0BB8_u32 as i32;
const PDH_MEMORY_ALLOCATION_FAILURE: i32 = 0xC000_0BBB_u32 as i32;
const PDH_INVALID_HANDLE: i32 = 0xC000_0BBC_u32 as i32;
const PDH_INVALID_ARGUMENT: i32 = 0xC000_0BBD_u32 as i32;
const PDH_CSTATUS_BAD_COUNTERNAME: i32 = 0xC000_0BC0_u32 as i32;
const PDH_FILE_NOT_FOUND: i32 = 0xC000_0BD1_u32 as i32;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
