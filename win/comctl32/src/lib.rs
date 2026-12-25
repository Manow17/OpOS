//! OpOS's comctl32.dll, as version 6 of Windows's:
//!
//! * `subclass.rs`: procedures before a window's own;
//! * `icon.rs`: icons of the size a program wants.
//!
//! The common controls themselves are not there yet: no list views, trees,
//! toolbars or image lists, and no task dialogs. Whoever asks is told so.
//!
//! Measured on Windows 11 (`win/tests/c/subclass.c`).

#![no_std]

extern crate alloc;

mod icon;
mod subclass;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// InitCommonControls: makes nothing, and has no way to say so. A window of
/// one of the classes will not come into being.
#[unsafe(no_mangle)]
pub extern "system" fn InitCommonControls() {}

/// InitCommonControlsEx: FALSE, for the classes are not there.
#[unsafe(no_mangle)]
pub extern "system" fn InitCommonControlsEx(_which: *const [u32; 2]) -> i32 {
    0
}

/// No task dialog is shown. A program that has no other way to ask must take
/// that as no answer: the button is 0, as Windows has it after an error.
///
/// # Safety
/// `button` is null or takes a number.
unsafe fn no_dialog(button: *mut i32, error: i32) -> i32 {
    if !button.is_null() {
        // SAFETY: the caller's place.
        unsafe { button.write(0) };
    }
    error
}

/// # Safety
/// `button` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TaskDialog(
    _owner: usize,
    _module: usize,
    _title: *const u16,
    _instruction: *const u16,
    _content: *const u16,
    _buttons: u32,
    _icon: *const u16,
    button: *mut i32,
) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_dialog(button, E_NOTIMPL) }
}

/// # Safety
/// `config` is null or a TASKDIALOGCONFIG, `button` is null or takes a
/// number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TaskDialogIndirect(config: *const u32, button: *mut i32, _radio: *mut i32, _checked: *mut i32) -> i32 {
    /// Bytes of a TASKDIALOGCONFIG, which is packed.
    const SIZE: u32 = 160;
    // SAFETY: the caller's word; the size stands first.
    unsafe {
        let right = !config.is_null() && config.read_unaligned() == SIZE;
        no_dialog(button, if right { E_NOTIMPL } else { E_INVALIDARG })
    }
}
