//! The cursor: the system's cursors and programs' own (icon.rs keeps their
//! pictures, the kernel gets one when a thread first shows it), SetCursor,
//! ShowCursor, where it is and ClipCursor.
//!
//! Measured on Windows 11: win/tests/c/clipcur.c and curown.c.

use crate::icon;
use crate::input::{HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, call};
use crate::sys::*;
use opos_winabi::gui;
use opos_winabi::rawinput::{CURSOR_SHOWING, IN_CURSOR_INFO, IN_GET_CLIP, IN_SET_CLIP, IN_SHOW_CURSOR, OWN_CURSOR};
use opos_winabi::user as abi;

/// Cursor handles of the system cursors: this base and the IDC_* number.
const CURSOR_BASE: usize = 0x0C00_0000;
/// Handles of other processes' cursors (GetCursorInfo): this and the shape.
const OTHERS_BASE: usize = 0x0D00_0000;
const SYSTEM_CURSORS: [u32; 14] = [
    gui::CURSOR_ARROW,
    gui::CURSOR_IBEAM,
    gui::CURSOR_WAIT,
    gui::CURSOR_CROSS,
    gui::CURSOR_UPARROW,
    gui::CURSOR_SIZENWSE,
    gui::CURSOR_SIZENESW,
    gui::CURSOR_SIZEWE,
    gui::CURSOR_SIZENS,
    gui::CURSOR_SIZEALL,
    gui::CURSOR_NO,
    gui::CURSOR_HAND,
    gui::CURSOR_APPSTARTING,
    gui::CURSOR_HELP,
];

/// The handle of a shape: a system cursor's, one of this process's own, or
/// one that stands for another process's.
fn handle_of(shape: u32) -> usize {
    match shape {
        0 => 0,
        s if s < OWN_CURSOR => CURSOR_BASE | s as usize,
        s => icon::of_shape(s).unwrap_or(OTHERS_BASE | s as usize),
    }
}

/// The shape SetCursor gives the kernel for a handle; a program's own
/// cursor (or icon) gets one the first time.
fn shape_of(handle: usize) -> Option<u32> {
    if handle == 0 {
        return Some(0);
    }
    if is_system(handle) {
        return Some((handle & 0xFFFF) as u32);
    }
    others(handle).or_else(|| icon::shape(handle))
}

/// The shape of another process's cursor.
pub fn others(handle: usize) -> Option<u32> {
    (handle & 0xFF00_0000 == OTHERS_BASE).then_some((handle & 0xFF_FFFF) as u32)
}

/// The handle of system cursor `id` (IDC_*).
pub fn system(id: usize) -> usize {
    CURSOR_BASE | id
}

/// Whether a handle is a system cursor's.
pub fn is_system(handle: usize) -> bool {
    handle & !0xFFFF == CURSOR_BASE && SYSTEM_CURSORS.contains(&((handle & 0xFFFF) as u32))
}

/// Sets the cursor a frame's hit test shows.
pub fn for_frame(hit: isize) {
    let _ = set_shape(match hit {
        HTLEFT | HTRIGHT => gui::CURSOR_SIZEWE,
        HTTOP | HTBOTTOM => gui::CURSOR_SIZENS,
        HTTOPLEFT | HTBOTTOMRIGHT => gui::CURSOR_SIZENWSE,
        HTTOPRIGHT | HTBOTTOMLEFT => gui::CURSOR_SIZENESW,
        _ => gui::CURSOR_ARROW,
    });
}

// The kernel keeps each thread's cursor (IDC_WAIT until its first
// SetCursor) and ShowCursor count, and shows those of the thread the mouse
// goes to: what other threads choose is seen when the pointer comes to
// them (measured on Windows 11, win/tests/c/clipcur.c).

const ERROR_NOACCESS: u32 = 998;
const ERROR_INVALID_CURSOR_HANDLE: u32 = 1402;

/// The thread's cursor from now on; returns the one before.
fn set_shape(shape: u32) -> Result<u32, ()> {
    call(abi::IN_SET_CURSOR, shape as usize, 0, 0).map(|s| s as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCursor(cursor: usize) -> usize {
    let Some(shape) = shape_of(cursor) else {
        set_error(ERROR_INVALID_CURSOR_HANDLE);
        return 0;
    };
    let Ok(old) = set_shape(shape) else { return 0 };
    let old = handle_of(old);
    // One that was destroyed while it was in use goes now (measured: and is
    // not told of).
    if old != cursor && icon::end_dying(old) { 0 } else { old }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCursor() -> usize {
    handle_of(call(abi::IN_CURSOR, 0, 0, 0).unwrap_or(0) as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowCursor(show: i32) -> i32 {
    let step: isize = if show != 0 { 1 } else { -1 };
    call(IN_SHOW_CURSOR, step as usize, 0, 0).unwrap_or(0) as i32
}

unsafe fn load(instance: usize, name: usize, ansi: bool) -> usize {
    if instance == 0 {
        if name < 0x10000 && SYSTEM_CURSORS.contains(&(name as u32)) {
            return handle_of(name as u32);
        }
        set_error(ERROR_RESOURCE_NAME_NOT_FOUND);
        return 0;
    }
    // SAFETY: the caller's name.
    unsafe { icon::load(instance, name, CX_CURSOR, CX_CURSOR, true, ansi, false) }
}

const ERROR_RESOURCE_NAME_NOT_FOUND: u32 = 1814;
/// SM_CXCURSOR and SM_CYCURSOR.
pub const CX_CURSOR: i32 = 32;

/// # Safety
/// `name` is a number or a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorW(instance: usize, name: usize) -> usize {
    // SAFETY: forwarded.
    unsafe { load(instance, name, false) }
}

/// # Safety
/// `name` is a number or a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorA(instance: usize, name: usize) -> usize {
    // SAFETY: forwarded.
    unsafe { load(instance, name, true) }
}

/// A cursor from a mask and an image of one bit a pixel.
///
/// # Safety
/// The bits are as many as the size asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateCursor(_instance: usize, hot_x: i32, hot_y: i32, w: i32, h: i32, and: *const u8, xor: *const u8) -> usize {
    // SAFETY: the caller's bits.
    unsafe { icon::from_bits(w, h, 1, and, xor, Some((hot_x, hot_y))) }
}

/// The cursor the thread shows is destroyed only when it takes another (the
/// answer is 0 without an error, as Windows's); the system's never.
#[unsafe(no_mangle)]
pub extern "system" fn DestroyCursor(cursor: usize) -> i32 {
    icon::DestroyIcon(cursor)
}

/// Any thread may clip the cursor, in front or not; the clip ends when the
/// foreground goes to another thread. The kernel cuts the rectangle to the
/// screen (and does not clip to one outside it or turned inside out).
#[unsafe(no_mangle)]
pub extern "system" fn ClipCursor(rect: *const [i32; 4]) -> i32 {
    i32::from(call(IN_SET_CLIP, rect as usize, 0, 0).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipCursor(rect: *mut [i32; 4]) -> i32 {
    i32::from(call(IN_GET_CLIP, rect as usize, 0, 0).is_ok())
}

/// Where the cursor is (screen).
pub fn cursor_point() -> (i32, i32) {
    cursor_pos()
}

fn cursor_pos() -> (i32, i32) {
    let v = call(abi::IN_CURSOR_POS, 0, 0, 0).unwrap_or(0);
    (v as u32 as i32, (v >> 32) as u32 as i32)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCursorPos(p: *mut [i32; 2]) -> i32 {
    if p.is_null() {
        set_error(ERROR_NOACCESS);
        return 0;
    }
    let (x, y) = cursor_pos();
    // SAFETY: the caller's point.
    unsafe { p.write([x, y]) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPhysicalCursorPos(p: *mut [i32; 2]) -> i32 {
    // SAFETY: forwarded.
    unsafe { GetCursorPos(p) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCursorPos(x: i32, y: i32) -> i32 {
    i32::from(call(abi::IN_SET_CURSOR_POS, x as isize as usize, y as isize as usize, 0).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPhysicalCursorPos(x: i32, y: i32) -> i32 {
    SetCursorPos(x, y)
}

/// CURSORINFO.
#[repr(C)]
pub struct CursorInfo {
    size: u32,
    flags: u32,
    cursor: usize,
    pos: [i32; 2],
}

/// The cursor on the screen, whichever thread's it is: none, and not
/// CURSOR_SHOWING, while it is hidden by a count or by SetCursor(NULL).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCursorInfo(out: *mut CursorInfo) -> i32 {
    if out.is_null() {
        set_error(ERROR_NOACCESS);
        return 0;
    }
    // SAFETY: the caller's structure starts with its size.
    if unsafe { (*out).size } as usize != size_of::<CursorInfo>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let v = call(IN_CURSOR_INFO, 0, 0, 0).unwrap_or(0);
    let shape = if v >> 32 & CURSOR_SHOWING != 0 { v as u32 } else { 0 };
    let (x, y) = cursor_pos();
    // SAFETY: the caller's structure, as its size says.
    unsafe {
        (*out).flags = u32::from(shape != 0);
        (*out).cursor = handle_of(shape);
        (*out).pos = [x, y];
    }
    1
}
