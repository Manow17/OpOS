//! Files dropped on a window: DragAcceptFiles, DragQueryFile and the rest,
//! over the DROPFILES memory that WM_DROPFILES carries.
//!
//! Measured on Windows 11 (win/tests/c/shdrop.c): a name's length without
//! its NUL, or as much of it as fits, is the answer, the whole length for no
//! buffer or one of size 0, which stays as it is; an index past the last is
//! 0 and leaves the buffer alone; -1 is the count. DragQueryPoint is FALSE
//! for a point outside the client area, which it gives nevertheless.

use crate::sys::*;
use alloc::vec::Vec;
use opos_shelltext::{from_ansi, narrow, put, put_ansi, to_ansi, wide};

const GWL_EXSTYLE: i32 = -20;
const WS_EX_ACCEPTFILES: isize = 0x10;
const ALL: u32 = u32::MAX;

/// DROPFILES: the names follow it at `files`, an empty one after the last.
#[repr(C)]
#[derive(Clone, Copy)]
struct DropFiles {
    files: u32,
    point: [i32; 2],
    outside_client: i32,
    wide: i32,
}

/// Runs `f` with the DROPFILES in `drop`; None if there is none.
///
/// # Safety
/// `drop` is 0 or global memory with a DROPFILES and its names.
unsafe fn with<R>(drop: usize, f: impl FnOnce(*const DropFiles) -> R) -> Option<R> {
    if drop == 0 {
        return None;
    }
    // SAFETY: the caller's memory, locked while `f` reads it.
    unsafe {
        let p = GlobalLock(drop).cast_const().cast::<DropFiles>();
        if p.is_null() {
            return None;
        }
        let r = f(p);
        GlobalUnlock(drop);
        Some(r)
    }
}

/// The names in `drop`.
///
/// # Safety
/// As [`with`].
unsafe fn names(drop: usize) -> Vec<Vec<u16>> {
    // SAFETY: the caller's memory; each name ends with a NUL and an empty
    // one ends them all.
    let read = |head: *const DropFiles| unsafe {
        let is_wide = (*head).wide != 0;
        let mut p = head.byte_add((*head).files as usize).cast::<u8>();
        let mut all = Vec::new();
        loop {
            let name = if is_wide { wide(p.cast()).to_vec() } else { from_ansi(narrow(p)) };
            if name.is_empty() {
                return all;
            }
            p = p.add((name.len() + 1) * if is_wide { 2 } else { 1 });
            all.push(name);
        }
    };
    // SAFETY: the caller's word.
    unsafe { with(drop, read) }.unwrap_or_default()
}

/// DragQueryFileW.
///
/// # Safety
/// `drop` is 0 or a drop's memory; `out` is null or takes `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryFileW(drop: usize, index: u32, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's word; what is written fits.
    unsafe {
        let names = names(drop);
        if index == ALL {
            return names.len() as u32;
        }
        let Some(name) = names.get(index as usize) else { return 0 };
        if out.is_null() || size == 0 {
            return name.len() as u32;
        }
        let n = name.len().min(size as usize - 1);
        put(out, &name[..n]);
        n as u32
    }
}

/// DragQueryFileA.
///
/// # Safety
/// `drop` is 0 or a drop's memory; `out` is null or takes `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryFileA(drop: usize, index: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's word; what is written fits.
    unsafe {
        let names = names(drop);
        if index == ALL {
            return names.len() as u32;
        }
        let Some(name) = names.get(index as usize) else { return 0 };
        if out.is_null() || size == 0 {
            return name.len() as u32;
        }
        let n = name.len().min(size as usize - 1);
        put_ansi(out, &to_ansi(&name[..n]));
        n as u32
    }
}

/// DragQueryPoint: where the files were dropped.
///
/// # Safety
/// `drop` is 0 or a drop's memory; `point` is null or a POINT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryPoint(drop: usize, point: *mut [i32; 2]) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let Some(head) = with(drop, |p| p.read()) else { return 0 };
        if !point.is_null() {
            point.write(head.point);
        }
        i32::from(head.outside_client == 0)
    }
}

/// DragFinish: frees a drop's memory.
///
/// # Safety
/// `drop` is 0 or a drop's memory, which nobody uses any more.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragFinish(drop: usize) {
    if drop != 0 {
        // SAFETY: the caller's word.
        unsafe { GlobalFree(drop) };
    }
}

/// DragAcceptFiles: whether files can be dropped on `window` is a bit of its
/// extended style, as on Windows.
#[unsafe(no_mangle)]
pub extern "system" fn DragAcceptFiles(window: usize, accept: i32) {
    // SAFETY: plain calls; a bad handle changes nothing.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let new = if accept != 0 { style | WS_EX_ACCEPTFILES } else { style & !WS_EX_ACCEPTFILES };
        if new != style {
            SetWindowLongPtrW(window, GWL_EXSTYLE, new);
        }
    }
}
