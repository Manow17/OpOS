//! Drop targets (RegisterDragDrop) and storage media (ReleaseStgMedium).
//!
//! Nothing can be dragged in OpOS yet: a window's drop target is kept, as
//! programs expect, and never called; DoDragDrop ends at once, as a drag
//! that was given up. Measured on Windows 11 (win/tests/c/oledrag.c):
//! without OleInitialize (CoInitialize is not enough) there is no memory
//! for a target; a window that is gone took its target with it.

use crate::sys::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

const DRAGDROP_E_NOTREGISTERED: i32 = 0x8004_0100_u32 as i32;
const DRAGDROP_E_ALREADYREGISTERED: i32 = 0x8004_0101_u32 as i32;
const DRAGDROP_E_INVALIDHWND: i32 = 0x8004_0102_u32 as i32;
const DRAGDROP_S_CANCEL: i32 = 0x0004_0101;

/// Calls `name` of a DLL with a handle, if the program has loaded the DLL
/// (one without user32 has no windows, one without gdi32 no bitmaps); else
/// 0.
fn ask(dll: &str, name: &core::ffi::CStr, handle: usize) -> i32 {
    // SAFETY: a call of one handle (IsWindow, DeleteObject), found by name.
    unsafe {
        let f = match GetModuleHandleW(wide_z(dll).as_ptr()) {
            0 => 0,
            module => GetProcAddress(module, name.as_ptr().cast()),
        };
        if f == 0 {
            return 0;
        }
        core::mem::transmute::<usize, unsafe extern "system" fn(usize) -> i32>(f)(handle)
    }
}

/// Windows and their targets.
static TARGETS: Lock<Vec<(usize, Com)>> = Lock::new(Vec::new());

fn exists(hwnd: usize) -> bool {
    ask("user32.dll", c"IsWindow", hwnd) != 0
}

/// Gives back the targets of windows that are gone.
fn clean() {
    let gone: Vec<_> = TARGETS.lock().extract_if(.., |t| !exists(t.0)).collect();
    drop(gone);
}

/// # Safety
/// `target` is null or an IDropTarget.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterDragDrop(hwnd: usize, target: *mut c_void) -> i32 {
    if !crate::apartment::has_ole() {
        return E_OUTOFMEMORY;
    }
    if target.is_null() {
        return E_INVALIDARG;
    }
    if !exists(hwnd) {
        return DRAGDROP_E_INVALIDHWND;
    }
    clean();
    if TARGETS.lock().iter().any(|t| t.0 == hwnd) {
        return DRAGDROP_E_ALREADYREGISTERED;
    }
    // SAFETY: the caller's object.
    if let Some(t) = unsafe { Com::share(target) } {
        TARGETS.lock().push((hwnd, t));
    }
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RevokeDragDrop(hwnd: usize) -> i32 {
    if !exists(hwnd) {
        clean();
        return DRAGDROP_E_INVALIDHWND;
    }
    let found = {
        let mut targets = TARGETS.lock();
        targets.iter().position(|t| t.0 == hwnd).map(|i| targets.remove(i))
    };
    // (Given back here, with the lock open.)
    if found.is_some() { S_OK } else { DRAGDROP_E_NOTREGISTERED }
}

/// # Safety
/// `effect` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DoDragDrop(data: *mut c_void, source: *mut c_void, _allowed: u32, effect: *mut u32) -> i32 {
    if data.is_null() || source.is_null() || effect.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's number.
    unsafe { effect.write(0) };
    DRAGDROP_S_CANCEL
}

/// STGMEDIUM.
#[repr(C)]
pub struct Medium {
    kind: u32,
    value: usize,
    owner: *mut c_void,
}

const TYMED_HGLOBAL: u32 = 1;
const TYMED_FILE: u32 = 2;
const TYMED_ISTREAM: u32 = 4;
const TYMED_ISTORAGE: u32 = 8;
const TYMED_GDI: u32 = 16;

/// Gives a medium back: what it holds is the caller's, or belongs to an
/// owner that is told instead; a stream's or storage's reference and a
/// file's name are the caller's in any case. (OpOS has no metafiles:
/// nothing can hold one.)
///
/// # Safety
/// `medium` is null or a STGMEDIUM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseStgMedium(medium: *mut Medium) {
    // SAFETY: the caller's structure and what it says it holds.
    unsafe {
        let Some(m) = medium.as_mut() else { return };
        let own = m.owner.is_null();
        match m.kind {
            TYMED_HGLOBAL if own => {
                GlobalFree(m.value);
            }
            TYMED_GDI if own => {
                ask("gdi32.dll", c"DeleteObject", m.value);
            }
            TYMED_FILE => {
                if own && m.value != 0 {
                    DeleteFileW(m.value as *const u16);
                }
                crate::memory::CoTaskMemFree(m.value as *mut c_void);
            }
            TYMED_ISTREAM | TYMED_ISTORAGE => drop(Com::own(m.value as *mut c_void)),
            _ => {}
        }
        m.kind = 0;
        drop(Com::own(core::mem::replace(&mut m.owner, null_mut())));
    }
}
