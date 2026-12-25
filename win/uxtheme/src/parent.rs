//! DrawThemeParentBackground: a control's parent paints what is behind the
//! control.
//!
//! Measured on Windows 11 (win/tests/c/uxparent.c): the parent gets
//! WM_ERASEBKGND and WM_PRINTCLIENT with the control's DC, whose origin is
//! moved to the parent's client area and which is clipped to the rectangle;
//! the answer is S_FALSE if that is all. With DTPB_USECTLCOLORSTATIC it gets
//! WM_CTLCOLORSTATIC too, whose brush fills the rectangle; then it is S_OK.
//! With DTPB_WINDOWDC the DC's origin is the window's corner instead of the
//! client area's. A window without a parent has nothing behind it: S_OK.

use crate::sys::*;

const WM_ERASEBKGND: u32 = 0x14;
const WM_CTLCOLORSTATIC: u32 = 0x138;
const WM_PRINTCLIENT: u32 = 0x318;
const PRF_CLIENT: isize = 4;
const DTPB_WINDOWDC: u32 = 1;
const DTPB_USECTLCOLORSTATIC: u32 = 2;

/// DrawThemeParentBackground.
///
/// # Safety
/// `rect` is null (everything) or a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawThemeParentBackground(window: usize, dc: usize, rect: *const Rect) -> i32 {
    // SAFETY: the caller's word.
    unsafe { DrawThemeParentBackgroundEx(window, dc, 0, rect) }
}

/// DrawThemeParentBackgroundEx.
///
/// # Safety
/// `rect` is null (everything) or a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawThemeParentBackgroundEx(window: usize, dc: usize, flags: u32, rect: *const Rect) -> i32 {
    if !is_window(window) || dc == 0 {
        return E_HANDLE;
    }
    // SAFETY: the caller's rectangle, plain calls and locals. The DC gets
    // back the state it had.
    unsafe {
        let parent = GetParent(window);
        if parent == 0 {
            return S_OK;
        }
        let clip = |dc: usize| {
            if !rect.is_null() {
                let [left, top, right, bottom] = rect.read_unaligned();
                IntersectClipRect(dc, left, top, right, bottom);
            }
        };
        let mut corner = [0; 2];
        if flags & DTPB_WINDOWDC != 0 {
            let mut outer = [0; 4];
            GetWindowRect(window, &mut outer);
            corner = [outer[0], outer[1]];
        }
        MapWindowPoints(if flags & DTPB_WINDOWDC != 0 { 0 } else { window }, parent, &mut corner, 1);
        let saved = SaveDC(dc);
        clip(dc);
        OffsetViewportOrgEx(dc, -corner[0], -corner[1], core::ptr::null_mut());
        SendMessageW(parent, WM_ERASEBKGND, dc, 0);
        SendMessageW(parent, WM_PRINTCLIENT, dc, PRF_CLIENT);
        RestoreDC(dc, saved);
        if flags & DTPB_USECTLCOLORSTATIC == 0 {
            return S_FALSE;
        }
        let saved = SaveDC(dc);
        clip(dc);
        let brush = SendMessageW(parent, WM_CTLCOLORSTATIC, dc, window as isize) as usize;
        if brush != 0 {
            let mut all = [0; 4];
            GetClientRect(window, &mut all);
            FillRect(dc, if rect.is_null() { &all } else { rect }, brush);
        }
        RestoreDC(dc, saved);
        if brush != 0 { S_OK } else { S_FALSE }
    }
}
