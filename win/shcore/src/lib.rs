//! OpOS's shcore.dll: what the shell's DLLs share.
//!
//! * `dpi.rs`: DPI awareness as programs ask for it since Windows 8.1, over
//!   user32's;
//! * `identity.rs`: the process's AppUserModelID, which Windows it is (IsOS);
//! * `stream.rs`: IStream over a source of bytes, `memory.rs` and `file.rs`
//!   the two sources; `istream.rs` the shortcuts for any IStream;
//! * `registry.rs`: SHGetValue, SHSetValue, SHDeleteKey and the like;
//! * `sys.rs`: imports, errors, the lock.
//!
//! shlwapi.dll and shell32.dll export the same functions as forwarders to
//! these, as on Windows.

#![no_std]

extern crate alloc;

mod dpi;
mod file;
mod identity;
mod istream;
mod memory;
mod registry;
mod stream;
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
