//! OpOS's shlwapi.dll: path, URL and string helpers.
//!
//! * `unit.rs`: one body for a function's A and W names;
//! * `parts.rs`, `shape.rs`: what a path is made of, paths made from paths;
//!   `paths.rs` the Path functions over them, `disk.rs` those that look on
//!   the disk;
//! * `url.rs`: escaping, files' URLs;
//! * `search.rs`, `compare.rs`, `number.rs`: the Str functions;
//! * `assoc.rs`: what opens a kind of file;
//! * `objects.rs`: QISearch, the shell folders' strings;
//! * `sys.rs`: imports, errors.
//!
//! The streams and the registry's shortcuts are shcore.dll's (build.rs
//! forwards them), as on Windows. Left out: what draws (PathCompactPath,
//! palettes, message boxes), wnsprintf and its kin, the SHReg*US* functions,
//! UrlCanonicalize, UrlCombine and the rest of the URLs' parts.

#![no_std]

extern crate alloc;

mod assoc;
mod compare;
mod disk;
mod number;
mod objects;
mod parts;
mod paths;
mod search;
mod shape;
mod sys;
mod unit;
mod url;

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
