//! Printing: OpOS has no printers, so every DC is a screen's or a bitmap's
//! and refuses to print as Windows's do (measured): SP_ERROR, and
//! ERROR_INVALID_HANDLE for what needs a started document.

use crate::state::with;
use crate::sys::{ERROR_INVALID_HANDLE, set_error};

const SP_ERROR: i32 = -1;

/// Refuses a DC that cannot print; one that is none has an error to it.
fn no_printer(hdc: usize) -> i32 {
    if with(|g| g.dc(hdc).is_none()) {
        set_error(ERROR_INVALID_HANDLE);
    }
    SP_ERROR
}

fn no_document() -> i32 {
    set_error(ERROR_INVALID_HANDLE);
    SP_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn StartDocW(hdc: usize, _info: *const u8) -> i32 {
    no_printer(hdc)
}

#[unsafe(no_mangle)]
pub extern "system" fn StartDocA(hdc: usize, _info: *const u8) -> i32 {
    no_printer(hdc)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetAbortProc(hdc: usize, _proc: usize) -> i32 {
    no_printer(hdc)
}

#[unsafe(no_mangle)]
pub extern "system" fn StartPage(_hdc: usize) -> i32 {
    no_document()
}

#[unsafe(no_mangle)]
pub extern "system" fn EndPage(_hdc: usize) -> i32 {
    no_document()
}

#[unsafe(no_mangle)]
pub extern "system" fn EndDoc(_hdc: usize) -> i32 {
    no_document()
}

#[unsafe(no_mangle)]
pub extern "system" fn AbortDoc(_hdc: usize) -> i32 {
    no_document()
}

/// No escape is known: 0 is what a driver without one answers, to
/// QUERYESCSUPPORT too.
#[unsafe(no_mangle)]
pub extern "system" fn Escape(_hdc: usize, _escape: i32, _size: i32, _data: *const u8, _out: *mut u8) -> i32 {
    0
}

/// As [`Escape`].
#[unsafe(no_mangle)]
pub extern "system" fn ExtEscape(_hdc: usize, _escape: i32, _size: i32, _data: *const u8, _room: i32, _out: *mut u8) -> i32 {
    0
}

/// Drawing is done when its call returns: there is never any to cancel.
#[unsafe(no_mangle)]
pub extern "system" fn CancelDC(hdc: usize) -> i32 {
    if with(|g| g.dc(hdc).is_none()) {
        set_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    1
}
