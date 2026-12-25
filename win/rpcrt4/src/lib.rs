//! OpOS's rpcrt4.dll: UUIDs, and what DLLs of COM proxies need to load.
//!
//! * `uuid.rs`: UUIDs and their strings;
//! * `proxy.rs`: the imports of proxy DLLs;
//! * `sys.rs`: imports, the lock.
//!
//! Left out: remote procedure calls themselves.

#![no_std]

mod proxy;
mod sys;
mod uuid;

use opos_dllmem as _;
use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
