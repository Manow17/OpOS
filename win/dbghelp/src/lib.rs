//! OpOS's dbghelp.dll: which function an address belongs to, and who called
//! it.
//!
//! * `session.rs`: a process whose symbols are looked at, its modules;
//! * `image.rs`: a module's exports, from memory or from its file;
//! * `symbol.rs`: symbols by address and by name;
//! * `module.rs`: what is known of a module;
//! * `walk.rs`: a thread's frames, one after the other;
//! * `undecorate.rs`: C++ names as they were written;
//! * `header.rs`: the parts of an image;
//! * `misc.rs`: what is left, and what OpOS does not have;
//! * `text.rs`: strings in both alphabets; `sys.rs`: imports, the lock.
//!
//! The only symbols are the exports: OpOS reads no PDB files, so there are
//! no lines, no types and no local names. Dumps are not written.

#![no_std]

extern crate alloc;

mod header;
mod image;
mod misc;
mod module;
mod session;
mod symbol;
mod sys;
mod text;
mod undecorate;
mod walk;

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
