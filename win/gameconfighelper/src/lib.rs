//! OpOS's gameconfighelper.dll: the configuration that a game from the
//! Microsoft Store has in its package. OpOS has no packages.
//!
//! Measured on Windows 11 (`win/tests/c/absent.c`): whatever name is asked
//! for, in a program without a package the answer is that there is none.

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;

/// HRESULT of ERROR_FILE_NOT_FOUND.
const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Finds no configuration, and writes nothing. The function has no
/// documentation: its arguments are not looked at.
#[unsafe(no_mangle)]
pub extern "system" fn OpenGameConfigForPackage() -> i32 {
    NOT_FOUND
}
