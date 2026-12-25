//! Windows drawn into a DC of the caller's: DefWindowProc's WM_PRINT, and
//! PrintWindow.
//!
//! Measured on Windows 11:
//!
//! * WM_PRINT draws the frame, then sends WM_ERASEBKGND and WM_PRINTCLIENT
//!   with the DC's origin moved to the client area (not moved if the frame
//!   was not asked for) and clipped to it, then WM_PRINT to each visible
//!   child, the topmost first, with everything asked for. Without PRF_CLIENT
//!   only the frame is drawn.
//! * PrintWindow makes the window paint itself anew, children too, and
//!   copies what it shows to (0, 0). A hidden window is copied as black. The
//!   answer is 1 even when the DC is none.
//!
//! What of a child lies outside its parent is on no surface of OpOS's, so
//! PrintWindow leaves it out, where Windows draws all of the child.

use crate::ncpaint::print_frame;
use crate::paint::{self, BitBlt, WM_ERASEBKGND};
use crate::sys::*;
use crate::window::{self, send};
use opos_winabi::user as abi;

pub const WM_PRINT: u32 = 0x0317;
const WM_PRINTCLIENT: u32 = 0x0318;

const PRF_CHECKVISIBLE: u32 = 0x1;
const PRF_NONCLIENT: u32 = 0x2;
const PRF_CLIENT: u32 = 0x4;
const PRF_ERASEBKGND: u32 = 0x8;
const PRF_CHILDREN: u32 = 0x10;
const PRF_OWNED: u32 = 0x20;

const ERROR_INVALID_HANDLE: u32 = 6;

const PW_CLIENTONLY: u32 = 0x1;
const PW_RENDERFULLCONTENT: u32 = 0x2;

const GW_HWNDNEXT: u32 = 2;
const GW_CHILD: u32 = 5;

const SRCCOPY: u32 = 0x00CC_0020;
const BLACKNESS: u32 = 0x0000_0042;

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SaveDC(hdc: usize) -> i32;
    fn RestoreDC(hdc: usize, state: i32) -> i32;
    fn OffsetWindowOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    fn IntersectClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn PatBlt(hdc: usize, x: i32, y: i32, cx: i32, cy: i32, rop: u32) -> i32;
}

fn size(r: [i32; 4]) -> (i32, i32) {
    (r[2] - r[0], r[3] - r[1])
}

/// Runs `f` with the DC's origin moved to `at` and, for a size, clipped to
/// the rectangle there.
fn moved(hdc: usize, at: (i32, i32), clip: Option<(i32, i32)>, f: impl FnOnce()) {
    // SAFETY: plain calls; what was there before is not asked for.
    unsafe {
        SaveDC(hdc);
        OffsetWindowOrgEx(hdc, -at.0, -at.1, core::ptr::null_mut());
        if let Some((w, h)) = clip {
            IntersectClipRect(hdc, 0, 0, w, h);
        }
    }
    f();
    // SAFETY: the state saved above.
    unsafe { RestoreDC(hdc, -1) };
}

/// DefWindowProc's WM_PRINT.
pub fn def_print(hwnd: usize, hdc: usize, flags: u32) -> isize {
    let Some(i) = query(hwnd) else { return 0 };
    if flags & PRF_CHECKVISIBLE != 0 && !window::visible(hwnd) {
        return 0;
    }
    let whole = flags & PRF_NONCLIENT != 0;
    let from = |r: [i32; 4]| (r[0] - i.window[0], r[1] - i.window[1]);
    if whole {
        print_frame(hwnd, hdc);
    }
    if flags & PRF_CLIENT != 0 {
        moved(hdc, if whole { from(i.client) } else { (0, 0) }, Some(size(i.client)), || {
            if flags & PRF_ERASEBKGND != 0 {
                send(hwnd, WM_ERASEBKGND, hdc, 0, false);
            }
            send(hwnd, WM_PRINTCLIENT, hdc, flags as isize, false);
        });
        if flags & PRF_CHILDREN != 0 {
            let all = (flags | PRF_NONCLIENT | PRF_CLIENT | PRF_ERASEBKGND) as isize;
            let mut child = window::GetWindow(hwnd, GW_CHILD);
            while child != 0 {
                if let Some(c) = query(child).filter(|c| c.style & window::WS_VISIBLE != 0) {
                    moved(hdc, from(c.window), Some(size(c.window)), || {
                        send(child, WM_PRINT, hdc, all, false);
                    });
                }
                child = window::GetWindow(child, GW_HWNDNEXT);
            }
        }
    }
    if flags & PRF_OWNED != 0 {
        for h in window::list(0, 0, false) {
            if let Some(o) = query(h).filter(|o| o.owner == hwnd as u64 && o.style & window::WS_VISIBLE != 0) {
                moved(hdc, from(o.window), None, || {
                    send(h, WM_PRINT, hdc, flags as isize, false);
                });
            }
        }
    }
    1
}

/// Windows of other processes are refused with ERROR_ACCESS_DENIED: their
/// pixels are not this process's to read. PW_RENDERFULLCONTENT changes
/// nothing, a window's surface having all it shows.
#[unsafe(no_mangle)]
pub extern "system" fn PrintWindow(hwnd: usize, hdc: usize, flags: u32) -> i32 {
    let Some(i) = query(hwnd).filter(|_| hwnd != 0) else {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    if hwnd == window::GetDesktopWindow() {
        return 0;
    }
    if flags & !(PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: a plain call.
    if i.process != unsafe { GetCurrentProcessId() } {
        set_error(ERROR_ACCESS_DENIED);
        return 0;
    }
    let client = flags & PW_CLIENTONLY != 0;
    let (w, h) = size(if client { i.client } else { i.window });
    if !window::visible(hwnd) {
        // SAFETY: a plain call, refused for what is no DC.
        unsafe { PatBlt(hdc, 0, 0, w, h, BLACKNESS) };
        return 1;
    }
    paint::invalidate(hwnd, None, abi::RDW_ERASE | abi::RDW_FRAME | abi::RDW_ALLCHILDREN);
    paint::update_now(hwnd, true);
    let src = paint::get_dc(hwnd, None, paint::DCX_CACHE | paint::DCX_SYSTEM | if client { 0 } else { paint::DCX_WINDOW });
    // SAFETY: plain calls on the window's DC and the caller's.
    if unsafe { BitBlt(hdc, 0, 0, w, h, src, 0, 0, SRCCOPY) } == 0 {
        set_error(ERROR_INVALID_HANDLE);
    }
    paint::release_dc(hwnd, src);
    // The compositor draws a top-level window's frame, not its surface.
    if !client && i.style & window::WS_CHILD == 0 {
        print_frame(hwnd, hdc);
    }
    1
}
