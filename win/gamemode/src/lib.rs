//! OpOS's gamemode.dll: a program asks whether it is in Game Mode
//! (expandedresources.h). Which program is a game is the kernel's to say
//! (`gui::gamemode`).
//!
//! Measured on Windows 11 (gamemode.c):
//! * The result is written without a look at the pointer: a bad one is an
//!   access violation in the caller, not an error.
//! * ReleaseExclusiveCpuSets is refused with E_ACCESSDENIED: it takes a
//!   capability that only packaged programs can have, by agreement with
//!   Microsoft.
//!
//! Unlike Windows: a game shares every processor with the others here, so
//! the number of its own is 0, which Microsoft documents for "none".

#![no_std]

mod sys;

use opos_dllmem as _;
use opos_dllrt as _;

const S_OK: i32 = 0;
const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Whether the calling program is in Game Mode. Games ask with every frame.
///
/// # Safety
/// `has` is the caller's BOOL, at any address.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HasExpandedResources(has: *mut i32) -> i32 {
    // SAFETY: a plain call.
    let me = u64::from(unsafe { sys::GetCurrentProcessId() });
    // SAFETY: the caller's contract.
    unsafe { has.write_unaligned(i32::from(sys::game() == Some(me))) };
    S_OK
}

/// How many processors a game gets for itself.
///
/// # Safety
/// `count` is the caller's ULONG, at any address.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExpandedResourceExclusiveCpuCount(count: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { count.write_unaligned(0) };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseExclusiveCpuSets() -> i32 {
    E_ACCESSDENIED
}
