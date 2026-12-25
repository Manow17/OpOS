//! The mouse: what happens when a thread takes a mouse message, hit
//! testing (WM_NCHITTEST), WM_SETCURSOR (cursor.rs has the rest of the
//! cursor), activation by a click (WM_MOUSEACTIVATE), capture,
//! TrackMouseEvent, WindowFromPoint, and SendInput and mouse_event.
//!
//! The kernel's raw input thread posts a mouse message to the thread of
//! the window under the cursor (or of the capture window) in its client
//! form; user32 finishes it when the thread takes it, in the order
//! measured on Windows 11 (win/tests/c/inhit.c and insend.c):
//!
//! 1. WM_NCHITTEST to the window (not for a captured mouse). HTTRANSPARENT gives the message to the window
//!    below; a disabled window gets none (HTERROR).
//! 2. For a button going down: WM_PARENTNOTIFY up the parents of a child
//!    window (unless WS_EX_NOPARENTNOTIFY), then, unless the window is the
//!    thread's active window, WM_MOUSEACTIVATE, whose answer may activate
//!    its top-level window (WA_CLICKACTIVE) and may eat the message.
//! 3. WM_SETCURSOR (not for the wheel or a captured mouse), with the hit
//!    test and the client form of the message.
//! 4. The message: a client message in client coordinates (HTCLIENT or
//!    a captured mouse), else the WM_NC* message with the hit test in
//!    wParam and the point on the screen; the wheel keeps the screen
//!    point. A second click within the double-click time and rectangle
//!    is a WM_*BUTTONDBLCLK (for the client area only with CS_DBLCLKS).

use crate::focus;
use crate::message::Msg;
use crate::sys::*;
use crate::window;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::user as abi;

pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_MOUSEACTIVATE: u32 = 0x0021;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_NCHITTEST: u32 = 0x0084;
pub const WM_NCMOUSEMOVE: u32 = 0x00A0;
pub const WM_NCLBUTTONDOWN: u32 = 0x00A1;
pub const WM_NCLBUTTONUP: u32 = 0x00A2;
pub const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
pub const WM_NCRBUTTONUP: u32 = 0x00A5;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const WM_CAPTURECHANGED: u32 = 0x0215;

pub const HTERROR: isize = -2;
pub const HTTRANSPARENT: isize = -1;
pub const HTNOWHERE: isize = 0;
pub const HTCLIENT: isize = 1;
pub const HTCAPTION: isize = 2;
pub const HTSYSMENU: isize = 3;
pub const HTMENU: isize = 5;
pub const HTHSCROLL: isize = 6;
pub const HTVSCROLL: isize = 7;
pub const HTGROWBOX: isize = 4;
pub const HTMINBUTTON: isize = 8;
pub const HTMAXBUTTON: isize = 9;
pub const HTLEFT: isize = 10;
pub const HTRIGHT: isize = 11;
pub const HTTOP: isize = 12;
pub const HTTOPLEFT: isize = 13;
pub const HTTOPRIGHT: isize = 14;
pub const HTBOTTOM: isize = 15;
pub const HTBOTTOMLEFT: isize = 16;
pub const HTBOTTOMRIGHT: isize = 17;
pub const HTBORDER: isize = 18;
pub const HTCLOSE: isize = 20;

const MA_ACTIVATE: isize = 1;
const MA_ACTIVATEANDEAT: isize = 2;
const MA_NOACTIVATE: isize = 3;
const MA_NOACTIVATEANDEAT: isize = 4;

const WS_CAPTION: u32 = 0x00C0_0000;
const WS_THICKFRAME: u32 = 0x0004_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_HSCROLL: u32 = 0x0010_0000;
const WS_MINIMIZE: u32 = 0x2000_0000;
const WS_EX_NOPARENTNOTIFY: u32 = 0x4;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const CS_DBLCLKS: u32 = 0x8;
const GCL_STYLE: i32 = -26;
const GCLP_HCURSOR: i32 = -12;

/// The double-click time (GetDoubleClickTime) and rectangle
/// (SM_CXDOUBLECLK).
pub const DOUBLE_CLICK_MS: u32 = 500;
const DOUBLE_CLICK_SIZE: i32 = 4;
/// The hover time TrackMouseEvent's HOVER_DEFAULT stands for.
pub const HOVER_MS: u32 = 400;

/// Sends a message user32 makes itself (no pointers to text).
fn send(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    window::send(hwnd, msg, wp, lp, false)
}

pub fn makelong(lo: i32, hi: i32) -> isize {
    ((lo as u32 & 0xFFFF) | ((hi as u32 & 0xFFFF) << 16)) as i32 as isize
}

pub fn call(op: u32, a: usize, b: usize, c: usize) -> Result<u64, ()> {
    let mut out = 0u64;
    // SAFETY: a valid out value; the kernel checks the rest.
    check(unsafe { NtUserInput(op as usize, a, b, c, &mut out as *mut u64 as usize) })?;
    Ok(out)
}

// ------------------------------------------------------- hit testing ----

/// DefWindowProc's WM_NCHITTEST: what is at screen point (x, y) of the
/// window. Measured on Windows 11 at 96 DPI (win/tests/c/inhit.c) for a
/// sizing frame `b` pixels wide (8 with a caption, 7 without): the
/// corners of a captioned window reach 19 pixels in from the left and 18
/// from the right along the top (b + 1 rows) and the caption's sides, and
/// 18 and 17 along the bottom; the caption buttons (36 wide, the close
/// button 35, 22 high from the frame's inner edge) win over the frame's
/// last row; without a caption the corners are b + 22 in both directions.
/// A frame that does not size is HTBORDER.
pub fn hit_test(hwnd: usize, x: i32, y: i32) -> isize {
    let Some(i) = query(hwnd) else { return HTNOWHERE };
    let [l, t, r, bt] = i.window;
    if x < l || x >= r || y < t || y >= bt {
        return HTNOWHERE;
    }
    let c = i.client;
    if x >= c[0] && x < c[2] && y >= c[1] && y < c[3] {
        return HTCLIENT;
    }
    let style = i.style;
    if style & WS_MINIMIZE != 0 {
        return HTCAPTION;
    }
    let (b, top) = window::frame(style, i.ex_style);
    let caption = style & WS_CAPTION == WS_CAPTION;
    let thick = style & WS_THICKFRAME != 0;
    // The caption buttons, on rows [t + b, t + b + 22) (the compositor
    // draws them where `opos_winabi::frame::buttons` says, too).
    let places = opos_winabi::frame::buttons(r - l, style, i.ex_style, window::legacy());
    let button = |x: i32| -> Option<isize> {
        let on = |p: Option<[i32; 4]>| p.is_some_and(|p| x - l >= p[0] && x - l < p[2]);
        if on(places.sysmenu) {
            Some(HTSYSMENU)
        } else if on(places.close) {
            Some(HTCLOSE)
        } else if on(places.maximize) {
            Some(HTMAXBUTTON)
        } else if on(places.minimize) {
            Some(HTMINBUTTON)
        } else {
            None
        }
    };
    let cap_top = t + b;
    if caption && y >= cap_top && y < cap_top + 22 {
        if let Some(h) = button(x) {
            return h;
        }
    }
    if thick && caption {
        if y <= cap_top {
            return if x < l + b + 11 {
                HTTOPLEFT
            } else if x >= r - b - 10 {
                HTTOPRIGHT
            } else {
                HTTOP
            };
        }
        if y < t + top {
            return if x < l + b + 11 {
                HTLEFT
            } else if x >= r - b - 10 {
                HTRIGHT
            } else {
                HTCAPTION
            };
        }
        if y == bt - b {
            return if x < l + b + 1 {
                HTLEFT
            } else if x < l + b + 10 {
                HTBOTTOMLEFT
            } else if x >= r - b {
                HTRIGHT
            } else if x >= r - b - 9 {
                HTBOTTOMRIGHT
            } else {
                HTBOTTOM
            };
        }
        if y > bt - b {
            return if x < l + b + 10 {
                HTBOTTOMLEFT
            } else if x >= r - b - 9 {
                HTBOTTOMRIGHT
            } else {
                HTBOTTOM
            };
        }
        if x < l + b {
            return HTLEFT;
        }
        if x >= r - b {
            return HTRIGHT;
        }
    } else if thick {
        let corner = b + 22;
        let (top_row, bottom_row) = (y < t + b, y >= bt - b);
        let (left_col, right_col) = (x < l + b, x >= r - b);
        if top_row || bottom_row {
            let left = x < l + corner;
            let right = x >= r - corner;
            return match (top_row, left, right) {
                (true, true, _) => HTTOPLEFT,
                (true, _, true) => HTTOPRIGHT,
                (true, _, _) => HTTOP,
                (false, true, _) => HTBOTTOMLEFT,
                (false, _, true) => HTBOTTOMRIGHT,
                _ => HTBOTTOM,
            };
        }
        if left_col || right_col {
            let upper = y < t + corner;
            let lower = y >= bt - corner;
            return match (left_col, upper, lower) {
                (true, true, _) => HTTOPLEFT,
                (true, _, true) => HTBOTTOMLEFT,
                (true, _, _) => HTLEFT,
                (false, true, _) => HTTOPRIGHT,
                (false, _, true) => HTBOTTOMRIGHT,
                _ => HTRIGHT,
            };
        }
    } else if caption {
        // A caption without a sizing frame: the frame above it is caption
        // too. Below it, as measured on Windows 11, what lies inside the
        // window's rectangle less 3 pixels on the left and 2 on the right
        // and bottom answers HTCLIENT along the bottom, and up the sides
        // from 123 pixels below the window's top (but for the column next
        // to the client area on the left and the two on the right).
        if y < t + top {
            return HTCAPTION;
        }
        if y >= bt - b && y < bt - 2 && x >= l + 3 && x < r - 2 {
            return HTCLIENT;
        }
        let sides = (x >= l + 3 && x < l + b - 1) || (x >= r - b + 2 && x < r - 2);
        if y >= (t + 123).min(bt - b) && y < bt - b && sides {
            return HTCLIENT;
        }
    }
    if style & window::WS_CHILD == 0 && crate::menu::bar::hit(hwnd, x, y) {
        return HTMENU;
    }
    if x >= l + b && x < r - b && y >= t + top && y < bt - b {
        // Inside the frame, outside the client area: the scroll bars and
        // the square between them.
        let (v, h) = (style & WS_VSCROLL != 0 && x >= c[2], style & WS_HSCROLL != 0 && y >= c[3]);
        return match (v, h) {
            (true, true) => HTGROWBOX,
            (true, false) => HTVSCROLL,
            (false, true) => HTHSCROLL,
            _ => HTNOWHERE,
        };
    }
    if b > 0 { HTBORDER } else { HTNOWHERE }
}

// ------------------------------------------------------------ capture ----

/// SetCapture and ReleaseCapture: the window that loses the capture gets
/// WM_CAPTURECHANGED with the one that takes it.
pub fn set_capture(hwnd: usize) -> usize {
    let Ok(old) = call(abi::IN_SET_CAPTURE, hwnd, 0, 0) else { return 0 };
    let old = old as usize;
    if old != 0 && old != hwnd && window::exists(old) {
        send(old, WM_CAPTURECHANGED, 0, hwnd as isize);
    }
    old
}

pub fn capture() -> usize {
    call(abi::IN_CAPTURE, 0, 0, 0).unwrap_or(0) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCapture(hwnd: usize) -> usize {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    set_capture(hwnd)
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseCapture() -> i32 {
    set_capture(0);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCapture() -> usize {
    capture()
}

// ----------------------------------------------------------- tracking ----

const TME_HOVER: u32 = abi::TME_HOVER;
const TME_QUERY: u32 = 0x4000_0000;
const HOVER_DEFAULT: u32 = 0xFFFF_FFFF;

/// TRACKMOUSEEVENT.
#[repr(C)]
pub struct TrackMouse {
    size: u32,
    flags: u32,
    hwnd: usize,
    hover: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TrackMouseEvent(t: *mut TrackMouse) -> i32 {
    if t.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structure.
    let t = unsafe { &mut *t };
    if t.size as usize != size_of::<TrackMouse>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if t.flags & TME_QUERY != 0 {
        let mut ms = 0u32;
        let v = call(abi::IN_TRACK_QUERY, &mut ms as *mut u32 as usize, 0, 0).unwrap_or(0);
        t.hwnd = v as u32 as usize;
        t.flags = (v >> 32) as u32;
        t.hover = if t.flags & TME_HOVER != 0 { ms } else { 0 };
        return 1;
    }
    let ms = if t.hover == HOVER_DEFAULT || t.hover == 0 { HOVER_MS } else { t.hover };
    i32::from(call(abi::IN_TRACK, t.hwnd, t.flags as usize, ms as usize).is_ok())
}

// --------------------------------------------------- windows at points ----

/// The window at screen point (x, y): with `parent`, its child there
/// (ChildWindowFromPointEx's `flags`); without, the deepest visible and
/// enabled window there, passing over `flags` (a window).
fn window_at(x: i32, y: i32, parent: usize, flags: usize) -> usize {
    let mut v = flags as u64;
    // SAFETY: a valid in/out value.
    let s = unsafe { NtUserInput(abi::IN_WINDOW_AT as usize, x as isize as usize, y as isize as usize, parent, &mut v as *mut u64 as usize) };
    if check(s).is_err() { 0 } else { v as usize }
}

/// A POINT passed by value (x in the low half).
fn point(p: u64) -> (i32, i32) {
    (p as u32 as i32, (p >> 32) as u32 as i32)
}

#[unsafe(no_mangle)]
pub extern "system" fn WindowFromPoint(p: u64) -> usize {
    let (x, y) = point(p);
    // A window of this thread that answers HTTRANSPARENT is passed over,
    // for the one beneath it (as on Windows; other threads' windows are
    // not asked).
    let me = crate::sys::current_tid();
    let mut skip = 0;
    let mut seen = [0usize; 8];
    for i in 0..seen.len() {
        let h = window_at(x, y, 0, skip);
        if h == 0 || seen[..i].contains(&h) {
            return h;
        }
        seen[i] = h;
        // SAFETY: no process id is asked for.
        if unsafe { crate::window::GetWindowThreadProcessId(h, core::ptr::null_mut()) } != me || send(h, WM_NCHITTEST, 0, makelong(x, y)) != HTTRANSPARENT {
            return h;
        }
        skip = h;
    }
    window_at(x, y, 0, skip)
}

#[unsafe(no_mangle)]
pub extern "system" fn WindowFromPhysicalPoint(p: u64) -> usize {
    WindowFromPoint(p)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChildWindowFromPointEx(parent: usize, p: u64, flags: u32) -> usize {
    let Some(i) = query(parent) else { return 0 };
    let (x, y) = point(p);
    window_at(x + i.client[0], y + i.client[1], parent, flags as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChildWindowFromPoint(parent: usize, p: u64) -> usize {
    ChildWindowFromPointEx(parent, p, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn RealChildWindowFromPoint(parent: usize, p: u64) -> usize {
    ChildWindowFromPointEx(parent, p, 1)
}

// ------------------------------------------------------------- misc ----

/// LASTINPUTINFO.
#[repr(C)]
pub struct LastInput {
    size: u32,
    time: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLastInputInfo(out: *mut LastInput) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let t = call(abi::IN_LAST_INPUT, 0, 0, 0).unwrap_or(0) as u32;
    // SAFETY: the caller's structure.
    unsafe { (*out).time = t };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDoubleClickTime() -> u32 {
    DOUBLE_CLICK_MS
}

// ---------------------------------------------------------- SendInput ----

/// Puts `count` INPUT records into the raw input queue; returns how many
/// went in.
pub fn send_records(records: &[u8], count: usize) -> u32 {
    let mut out = 0u64;
    // SAFETY: `count` records of INPUT_RECORD_SIZE bytes.
    let s = unsafe { NtUserSendInput(count, records.as_ptr() as usize, abi::INPUT_RECORD_SIZE, &mut out as *mut u64 as usize) };
    if check(s).is_err() { 0 } else { out as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendInput(count: u32, inputs: *const u8, size: i32) -> u32 {
    if size as usize != abi::INPUT_RECORD_SIZE || inputs.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's `count` records.
    let records = unsafe { core::slice::from_raw_parts(inputs, count as usize * abi::INPUT_RECORD_SIZE) };
    send_records(records, count as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn mouse_event(flags: u32, dx: u32, dy: u32, data: u32, extra: usize) {
    let mut r = [0u8; abi::INPUT_RECORD_SIZE];
    r[8..12].copy_from_slice(&dx.to_le_bytes());
    r[12..16].copy_from_slice(&dy.to_le_bytes());
    r[16..20].copy_from_slice(&data.to_le_bytes());
    r[20..24].copy_from_slice(&flags.to_le_bytes());
    r[32..40].copy_from_slice(&(extra as u64).to_le_bytes());
    send_records(&r, 1);
}

// -------------------------------------------- taking a mouse message ----

/// The last button that went down (for double clicks), per process: the
/// message (with which X button in its high half), window, time and point, and whether it made a double click.
static LAST_DOWN: [AtomicUsize; 6] = [const { AtomicUsize::new(0) }; 6];

/// What became of an input message taken from the queue.
pub enum Took {
    Msg(Msg),
    /// Eaten (or passed to another window): look again.
    Eaten,
}

fn is_down(m: u32) -> bool {
    matches!(m, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN)
}

/// Whether the button going down (`msg` at (x, y) of `hwnd`, time `t`)
/// is the second of a double click; records it.
fn double_click(msg: u32, wparam: usize, hwnd: usize, t: u32, x: i32, y: i32, allowed: bool) -> bool {
    let button = msg as usize | wparam & 0xFFFF_0000;
    let l = |i: usize| LAST_DOWN[i].load(Ordering::Relaxed);
    let (pb, ph, pt, px, py, pd) = (l(0), l(1), l(2) as u32, l(3) as i32, l(4) as i32, l(5) != 0);
    let half = DOUBLE_CLICK_SIZE / 2;
    let dbl = allowed && !pd && pb == button && ph == hwnd && t.wrapping_sub(pt) <= DOUBLE_CLICK_MS && (x - px).abs() <= half && (y - py).abs() <= half;
    for (i, v) in [button, hwnd, t as usize, x as u32 as usize, y as u32 as usize, usize::from(dbl)].into_iter().enumerate() {
        LAST_DOWN[i].store(v, Ordering::Relaxed);
    }
    dbl
}

/// WM_PARENTNOTIFY up the parents of child window `hwnd` for button
/// message `msg` at screen point (x, y).
fn parent_notify(hwnd: usize, msg: u32, xbutton: usize, x: i32, y: i32) {
    let mut cur = hwnd;
    while let Some(i) = query(cur) {
        if i.style & window::WS_CHILD == 0 || i.parent == 0 || i.ex_style & WS_EX_NOPARENTNOTIFY != 0 {
            break;
        }
        let p = i.parent as usize;
        let Some(pi) = query(p) else { break };
        send(p, window::WM_PARENTNOTIFY, msg as usize | (xbutton << 16), makelong(x - pi.client[0], y - pi.client[1]));
        cur = p;
    }
}

/// Whether a click on `hwnd` may activate its top-level window.
fn activatable(top: usize) -> bool {
    query(top).is_some_and(|i| i.style & window::WS_DISABLED == 0 && i.ex_style & WS_EX_NOACTIVATE == 0 && window::visible(top))
}

/// Finishes an input message the kernel handed over (`MSG_INPUT`).
///
/// # Safety
/// Window procedures are called.
pub unsafe fn take(c: &abi::MsgCall) -> Took {
    let m = c.msg;
    let removed = c.out_flags & abi::INPUT_REMOVED != 0;
    let mut out = Msg { hwnd: m.hwnd as usize, message: m.message, wparam: m.wparam as usize, lparam: m.lparam as isize, time: m.time, pt: [m.pt_x, m.pt_y], private: 0 };
    if c.out_flags & abi::INPUT_MOUSE == 0 {
        // The focus window as it is now gets it (as on Windows); with none,
        // the active window, as a WM_SYS* message.
        let f = focus::focus();
        if f != 0 {
            out.hwnd = f;
        } else if let a @ 1.. = focus::active() {
            out.hwnd = a;
            if matches!(out.message, 0x0100 | 0x0101) {
                out.message += 4;
            }
        }
        crate::keyboard::taken(&mut out);
        return Took::Msg(out);
    }
    let (x, y) = (m.pt_x, m.pt_y);
    let msg = m.message;
    // A window of the thread that took the mouse since the message was
    // posted gets it (as on Windows, where the capture is looked at when
    // the message is read).
    let captured = if c.out_flags & abi::INPUT_CAPTURED != 0 { out.hwnd } else { capture() };
    if captured != 0 {
        out.hwnd = captured;
    }
    let hwnd = out.hwnd;
    let Some(info) = query(hwnd) else { return if removed { Took::Eaten } else { Took::Msg(out) } };
    if captured != 0 {
        if msg != WM_MOUSEWHEEL && msg != WM_MOUSEHWHEEL {
            out.lparam = makelong(x - info.client[0], y - info.client[1]);
        } else {
            out.lparam = makelong(x, y);
        }
        // The capture's window gets double clicks too, by its class (a
        // list box holds the capture from a click's down to its up, and a
        // double click's second down can be queued before it lets go).
        if is_down(msg) && removed {
            let dbl_ok = crate::class::GetClassLongW(hwnd, GCL_STYLE) & CS_DBLCLKS != 0;
            if double_click(msg, m.wparam as usize, hwnd, m.time, x, y, dbl_ok) {
                out.message = msg + 2;
            }
        }
        return Took::Msg(out);
    }
    let wheel = msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL;
    let down = is_down(msg);
    let screen = makelong(x, y);
    let hit = if info.style & window::WS_DISABLED != 0 {
        HTERROR
    } else {
        send(hwnd, WM_NCHITTEST, 0, screen)
    };
    if removed && hit == HTTRANSPARENT {
        let _ = call(abi::IN_PASS_DOWN, hwnd, 0, 0);
        return Took::Eaten;
    }
    let mut eat = false;
    if removed && !wheel {
        if hit == HTERROR {
            send(hwnd, WM_SETCURSOR, hwnd, makelong(HTERROR as i32, msg as i32));
            return Took::Eaten;
        }
        if down {
            parent_notify(hwnd, msg, out.wparam >> 16, x, y);
            // (A thread whose SetForegroundWindow was refused has an active
            // window that is not in front.)
            if hwnd != focus::active() || focus::foreground() != hwnd {
                let top = window::top_level(hwnd);
                let r = send(hwnd, WM_MOUSEACTIVATE, top, makelong(hit as i32, msg as i32));
                if (r == MA_ACTIVATE || r == MA_ACTIVATEANDEAT) && activatable(top) && (top != focus::active() || focus::foreground() != top) {
                    focus::activate(top, focus::How::Click);
                }
                eat = r == MA_ACTIVATEANDEAT || r == MA_NOACTIVATEANDEAT;
            }
        }
        send(hwnd, WM_SETCURSOR, hwnd, makelong(hit as i32, msg as i32));
    }
    if eat {
        return Took::Eaten;
    }
    let nc = hit != HTCLIENT;
    let mut message = msg;
    if down && removed {
        let dbl_ok = nc || crate::class::GetClassLongW(hwnd, GCL_STYLE) & CS_DBLCLKS != 0;
        if double_click(msg, m.wparam as usize, hwnd, m.time, x, y, dbl_ok) {
            message += 2;
        }
    }
    if wheel {
        out.lparam = screen;
    } else if nc {
        message -= 0x160;
        out.wparam = (hit as usize & 0xFFFF) | (out.wparam & 0xFFFF_0000);
        out.lparam = screen;
    } else {
        out.lparam = makelong(x - info.client[0], y - info.client[1]);
    }
    out.message = message;
    Took::Msg(out)
}

// ------------------------------------------------------ DefWindowProc ----

fn parent_of(hwnd: usize) -> Option<usize> {
    let i = query(hwnd)?;
    (i.style & window::WS_CHILD != 0 && i.parent != 0).then_some(i.parent as usize)
}

/// DefWindowProc's handling of the mouse's messages; None for others.
pub fn def_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    Some(match msg {
        WM_NCHITTEST => hit_test(hwnd, lp as i16 as i32, (lp >> 16) as i16 as i32),
        WM_SETCURSOR => {
            if let Some(p) = parent_of(hwnd) {
                if send(p, WM_SETCURSOR, wp, lp) != 0 {
                    return Some(1);
                }
            }
            let hit = lp as i16 as isize;
            match hit {
                HTERROR => {}
                HTCLIENT => {
                    let c = crate::class::GetClassLongPtrW(hwnd, GCLP_HCURSOR);
                    if c != 0 {
                        crate::cursor::SetCursor(c);
                    }
                }
                _ => {
                    crate::cursor::for_frame(hit);
                    // The sizing borders' cursors are final.
                    if (HTLEFT..=HTBOTTOMRIGHT).contains(&hit) {
                        return Some(1);
                    }
                }
            }
            0
        }
        WM_MOUSEACTIVATE => {
            if let Some(p) = parent_of(hwnd) {
                let r = send(p, WM_MOUSEACTIVATE, wp, lp);
                if r != 0 {
                    return Some(r);
                }
            }
            // A click on the caption activates through the move loop.
            if lp as i16 as isize == HTCAPTION && (lp >> 16) as u16 as u32 == WM_LBUTTONDOWN { MA_NOACTIVATE } else { MA_ACTIVATE }
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_CONTEXTMENU => {
            if let Some(p) = parent_of(hwnd) {
                return Some(send(p, msg, wp, lp));
            }
            if msg == WM_CONTEXTMENU {
                // On the caption or the system menu's icon: the system
                // menu, at the cursor.
                let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
                let hit = hit_test(hwnd, x, y);
                if hit == HTCAPTION || hit == HTSYSMENU {
                    if let Some(m) = crate::menu::bar::system_menu(hwnd, true) {
                        crate::menu::track::track_popup(m, crate::menu::track::TPM_SYSTEM, x, y, hwnd);
                    }
                }
            }
            0
        }
        WM_RBUTTONUP => {
            let (mut x, mut y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
            if let Some(i) = query(hwnd) {
                x += i.client[0];
                y += i.client[1];
            }
            send(hwnd, WM_CONTEXTMENU, hwnd, makelong(x, y));
            0
        }
        WM_NCRBUTTONUP => {
            send(hwnd, WM_CONTEXTMENU, hwnd, lp);
            0
        }
        WM_NCLBUTTONDOWN => {
            // A press on a scroll bar: WM_SYSCOMMAND 0xF080 + the hit test
            // (measured: SC_HSCROLL's value for both bars).
            if wp as isize == HTHSCROLL || wp as isize == HTVSCROLL {
                send(hwnd, crate::movesize::WM_SYSCOMMAND, 0xF080 + wp, lp);
                return Some(0);
            }
            crate::movesize::nc_button_down(hwnd, wp as isize, lp);
            0
        }
        WM_NCLBUTTONDBLCLK => {
            if wp as isize == HTSYSMENU {
                send(hwnd, crate::movesize::WM_SYSCOMMAND, 0xF060, lp);
                return Some(0);
            }
            crate::movesize::nc_double_click(hwnd, wp as isize, lp);
            0
        }
        _ => return None,
    })
}
