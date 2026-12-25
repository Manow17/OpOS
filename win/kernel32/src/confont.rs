//! What the console's window looks like, for programs that ask: it is never
//! full screen, and its font is the terminal's, whatever a program would like.
//!
//! Measured on Windows 11 (k32query.c): the size in CONSOLE_FONT_INFOEX is
//! looked at before the handle is.

use crate::console::GetConsoleMode;
use crate::error::{ERROR_INVALID_PARAMETER, refuse};
use opos_winabi::console::Coord;

/// The terminal's cells, in pixels at 96 dpi.
const CELL: Coord = Coord { x: 8, y: 16 };
const FACE: &str = "Consolas";
/// FF_MODERN, TMPF_VECTOR and TMPF_TRUETYPE.
const FAMILY: u32 = 0x36;
const FW_NORMAL: u32 = 400;

/// CONSOLE_FONT_INFOEX.
#[repr(C)]
pub struct FontInfo {
    pub size_of: u32,
    pub number: u32,
    pub size: Coord,
    pub family: u32,
    pub weight: u32,
    pub face: [u16; 32],
}

/// # Safety
/// `mode` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleDisplayMode(mode: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { mode.write_unaligned(0) };
    1
}

/// # Safety
/// `info` is null or a CONSOLE_FONT_INFOEX with its size set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentConsoleFontEx(console: usize, _largest: i32, info: *mut FontInfo) -> i32 {
    // SAFETY: the caller's contract; the size is the first field.
    if info.is_null() || unsafe { info.cast::<u32>().read_unaligned() } as usize != size_of::<FontInfo>() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let mut mode = 0;
    // SAFETY: a valid out pointer.
    if unsafe { GetConsoleMode(console, &mut mode) } == 0 {
        return 0;
    }
    let mut face = [0; 32];
    face.iter_mut().zip(FACE.encode_utf16()).for_each(|(to, c)| *to = c);
    // SAFETY: the caller's structure.
    unsafe { info.write_unaligned(FontInfo { size_of: size_of::<FontInfo>() as u32, number: 0, size: CELL, family: FAMILY, weight: FW_NORMAL, face }) };
    1
}
