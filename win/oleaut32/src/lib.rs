//! OpOS's oleaut32.dll: Automation's data types and what carries errors.
//!
//! * `bstr.rs`: BSTR strings;
//! * `kind.rs`: the types a VARIANT can have, their sizes, the errors;
//! * `variant.rs`: VARIANT: clearing, copying, changing the type;
//! * `value.rs`: simple values and the rules that turn one into another;
//! * `number.rs`: decimal numbers: as text, from text, rounded;
//! * `convert.rs`: the VarXFromY functions;
//! * `date.rs`: Automation's dates;
//! * `array.rs`, `element.rs`: SAFEARRAY and what lies in one;
//! * `errorinfo.rs`: a thread's error object;
//! * `dispatch.rs`: helpers for IDispatch;
//! * `absent.rs`: what OpOS does not have, and says so;
//! * `sys.rs`: imports, the lock.
//!
//! Left out: DECIMAL's conversions and arithmetic, records, dates from text,
//! the arithmetic of variants (VarAdd and its kin), VarFormat, and what the
//! marshalling code of other machines' proxies calls.

#![no_std]

extern crate alloc;

mod absent;
mod array;
mod bstr;
mod convert;
mod date;
mod dispatch;
mod element;
mod errorinfo;
mod kind;
mod number;
mod sys;
mod value;
mod variant;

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
        errorinfo::forget_thread();
    }
    1
}
