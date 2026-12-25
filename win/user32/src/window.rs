//! Windows: CreateWindowEx and DestroyWindow with Windows's message
//! order, the window longs, relationships, enumeration, text,
//! properties, rectangles and SetWindowPos (without painting).
//!
//! The kernel keeps the windows; user32 sends the messages, since only
//! user mode can call a window procedure. Orders measured on Windows 11:
//!
//! * CreateWindowEx: WM_GETMINMAXINFO (windows with a sizing frame, and
//!   overlapped ones), WM_NCCREATE, WM_NCCALCSIZE (wParam FALSE, the
//!   window rectangle), WM_CREATE, then WM_SIZE and WM_MOVE (except for
//!   overlapped windows, which get them when first shown), then
//!   WM_PARENTNOTIFY to the parent of a child, then ShowWindow if
//!   WS_VISIBLE was given. WM_NCCREATE returning FALSE gives WM_NCDESTROY;
//!   WM_CREATE returning -1 destroys the window as DestroyWindow does.
//! * DestroyWindow: WM_PARENTNOTIFY to the parent of a child, the owned
//!   windows destroyed, WM_DESTROY to the window and then its descendants
//!   parents first, WM_NCDESTROY children first.
//! * SetWindowPos: WM_WINDOWPOSCHANGING; if anything changes,
//!   WM_NCCALCSIZE (wParam TRUE) when the size or frame changes, and
//!   WM_WINDOWPOSCHANGED, whose default handling sends WM_MOVE and
//!   WM_SIZE.

use crate::message;
use crate::procs;
use crate::sys::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_winabi::user as abi;

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_DISABLED: u32 = 0x0800_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_HSCROLL: u32 = 0x0010_0000;
const WS_THICKFRAME: u32 = 0x0004_0000;
const WS_EX_NOPARENTNOTIFY: u32 = 0x4;

pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_MOVE: u32 = 0x0003;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_ENABLE: u32 = 0x000A;
pub const WM_SETTEXT: u32 = 0x000C;
pub const WM_GETTEXT: u32 = 0x000D;
pub const WM_GETTEXTLENGTH: u32 = 0x000E;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_SHOWWINDOW: u32 = 0x0018;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_CHILDACTIVATE: u32 = 0x0022;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_WINDOWPOSCHANGING: u32 = 0x0046;
pub const WM_WINDOWPOSCHANGED: u32 = 0x0047;
pub const WM_STYLECHANGING: u32 = 0x007C;
pub const WM_STYLECHANGED: u32 = 0x007D;
pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_NCDESTROY: u32 = 0x0082;
pub const WM_NCCALCSIZE: u32 = 0x0083;
pub const WM_PARENTNOTIFY: u32 = 0x0210;

pub const SWP_NOSIZE: u32 = 0x1;
pub const SWP_NOMOVE: u32 = 0x2;
pub const WS_EX_LAYERED: u32 = 0x0008_0000;
pub const SWP_NOZORDER: u32 = 0x4;
pub const SWP_NOREDRAW: u32 = 0x8;
pub const SWP_NOACTIVATE: u32 = 0x10;
pub const SWP_FRAMECHANGED: u32 = 0x20;
pub const SWP_SHOWWINDOW: u32 = 0x40;
pub const SWP_HIDEWINDOW: u32 = 0x80;
const SWP_NOCLIENTSIZE: u32 = 0x800;
const SWP_NOCLIENTMOVE: u32 = 0x1000;

const GWLP_WNDPROC: i32 = -4;
const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;

pub const HWND_MESSAGE: usize = (-3isize) as usize;
pub const DESKTOP: usize = 0x0001_0001;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_CONTROL_ID_NOT_FOUND: u32 = 1421;
const ERROR_INVALID_GW_COMMAND: u32 = 1443;

/// Sends a message user32 makes itself (its pointers are to structures,
/// or to strings of the kind `ansi` says).
pub fn send(hwnd: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    // SAFETY: the message's pointers are valid for the call.
    unsafe { message::send(hwnd, msg, wp, lp, if ansi { abi::SEND_ANSI } else { 0 }, 0, 0, 0) }.unwrap_or(0)
}

/// Whether `hwnd` is a window (no last error is set).
pub fn exists(hwnd: usize) -> bool {
    let mut info = abi::WindowInfo::default();
    // SAFETY: a valid out structure.
    unsafe { NtUserQueryWindow(hwnd, &mut info as *mut _ as usize, size_of::<abi::WindowInfo>()) >= 0 }
}

fn makelong(lo: i32, hi: i32) -> isize {
    ((lo as u32 & 0xFFFF) | ((hi as u32 & 0xFFFF) << 16)) as i32 as isize
}

// ----------------------------------------------------------- metrics ----

/// Metrics at 96 DPI, as Windows 11 has them there (shared with the
/// compositor, which draws the frames: `opos_winabi::frame`).
use opos_winabi::frame::{CX_BORDER, CX_DLGFRAME, CX_EDGE, CX_PADDEDBORDER, CX_SIZE, CX_SIZEFRAME, CY_CAPTION, CY_SIZE};
const CY_MENU: i32 = 20;
const CX_MINTRACK: i32 = 136;
const CY_MINTRACK: i32 = 39;
pub const CX_VSCROLL: i32 = 17;
/// The size of a minimized window (SM_CXMINIMIZED, SM_CYMINIMIZED), and
/// of the grid minimized windows are arranged on.
pub const CX_MINIMIZED: i32 = 160;
pub const CY_MINIMIZED: i32 = 28;
/// The menu bar's buttons (SM_CXMENUSIZE).
pub const CX_MENUSIZE: i32 = 19;
/// ARW_HIDE: minimized windows are not shown (they go to the taskbar).
pub const ARW_HIDE: i32 = 8;

/// Whether the program was made for Windows before Vista (its subsystem
/// version is below 6.0).
pub fn legacy() -> bool {
    use core::sync::atomic::{AtomicU8, Ordering};
    // 0: not known yet, 1: legacy, 2: not.
    static KNOWN: AtomicU8 = AtomicU8::new(0);
    match KNOWN.load(Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB holds the
    // program's image base, whose headers are mapped.
    let major = unsafe {
        core::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(opos_winabi::teb::PEB) as *const *const u8).read();
        let base = (peb.add(0x10) as *const *const u8).read();
        let nt = base.add((base.add(0x3C) as *const u32).read_unaligned() as usize);
        // OptionalHeader (after the 4-byte signature and the 20-byte file
        // header), MajorSubsystemVersion at 48.
        (nt.add(24 + 48) as *const u16).read_unaligned()
    };
    let l = major < 6;
    KNOWN.store(if l { 1 } else { 2 }, Ordering::Relaxed);
    l
}

/// The screen's size.
pub fn screen() -> (i32, i32) {
    query(DESKTOP).map_or((640, 480), |i| (i.window[2], i.window[3]))
}

/// The width of the frame around the client area of a window with these
/// styles: (sides and bottom, top). Fitted to what Windows 11 does at 96
/// DPI: a sizing frame (which every window with a caption has, the part
/// outside the visible border being the invisible sizing area) is 7
/// pixels, 8 with a border or dialog frame; a dialog frame alone is 3, a
/// border 1; a static edge is 1 when there is no other frame and takes
/// one pixel off a sizing frame; a client edge adds 2; a caption adds its
/// height at the top.
///
/// Programs made for Windows before Vista (a subsystem version below 6.0
/// in their header, as MinGW still writes) get the older frames: a caption
/// brings no sizing frame, and SM_CXFRAME includes the padding (8, with
/// SM_CXPADDEDBORDER 0).
pub fn frame(style: u32, ex: u32) -> (i32, i32) {
    opos_winabi::frame::size(style, ex, legacy())
}

/// The client rectangle of a window rectangle.
fn client_of(r: [i32; 4], style: u32, ex: u32) -> [i32; 4] {
    if style & crate::minmax::WS_MINIMIZE != 0 {
        // A minimized window has no client area (measured: an empty
        // rectangle at its top-left corner).
        return [r[0], r[1], r[0], r[1]];
    }
    let (b, top) = frame(style, ex);
    let mut c = [r[0] + b, r[1] + top, r[2] - b, r[3] - b];
    if style & WS_VSCROLL != 0 {
        c[2] -= CX_VSCROLL;
    }
    if style & WS_HSCROLL != 0 {
        c[3] -= CX_VSCROLL;
    }
    c[2] = c[2].max(c[0]);
    c[3] = c[3].max(c[1]);
    c
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemMetrics(index: i32) -> i32 {
    let (sw, sh) = screen();
    match index {
        0 | 78 => sw, // SM_CXSCREEN, SM_CXVIRTUALSCREEN
        1 | 79 => sh,
        16 => {
            let w = crate::shell::work_area();
            w[2] - w[0] // SM_CXFULLSCREEN: the work area's
        }
        17 => {
            let w = crate::shell::work_area();
            w[3] - w[1] - CY_CAPTION // SM_CYFULLSCREEN
        }
        2 | 3 | 20 | 21 => CX_VSCROLL,
        4 | 51 => CY_CAPTION,
        5 | 6 => CX_BORDER,
        7 | 8 => CX_DLGFRAME,
        9 | 10 => CX_VSCROLL,
        11 | 12 | 13 | 14 => 32, // icons and cursors
        15 => CY_MENU,
        19 => 1, // SM_MOUSEPRESENT
        28 | 34 => CX_MINTRACK,
        29 | 35 => CY_MINTRACK,
        30 => CX_SIZE, // SM_CXSIZE: a caption button
        31 => CY_SIZE,
        32 | 33 => CX_SIZEFRAME + if legacy() { CX_PADDEDBORDER } else { 0 },
        36 | 37 => 4, // double-click rectangle
        43 => 3,      // SM_CMOUSEBUTTONS
        45 | 46 => CX_EDGE,
        47 | 57 => CX_MINIMIZED, // SM_CXMINSPACING, SM_CXMINIMIZED
        48 | 58 => CY_MINIMIZED,
        49 | 50 => 16, // small icons
        52 | 53 => 22, // SM_CXSMSIZE
        54 | 55 => CX_MENUSIZE,
        56 => ARW_HIDE,       // SM_ARRANGE
        71 | 72 => 15,        // SM_CXMENUCHECK
        83 | 84 => CX_BORDER, // SM_CXFOCUSBORDER
        59 => sw + 20, // SM_CXMAXTRACK
        60 => sh + 20,
        61 => {
            let w = crate::shell::work_area();
            w[2] - w[0] + 2 * (CX_SIZEFRAME + CX_PADDEDBORDER) // SM_CXMAXIMIZED
        }
        62 => {
            let w = crate::shell::work_area();
            w[3] - w[1] + 2 * (CX_SIZEFRAME + CX_PADDEDBORDER)
        }
        38 | 39 => 75, // SM_CXICONSPACING, SM_CYICONSPACING
        63 => 3,      // SM_NETWORK
        68 | 69 => 4, // SM_CXDRAG, SM_CYDRAG
        75 => 1,      // SM_MOUSEWHEELPRESENT
        80 | 81 => 1, // SM_CMONITORS, SM_SAMEDISPLAYFORMAT
        92 => {
            if legacy() {
                0
            } else {
                CX_PADDEDBORDER
            }
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustWindowRectEx(r: *mut [i32; 4], style: u32, menu: i32, ex: u32) -> i32 {
    if r.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (b, top) = frame(style, ex);
    let m = if menu != 0 { CY_MENU } else { 0 };
    // SAFETY: the caller's rectangle.
    unsafe {
        let r = &mut *r;
        r[0] -= b;
        r[1] -= top + m;
        r[2] += b;
        r[3] += b;
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustWindowRect(r: *mut [i32; 4], style: u32, menu: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { AdjustWindowRectEx(r, style, menu, 0) }
}

/// MINMAXINFO.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MinMaxInfo {
    reserved: [i32; 2],
    max_size: [i32; 2],
    max_position: [i32; 2],
    min_track: [i32; 2],
    max_track: [i32; 2],
}

/// Sends WM_GETMINMAXINFO: (min track size, max track size). The
/// maximized size is the parent's client area (the screen for top-level
/// windows) and the frame around it.
fn min_max(hwnd: usize, style: u32, ex: u32) -> ([i32; 2], [i32; 2]) {
    let i = min_max_info(hwnd, style, ex);
    (i.min_track, i.max_track)
}

/// The size and place of the window maximized (WM_GETMINMAXINFO).
pub fn max_size(hwnd: usize) -> ([i32; 2], [i32; 2]) {
    let (style, ex) = query(hwnd).map_or((0, 0), |i| (i.style, i.ex_style));
    let i = min_max_info(hwnd, style, ex);
    (i.max_size, i.max_position)
}

/// Sends WM_GETMINMAXINFO, with where a maximized window that was moved
/// went as its maximized position.
fn min_max_info(hwnd: usize, style: u32, ex: u32) -> MinMaxInfo {
    let (sw, sh) = screen();
    let (pw, ph) = match query(hwnd).map(|i| i.parent as usize).filter(|&p| p != 0).and_then(query) {
        Some(p) => (p.client[2] - p.client[0], p.client[3] - p.client[1]),
        None => (sw, sh),
    };
    let (b, _) = frame(style, ex);
    let caption = style & WS_CAPTION == WS_CAPTION;
    let mut i = MinMaxInfo {
        reserved: [0; 2],
        max_size: [pw + 2 * b, ph + 2 * b],
        max_position: crate::minmax::max_position(hwnd).unwrap_or([-b, -b]),
        min_track: if caption { [CX_MINTRACK, CY_MINTRACK] } else { [2 * b, 2 * b] },
        max_track: [sw + 20, sh + 20],
    };
    send(hwnd, WM_GETMINMAXINFO, 0, &mut i as *mut _ as isize, false);
    i
}

/// The smallest and largest sizes the window may be given by its frame
/// (WM_GETMINMAXINFO).
pub fn track_limits(hwnd: usize) -> ([i32; 2], [i32; 2]) {
    let (style, ex) = query(hwnd).map_or((0, 0), |i| (i.style, i.ex_style));
    min_max(hwnd, style, ex)
}

fn sizes_from_frame(style: u32) -> bool {
    style & WS_THICKFRAME != 0 || style & (WS_POPUP | WS_CHILD) == 0
}

// ---------------------------------------------------------- creation ----

/// CREATESTRUCT.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CreateStruct {
    pub param: usize,
    pub instance: usize,
    pub menu: usize,
    pub parent: usize,
    pub cy: i32,
    pub cx: i32,
    pub y: i32,
    pub x: i32,
    pub style: i32,
    pub name: usize,
    pub class: usize,
    pub ex_style: u32,
}

/// Window rectangle relative to the parent's client area: (window,
/// client, the parent's client origin on the screen).
fn rel_rects(i: &abi::WindowInfo) -> ([i32; 4], [i32; 4], [i32; 2]) {
    let o = i.origin;
    let rel = |r: [i32; 4]| [r[0] - o[0], r[1] - o[1], r[2] - o[0], r[3] - o[1]];
    (rel(i.window), rel(i.client), o)
}

fn store_rects(hwnd: usize, window: [i32; 4], client: [i32; 4], origin: [i32; 2], after: usize, flags: u32) {
    let scr = |r: [i32; 4]| [r[0] + origin[0], r[1] + origin[1], r[2] + origin[0], r[3] + origin[1]];
    let (w, c) = (scr(window), scr(client));
    // SAFETY: valid rectangles.
    unsafe { NtUserSetWindowPos(hwnd, w.as_ptr() as usize, c.as_ptr() as usize, after, flags as usize) };
}

/// Sends WM_SIZE and WM_MOVE with the window's client area.
fn send_size_move(hwnd: usize) {
    let Some(i) = query(hwnd) else { return };
    let (_, c, _) = rel_rects(&i);
    send(hwnd, WM_SIZE, 0, makelong(c[2] - c[0], c[3] - c[1]), false);
    send(hwnd, WM_MOVE, 0, makelong(c[0], c[1]), false);
}

const INDEX_FLAGS: i32 = abi::INDEX_FLAGS;

/// A window shown by a change of state has had its first WM_SIZE and
/// WM_MOVE (from WM_WINDOWPOSCHANGED).
pub fn sized_once(hwnd: usize) {
    if query(hwnd).is_some_and(|i| i.flags & abi::NEED_SIZE != 0) {
        clear_need_size(hwnd);
    }
}

fn clear_need_size(hwnd: usize) {
    let mut out = [0u64; 2];
    // SAFETY: a valid out pair.
    unsafe { NtUserWindowLong(hwnd, INDEX_FLAGS as isize as usize, 0, (8 | abi::LONG_SET) as usize, out.as_mut_ptr() as usize) };
}

unsafe fn create(ex: u32, class: usize, name: usize, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize, ansi: bool) -> usize {
    if class == 0 {
        set_error(1407); // ERROR_CANNOT_FIND_WND_CLASS
        return 0;
    }
    // SAFETY: the caller's class name.
    let cname = unsafe { NameArg::new(class, ansi) };
    let (cp, clen) = cname.args();
    let mut p = abi::CreateParams {
        ex_style: ex,
        style: style & !WS_VISIBLE,
        class: cp as u64,
        class_len: clen as u32,
        x,
        y,
        cx,
        cy,
        parent: if parent == HWND_MESSAGE { abi::MESSAGE_PARENT } else { parent as u64 },
        menu: menu as u64,
        instance: instance as u64,
        flags: if legacy() { abi::LEGACY_FRAME } else { 0 } | if ansi { abi::CREATE_ANSI } else { 0 },
        ..Default::default()
    };
    // SAFETY: a valid parameter block.
    let s = unsafe { NtUserCreateWindow(&mut p as *mut _ as usize) };
    if check(s).is_err() {
        return 0;
    }
    let hwnd = p.hwnd as usize;
    if style & WS_CHILD == 0 {
        crate::display::window_made();
        crate::dpi::window_made(hwnd);
    }
    // A top-level window without a menu gets its class's.
    let menu = if menu == 0 && style & WS_CHILD == 0 { crate::menu::bar::class_menu(hwnd) } else { menu };
    let mut cs = CreateStruct {
        param,
        instance,
        menu,
        parent: p.cs_parent as usize,
        cy: p.cs[3],
        cx: p.cs[2],
        y: p.cs[1],
        x: p.cs[0],
        style: style as i32,
        name,
        class,
        ex_style: p.cs_ex_style,
    };
    if crate::hooks::creates(hwnd, &cs, ansi) {
        // SAFETY: plain values: the window goes before it heard of itself.
        unsafe {
            let e = GetLastError();
            NtUserDestroyWindow(hwnd, abi::DESTROY_FREE as usize, 0, 0, 0);
            SetLastError(e);
        }
        message::invalidate();
        return 0;
    }
    let csp = &mut cs as *mut CreateStruct as isize;
    if sizes_from_frame(style) {
        let (lo, hi) = min_max(hwnd, p.out_style, p.out_ex_style);
        if let Some(i) = query(hwnd) {
            let (w, _, o) = rel_rects(&i);
            let ncx = (w[2] - w[0]).max(lo[0]).min(hi[0]);
            let ncy = (w[3] - w[1]).max(lo[1]).min(hi[1]);
            let nw = [w[0], w[1], w[0] + ncx, w[1] + ncy];
            store_rects(hwnd, nw, nw, o, 0, SWP_NOZORDER);
        }
    }
    if send(hwnd, WM_NCCREATE, 0, csp, ansi) == 0 {
        if exists(hwnd) {
            send(hwnd, WM_NCDESTROY, 0, 0, false);
            // SAFETY: plain values.
            unsafe { NtUserDestroyWindow(hwnd, abi::DESTROY_FREE as usize, 0, 0, 0) };
            message::invalidate();
        }
        return 0;
    }
    let Some(i) = query(hwnd) else { return 0 };
    let (w, _, o) = rel_rects(&i);
    let mut r = i.window;
    send(hwnd, WM_NCCALCSIZE, 0, r.as_mut_ptr() as isize, false);
    let c = [r[0] - o[0], r[1] - o[1], r[2] - o[0], r[3] - o[1]];
    if exists(hwnd) {
        store_rects(hwnd, w, c, o, 0, SWP_NOZORDER);
    }
    if send(hwnd, WM_CREATE, 0, csp, ansi) == -1 {
        if exists(hwnd) {
            destroy(hwnd);
        }
        return 0;
    }
    let Some(i) = query(hwnd) else { return 0 };
    if i.flags & abi::NEED_SIZE == 0 {
        send_size_move(hwnd);
    }
    // One made minimized or maximized becomes so now, still hidden.
    if style & (crate::minmax::WS_MINIMIZE | crate::minmax::WS_MAXIMIZE) != 0 {
        crate::minmax::made(hwnd, style);
    }
    if style & (WS_CHILD | WS_POPUP) == WS_CHILD && ex & WS_EX_NOPARENTNOTIFY == 0 && i.parent != 0 {
        send(i.parent as usize, WM_PARENTNOTIFY, makewparam(WM_CREATE, i.id as u32), hwnd as isize, false);
    }
    if !exists(hwnd) {
        return 0;
    }
    if style & WS_VISIBLE != 0 {
        // (SW_SHOW for one made minimized or maximized: it stays so.)
        let made = style & (crate::minmax::WS_MINIMIZE | crate::minmax::WS_MAXIMIZE) != 0;
        show(hwnd, if made { SW_SHOW } else { SW_SHOWNORMAL });
    }
    if exists(hwnd) { hwnd } else { 0 }
}

fn makewparam(lo: u32, hi: u32) -> usize {
    ((lo & 0xFFFF) | ((hi & 0xFFFF) << 16)) as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize {
    // SAFETY: forwarded.
    unsafe { create(ex, class as usize, name as usize, style, x, y, cx, cy, parent, menu, instance, param, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWindowExA(ex: u32, class: *const u8, name: *const u8, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize {
    // SAFETY: forwarded.
    unsafe { create(ex, class as usize, name as usize, style, x, y, cx, cy, parent, menu, instance, param, true) }
}

// ------------------------------------------------------- destruction ----

/// A list of windows from one of the kernel's list services.
fn fetch(call: impl Fn(usize, usize, usize) -> i32) -> Option<Vec<usize>> {
    let mut cap = 64usize;
    loop {
        let mut buf = vec![0u64; cap];
        let mut n = 0u64;
        check(call(buf.as_mut_ptr() as usize, cap, &mut n as *mut u64 as usize)).ok()?;
        if n as usize <= cap {
            buf.truncate(n as usize);
            return Some(buf.into_iter().map(|h| h as usize).collect());
        }
        cap = n as usize + 16;
    }
}

fn destroy_list(hwnd: usize, stage: u32) -> Vec<usize> {
    // SAFETY: the buffers `fetch` gives.
    fetch(|b, c, o| unsafe { NtUserDestroyWindow(hwnd, stage as usize, b, c, o) }).unwrap_or_default()
}

/// Marks a window as being destroyed and lists the windows it owns, as many
/// as fit: the status (1 if it was marked before), and how many there are.
fn begin_destroy(hwnd: usize, owned: &mut [u64]) -> (i32, u64) {
    let mut n = 0u64;
    // SAFETY: a valid buffer.
    let s = unsafe { NtUserDestroyWindow(hwnd, abi::DESTROY_BEGIN as usize, owned.as_mut_ptr() as usize, owned.len(), &mut n as *mut u64 as usize) };
    (s, n)
}

/// DestroyWindow.
pub fn destroy(hwnd: usize) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    let mut owned_buf = vec![0u64; 64];
    let (s, n) = begin_destroy(hwnd, &mut owned_buf);
    if check(s).is_err() {
        return 0;
    }
    if s == 1 {
        return 1; // already being destroyed
    }
    let owned: Vec<usize> = if n as usize > owned_buf.len() {
        // More owned windows than fitted: ask for them again.
        let mut all = Vec::new();
        for h in list(0, crate::sys::current_tid(), false) {
            if query(h).is_some_and(|w| w.owner as usize == hwnd) {
                all.push(h);
            }
        }
        all
    } else {
        owned_buf[..n as usize].iter().map(|&h| h as usize).collect()
    };
    if i.style & (WS_CHILD | WS_POPUP) == WS_CHILD && i.ex_style & WS_EX_NOPARENTNOTIFY == 0 && i.parent != 0 {
        send(i.parent as usize, WM_PARENTNOTIFY, makewparam(WM_DESTROY, i.id as u32), hwnd as isize, false);
    }
    // Hidden first (measured): a child as ShowWindow(SW_HIDE) does, a
    // top-level window by SetWindowPos alone (no WM_SHOWWINDOW), which
    // also hands activation on.
    if i.style & WS_VISIBLE != 0 && exists(hwnd) {
        if i.style & WS_CHILD != 0 {
            show(hwnd, SW_HIDE);
        } else {
            set_pos(hwnd, 0, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE);
        }
    }
    for o in owned {
        if exists(o) {
            destroy(o);
        }
    }
    let tree = destroy_list(hwnd, abi::DESTROY_TREE);
    // The clipboard's owner renders what it promised first, and a
    // clipboard open with a window going is closed.
    let clip = crate::clipboard::state();
    if clip.owner != 0 || clip.open != 0 {
        for &h in &tree {
            crate::clipboard::destroying(h, &clip);
        }
    }
    for h in tree {
        if exists(h) {
            send(h, WM_DESTROY, 0, 0, false);
        }
    }
    // A child is gone when its parent gets WM_NCDESTROY (measured).
    for h in destroy_list(hwnd, abi::DESTROY_TREE_POST) {
        if exists(h) {
            begin_destroy(h, &mut []);
            send(h, WM_NCDESTROY, 0, 0, false);
        }
        crate::menu::bar::window_destroyed(h);
        crate::caret::window_destroyed(h);
        crate::controls::scrollbar::window_destroyed(h);
        crate::paint::forget_window(h);
        crate::minmax::forget(h);
        crate::attributes::forget(h);
        crate::pointer::forget(h);
        crate::dialog::forget(h);
        crate::dpi::forget(h);
        message::forget_timers(h);
        // SAFETY: plain values. (A child of another thread's is refused, and
        // goes with this thread's window.)
        unsafe { NtUserDestroyWindow(h, abi::DESTROY_FREE as usize, 0, 0, 0) };
        message::invalidate();
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyWindow(hwnd: usize) -> i32 {
    if crate::hooks::any() && query(hwnd).is_some_and(|i| i.thread == current_tid()) && crate::hooks::cbt(crate::hooks::HCBT_DESTROYWND, hwnd, 0) {
        set_error(0);
        return 0;
    }
    destroy(hwnd)
}

// --------------------------------------------------- simple questions ----

#[unsafe(no_mangle)]
pub extern "system" fn IsWindow(hwnd: usize) -> i32 {
    i32::from(hwnd != 0 && exists(hwnd))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowThreadProcessId(hwnd: usize, pid: *mut u32) -> u32 {
    let Some(i) = query(hwnd) else { return 0 };
    if !pid.is_null() {
        // SAFETY: the caller's out value.
        unsafe { pid.write(i.process) };
    }
    i.thread
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWindowUnicode(hwnd: usize) -> i32 {
    query(hwnd).map_or(0, |i| i32::from(i.flags & abi::UNICODE != 0))
}

/// Whether the window and all its ancestors have WS_VISIBLE.
pub fn visible(hwnd: usize) -> bool {
    let mut h = hwnd;
    loop {
        let Some(i) = query(h) else { return false };
        if i.style & WS_VISIBLE == 0 {
            return false;
        }
        if i.style & WS_CHILD == 0 || i.parent == 0 {
            return true;
        }
        h = i.parent as usize;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWindowVisible(hwnd: usize) -> i32 {
    i32::from(visible(hwnd))
}

/// IsWindowInDestroy: whether DestroyWindow has begun on the window. A child
/// that goes with its parent is only being destroyed from WM_NCDESTROY on.
/// (Measured: 0x80 for yes.)
#[unsafe(no_mangle)]
pub extern "system" fn IsWindowInDestroy(hwnd: usize) -> i32 {
    query(hwnd).map_or(0, |i| if i.flags & abi::DESTROYING != 0 { 0x80 } else { 0 })
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWindowEnabled(hwnd: usize) -> i32 {
    query(hwnd).map_or(0, |i| i32::from(i.style & WS_DISABLED == 0))
}

/// Sets the stored style without messages.
pub(crate) fn set_style_quietly(hwnd: usize, style: u32) {
    let mut out = [0u64; 2];
    // SAFETY: a valid out pair.
    unsafe { NtUserWindowLong(hwnd, GWL_STYLE as isize as usize, style as usize, (8 | abi::LONG_SET) as usize, out.as_mut_ptr() as usize) };
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableWindow(hwnd: usize, enable: i32) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    let was_disabled = i.style & WS_DISABLED != 0;
    if was_disabled == (enable == 0) {
        return i32::from(was_disabled);
    }
    // Disabling (measured, ctlbutton.c): WM_CANCELMODE, then the focus
    // leaves the window or its descendant that has it, then WM_ENABLE.
    if enable == 0 {
        send(hwnd, WM_CANCELMODE, 0, 0, false);
    }
    if enable == 0 {
        let f = crate::focus::focus();
        if f != 0 && (f == hwnd || IsChild(hwnd, f) != 0) {
            crate::focus::set_focus(0);
        }
    }
    let Some(i) = query(hwnd) else { return 0 };
    set_style_quietly(hwnd, if enable != 0 { i.style & !WS_DISABLED } else { i.style | WS_DISABLED });
    send(hwnd, WM_ENABLE, usize::from(enable != 0), 0, false);
    i32::from(was_disabled)
}

pub const WM_CANCELMODE: u32 = 0x001F;

const SW_HIDE: i32 = 0;
const SW_SHOWNORMAL: i32 = 1;
const SW_SHOWMINNOACTIVE: i32 = 7;
const SW_SHOWNOACTIVATE: i32 = 4;
const SW_SHOW: i32 = 5;
const SW_SHOWNA: i32 = 8;

/// ShowWindow (measured on Windows 11, win/tests/c/wndshow.c): nothing if
/// the window is already shown or hidden; else WM_SHOWWINDOW, then, if the
/// window's parent is on the screen, SetWindowPos with SWP_SHOWWINDOW or
/// SWP_HIDEWINDOW (and SWP_NOMOVE | SWP_NOSIZE; SWP_NOACTIVATE |
/// SWP_NOZORDER for a child, for the commands that do not activate, and
/// for hiding a window that is not the active one), else only the
/// WS_VISIBLE bit; then the first WM_SIZE/WM_MOVE of overlapped windows.
/// The commands that minimize, maximize or restore are minmax.rs's.
fn show(hwnd: usize, cmd: i32) -> bool {
    if let Some(was) = crate::minmax::show(hwnd, cmd) {
        return was;
    }
    let Some(i) = query(hwnd) else { return false };
    let was = i.style & WS_VISIBLE != 0;
    let on = cmd != SW_HIDE;
    if was == on {
        return was;
    }
    send(hwnd, WM_SHOWWINDOW, usize::from(on), 0, false);
    let Some(i) = query(hwnd) else { return was };
    let child = i.style & WS_CHILD != 0;
    if !child || i.parent == 0 || visible(i.parent as usize) {
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        let quiet = child
            || matches!(cmd, SW_SHOWNOACTIVATE | SW_SHOWMINNOACTIVE)
            || (!on && crate::focus::active() != hwnd)
            || i.thread != current_tid();
        if quiet {
            flags |= SWP_NOACTIVATE | SWP_NOZORDER;
        } else if cmd == SW_SHOWNA {
            // Not activated, but brought to the top (measured: 0x53, where
            // SW_SHOWNOACTIVATE gives 0x57).
            flags |= SWP_NOACTIVATE;
        }
        set_pos(hwnd, 0, 0, 0, 0, 0, flags);
    } else {
        set_style_quietly(hwnd, if on { i.style | WS_VISIBLE } else { i.style & !WS_VISIBLE });
    }
    let Some(i) = query(hwnd) else { return was };
    if on && i.flags & abi::NEED_SIZE != 0 {
        clear_need_size(hwnd);
        send_size_move(hwnd);
    }
    was
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowWindow(hwnd: usize, cmd: i32) -> i32 {
    if !exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    i32::from(show(hwnd, cmd))
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowWindowAsync(hwnd: usize, cmd: i32) -> i32 {
    ShowWindow(hwnd, cmd)
}

/// The caption bar's height.
pub fn caption_height() -> i32 {
    CY_CAPTION
}

/// The top-level window `hwnd` belongs to (itself if it is one).
pub fn top_level(hwnd: usize) -> usize {
    let mut h = hwnd;
    loop {
        let Some(i) = query(h) else { return h };
        if i.style & WS_CHILD == 0 || i.parent == 0 {
            return h;
        }
        h = i.parent as usize;
    }
}

// ----------------------------------------------------- relationships ----

pub(crate) fn relation(hwnd: usize, cmd: u32, arg: usize) -> usize {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    let s = unsafe { NtUserGetWindow(hwnd, cmd as usize, arg, &mut out as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    out as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindow(hwnd: usize, cmd: u32) -> usize {
    if cmd > 6 {
        set_error(ERROR_INVALID_GW_COMMAND);
        return 0;
    }
    relation(hwnd, cmd, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTopWindow(hwnd: usize) -> usize {
    relation(if hwnd == 0 { DESKTOP } else { hwnd }, 5, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNextWindow(hwnd: usize, cmd: u32) -> usize {
    GetWindow(hwnd, cmd)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetParent(hwnd: usize) -> usize {
    relation(hwnd, abi::REL_GET_PARENT, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetAncestor(hwnd: usize, flags: u32) -> usize {
    match flags {
        1 => relation(hwnd, abi::REL_PARENT, 0),
        2 => relation(hwnd, abi::REL_ROOT, 0),
        3 => relation(hwnd, abi::REL_ROOT_OWNER, 0),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDesktopWindow() -> usize {
    DESKTOP
}

#[unsafe(no_mangle)]
pub extern "system" fn IsChild(parent: usize, child: usize) -> i32 {
    if !exists(parent) {
        return 0;
    }
    relation(parent, abi::REL_IS_CHILD, child) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDlgItem(hwnd: usize, id: i32) -> usize {
    let r = relation(hwnd, abi::REL_DLG_ITEM, id as u32 as usize);
    if r == 0 && exists(hwnd) {
        set_error(ERROR_CONTROL_ID_NOT_FOUND);
    }
    r
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDlgCtrlID(hwnd: usize) -> i32 {
    query(hwnd).map_or(0, |i| if i.style & (WS_CHILD | WS_POPUP) == WS_CHILD { i.id as i32 } else { 0 })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetParent(hwnd: usize, parent: usize) -> usize {
    let p = if parent == HWND_MESSAGE { abi::MESSAGE_PARENT as usize } else { parent };
    let mut old = 0u64;
    // SAFETY: a valid out value.
    let s = unsafe { NtUserSetParent(hwnd, p, &mut old as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    if let Some(i) = query(hwnd) {
        let (w, _, _) = rel_rects(&i);
        set_pos(hwnd, 0, w[0], w[1], 0, 0, SWP_NOSIZE | SWP_NOZORDER);
        if i.style & (WS_CHILD | WS_POPUP) == WS_CHILD {
            send(hwnd, WM_CHILDACTIVATE, 0, 0, false);
        }
    }
    old as usize
}

// ------------------------------------------------------- enumeration ----

/// Windows under `parent` (0: the top-level ones), of thread `tid` (0:
/// all), all descendants if `recursive`.
pub fn list(parent: usize, tid: u32, recursive: bool) -> Vec<usize> {
    let flags = if recursive { abi::LIST_RECURSIVE } else { 0 };
    // SAFETY: the buffers `fetch` gives.
    fetch(|b, c, o| unsafe { NtUserListWindows(parent, tid as usize, flags as usize, b, c, o) }).unwrap_or_default()
}

pub type EnumProc = unsafe extern "system" fn(usize, isize) -> i32;

unsafe fn enumerate(l: Vec<usize>, f: EnumProc, lp: isize) -> i32 {
    for h in l {
        if exists(h) {
            // SAFETY: the caller's callback.
            if unsafe { f(h, lp) } == 0 {
                return 0;
            }
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumWindows(f: EnumProc, lp: isize) -> i32 {
    // SAFETY: forwarded.
    unsafe { enumerate(list(0, 0, false), f, lp) }
}

/// EnumChildWindows: FALSE when there is no child.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumChildWindows(parent: usize, f: EnumProc, lp: isize) -> i32 {
    let l = if parent == 0 { list(0, 0, false) } else { list(parent, 0, true) };
    if l.is_empty() {
        return 0;
    }
    // SAFETY: forwarded.
    unsafe { enumerate(l, f, lp) }
}

/// EnumThreadWindows: for a thread without windows Windows returns TRUE
/// and sets ERROR_INVALID_PARAMETER; so does OpOS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumThreadWindows(tid: u32, f: EnumProc, lp: isize) -> i32 {
    let l = list(0, tid, false);
    if l.is_empty() {
        set_error(ERROR_INVALID_PARAMETER);
        return 1;
    }
    // SAFETY: forwarded.
    unsafe { enumerate(l, f, lp) }
}

unsafe fn find(parent: usize, after: usize, class: usize, title: usize, ansi: bool) -> usize {
    let parent = if parent == HWND_MESSAGE { abi::MESSAGE_PARENT as usize } else { parent };
    // SAFETY: the caller's strings.
    let c = if class == 0 { None } else { Some(unsafe { NameArg::new(class, ansi) }) };
    let (cp, clen) = c.as_ref().map_or((0, 0), NameArg::args);
    let t: Option<Vec<u16>> = if title == 0 {
        None
    } else {
        // SAFETY: the caller's string.
        Some(unsafe { if ansi { to_wide(bytes_z(title as *const u8)) } else { wide_z(title as *const u16).to_vec() } })
    };
    let (tp, tlen) = match &t {
        Some(t) => (if t.is_empty() { 0 } else { t.as_ptr() as usize }, t.len() as u32 | abi::TITLE_GIVEN),
        None => (0, 0),
    };
    let mut out = 0u64;
    // SAFETY: the strings' units and a valid out value.
    let s = unsafe { NtUserFindWindow(parent, after, cp, clen, tp, tlen as usize, &mut out as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    out as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize {
    // SAFETY: forwarded.
    unsafe { find(parent, after, class as usize, title as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowExA(parent: usize, after: usize, class: *const u8, title: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { find(parent, after, class as usize, title as usize, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowW(class: *const u16, title: *const u16) -> usize {
    // SAFETY: forwarded.
    unsafe { find(0, 0, class as usize, title as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowA(class: *const u8, title: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { find(0, 0, class as usize, title as usize, true) }
}

// -------------------------------------------------------------- longs ----

/// Gets or sets a window long of `size` bytes for a caller of kind
/// `ansi`; Err with the last error set.
fn long(hwnd: usize, index: i32, value: usize, set: bool, size: u32, ansi: bool) -> Result<usize, ()> {
    let mut flags = size;
    if set {
        flags |= abi::LONG_SET;
    }
    let mut v = value;
    if index == GWLP_WNDPROC && set {
        let (p, u) = procs::real(value, !ansi);
        v = p;
        if !u {
            flags |= abi::LONG_ANSI;
        }
    }
    let mut out = [0u64; 2];
    // SAFETY: a valid out pair.
    let s = unsafe { NtUserWindowLong(hwnd, index as isize as usize, v, flags as usize, out.as_mut_ptr() as usize) };
    check(s)?;
    if index == GWLP_WNDPROC && set {
        message::invalidate();
    }
    if index == GWLP_WNDPROC {
        return Ok(procs::visible(out[0] as usize, out[1] != 0, !ansi));
    }
    Ok(out[0] as usize)
}

/// STYLESTRUCT.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StyleStruct {
    old: u32,
    new: u32,
}

fn set_long(hwnd: usize, index: i32, value: usize, size: u32, ansi: bool) -> usize {
    if index == GWL_STYLE || index == GWL_EXSTYLE {
        let Ok(old) = long(hwnd, index, 0, false, size, ansi) else { return 0 };
        let mut ss = StyleStruct { old: old as u32, new: value as u32 };
        send(hwnd, WM_STYLECHANGING, index as isize as usize, &mut ss as *mut _ as isize, false);
        if long(hwnd, index, ss.new as usize, true, 8, ansi).is_err() {
            return 0;
        }
        // WM_STYLECHANGED shows the style as stored (top-level windows keep
        // WS_CLIPSIBLINGS), the extended style as asked for (without the
        // WS_EX_WINDOWEDGE that comes with the frame).
        let stored = if index == GWL_STYLE { long(hwnd, index, 0, false, 8, ansi).unwrap_or(0) as u32 } else { ss.new };
        if index == GWL_STYLE {
            crate::minmax::styled(hwnd, old as u32, stored);
        } else {
            crate::attributes::styled(hwnd, stored);
        }
        let mut ss2 = StyleStruct { old: old as u32, new: stored };
        send(hwnd, WM_STYLECHANGED, index as isize as usize, &mut ss2 as *mut _ as isize, false);
        return old;
    }
    long(hwnd, index, value, true, size, ansi).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowLongPtrW(hwnd: usize, index: i32) -> usize {
    long(hwnd, index, 0, false, 8, false).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowLongPtrA(hwnd: usize, index: i32) -> usize {
    long(hwnd, index, 0, false, 8, true).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowLongPtrW(hwnd: usize, index: i32, value: isize) -> usize {
    set_long(hwnd, index, value as usize, 8, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowLongPtrA(hwnd: usize, index: i32, value: isize) -> usize {
    set_long(hwnd, index, value as usize, 8, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowLongW(hwnd: usize, index: i32) -> i32 {
    long(hwnd, index, 0, false, 4, false).unwrap_or(0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowLongA(hwnd: usize, index: i32) -> i32 {
    long(hwnd, index, 0, false, 4, true).unwrap_or(0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowLongW(hwnd: usize, index: i32, value: i32) -> i32 {
    set_long(hwnd, index, value as isize as usize, 4, false) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowLongA(hwnd: usize, index: i32, value: i32) -> i32 {
    set_long(hwnd, index, value as isize as usize, 4, true) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowWord(hwnd: usize, index: i32) -> u16 {
    long(hwnd, index, 0, false, 2, false).unwrap_or(0) as u16
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowWord(hwnd: usize, index: i32, value: u16) -> u16 {
    long(hwnd, index, usize::from(value), true, 2, false).unwrap_or(0) as u16
}

// --------------------------------------------------------------- text ----

/// The text the kernel keeps for `hwnd`.
pub fn kernel_text(hwnd: usize) -> Option<Vec<u16>> {
    let mut n = 0u64;
    // SAFETY: no buffer; the length comes back.
    check(unsafe { NtUserWindowText(hwnd, 0, 0, 0, &mut n as *mut u64 as usize) }).ok()?;
    let mut buf = vec![0u16; n as usize];
    // SAFETY: a buffer of `n` units.
    check(unsafe { NtUserWindowText(hwnd, 0, buf.as_mut_ptr() as usize, buf.len(), &mut n as *mut u64 as usize) }).ok()?;
    buf.truncate(n as usize);
    Some(buf)
}

pub fn set_kernel_text(hwnd: usize, text: &[u16]) -> bool {
    // SAFETY: the text's units.
    check(unsafe { NtUserWindowText(hwnd, abi::TEXT_SET as usize, text.as_ptr() as usize, text.len(), 0) }).is_ok()
}

fn same_process(i: &abi::WindowInfo) -> bool {
    // SAFETY: a plain call.
    i.process == unsafe { GetCurrentProcessId() }
}

unsafe fn get_text(hwnd: usize, buf: usize, cap: i32, ansi: bool) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if cap <= 0 || buf == 0 {
        return 0;
    }
    if same_process(&i) {
        return send(hwnd, WM_GETTEXT, cap as usize, buf as isize, ansi) as i32;
    }
    let t = kernel_text(hwnd).unwrap_or_default();
    // SAFETY: the caller's buffer of `cap` units.
    unsafe {
        if ansi { copy_out(buf as *mut u8, cap as usize, &to_ansi(&t)) as i32 } else { copy_out(buf as *mut u16, cap as usize, &t) as i32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowTextW(hwnd: usize, buf: *mut u16, cap: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { get_text(hwnd, buf as usize, cap, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowTextA(hwnd: usize, buf: *mut u8, cap: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { get_text(hwnd, buf as usize, cap, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternalGetWindowText(hwnd: usize, buf: *mut u16, cap: i32) -> i32 {
    if cap <= 0 || buf.is_null() {
        return 0;
    }
    let Some(t) = kernel_text(hwnd) else { return 0 };
    // SAFETY: the caller's buffer of `cap` units.
    unsafe { copy_out(buf, cap as usize, &t) as i32 }
}

fn text_length(hwnd: usize, ansi: bool) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if same_process(&i) {
        return send(hwnd, WM_GETTEXTLENGTH, 0, 0, ansi) as i32;
    }
    let t = kernel_text(hwnd).unwrap_or_default();
    if ansi { to_ansi(&t).len() as i32 } else { t.len() as i32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowTextLengthW(hwnd: usize) -> i32 {
    text_length(hwnd, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowTextLengthA(hwnd: usize) -> i32 {
    text_length(hwnd, true)
}

/// SetWindowText. For a window that does not exist Windows sets
/// ERROR_INVALID_WINDOW_HANDLE but returns TRUE; so does OpOS. Another
/// process's window gets no WM_SETTEXT: only the text the system keeps
/// for it changes (what GetWindowText from outside reads), as
/// documented and measured (`win/tests/c/apporder.c`: an edit control
/// keeps its own text and says nothing).
unsafe fn set_text(hwnd: usize, text: usize, ansi: bool) -> i32 {
    let Some(i) = query(hwnd) else {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 1;
    };
    if !same_process(&i) {
        let t = if text == 0 {
            Vec::new()
        } else {
            // SAFETY: the caller's string.
            unsafe { if ansi { to_wide(bytes_z(text as *const u8)) } else { wide_z(text as *const u16).to_vec() } }
        };
        return i32::from(set_kernel_text(hwnd, &t));
    }
    i32::from(send(hwnd, WM_SETTEXT, 0, text as isize, ansi) != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowTextW(hwnd: usize, text: *const u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { set_text(hwnd, text as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowTextA(hwnd: usize, text: *const u8) -> i32 {
    // SAFETY: forwarded.
    unsafe { set_text(hwnd, text as usize, true) }
}

// --------------------------------------------------------- properties ----

/// The atom of a property name: (atom, added for this call), or None if
/// a string that has no atom (`add` false) or a null name.
unsafe fn prop_atom(name: usize, ansi: bool, add: bool) -> Option<(u16, bool)> {
    if name == 0 {
        return None;
    }
    if name < 0x10000 {
        return Some((name as u16, false));
    }
    // SAFETY: the caller's string.
    let n = unsafe { NameArg::new(name, ansi) };
    let (p, len) = n.args();
    let op = if add { abi::ATOM_ADD } else { abi::ATOM_FIND };
    let mut out = 0u64;
    // SAFETY: the name's units.
    let s = unsafe { NtUserAtom(abi::ATOM_GLOBAL as usize, op as usize, p, len, 0, &mut out as *mut u64 as usize) };
    if s < 0 || out == 0 {
        return None;
    }
    Some((out as u16, add))
}

fn prop_call(hwnd: usize, op: u32, key: u16, data: usize) -> Result<u64, ()> {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    let s = unsafe { NtUserProp(hwnd, op as usize, usize::from(key), data, 0, &mut out as *mut u64 as usize) };
    check(s)?;
    Ok(out)
}

unsafe fn set_prop(hwnd: usize, name: usize, data: usize, ansi: bool) -> i32 {
    if !exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    // SAFETY: the caller's name.
    let Some((key, added)) = (unsafe { prop_atom(name, ansi, true) }) else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let op = abi::PROP_SET | if added { abi::PROP_OWNED } else { 0 };
    if prop_call(hwnd, op, key, data).is_err() {
        if added {
            // SAFETY: plain values.
            unsafe { NtUserAtom(abi::ATOM_GLOBAL as usize, abi::ATOM_DELETE as usize, usize::from(key), 0, 0, 0) };
        }
        return 0;
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPropW(hwnd: usize, name: *const u16, data: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { set_prop(hwnd, name as usize, data, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPropA(hwnd: usize, name: *const u8, data: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { set_prop(hwnd, name as usize, data, true) }
}

unsafe fn get_or_remove(hwnd: usize, name: usize, ansi: bool, op: u32) -> usize {
    // SAFETY: the caller's name.
    if !exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    // SAFETY: the caller's name.
    let Some((key, _)) = (unsafe { prop_atom(name, ansi, false) }) else {
        // No such atom: GetProp says what GlobalFindAtom says; RemoveProp
        // says nothing.
        if op == abi::PROP_GET {
            set_error(ERROR_FILE_NOT_FOUND);
        }
        return 0;
    };
    prop_call(hwnd, op, key, 0).unwrap_or(0) as usize
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPropW(hwnd: usize, name: *const u16) -> usize {
    // SAFETY: forwarded.
    unsafe { get_or_remove(hwnd, name as usize, false, abi::PROP_GET) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPropA(hwnd: usize, name: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { get_or_remove(hwnd, name as usize, true, abi::PROP_GET) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemovePropW(hwnd: usize, name: *const u16) -> usize {
    // SAFETY: forwarded.
    unsafe { get_or_remove(hwnd, name as usize, false, abi::PROP_REMOVE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemovePropA(hwnd: usize, name: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { get_or_remove(hwnd, name as usize, true, abi::PROP_REMOVE) }
}

/// The window's properties: (atom, data).
fn props(hwnd: usize) -> Option<Vec<(u16, usize)>> {
    let mut cap = 32usize;
    loop {
        let mut buf = vec![[0u64; 2]; cap];
        let mut n = 0u64;
        // SAFETY: a buffer of `cap` pairs.
        let s = unsafe { NtUserProp(hwnd, abi::PROP_LIST as usize, 0, buf.as_mut_ptr() as usize, cap, &mut n as *mut u64 as usize) };
        check(s).ok()?;
        if n as usize <= cap {
            return Some(buf[..n as usize].iter().map(|p| (p[0] as u16, p[1] as usize)).collect());
        }
        cap = n as usize + 8;
    }
}

/// A property's name as EnumProps passes it: the atom for an integer
/// atom, else the string (kept in `keep` until the callback returns).
fn prop_name(key: u16, ansi: bool, keep: &mut Vec<u8>) -> usize {
    if key < 0xC000 {
        return usize::from(key);
    }
    let mut buf = vec![0u16; 256];
    let mut n = 0u64;
    // SAFETY: a buffer of 256 units.
    let s = unsafe { NtUserAtom(abi::ATOM_GLOBAL as usize, abi::ATOM_NAME as usize, usize::from(key), buf.len(), buf.as_mut_ptr() as usize, &mut n as *mut u64 as usize) };
    if s < 0 {
        return usize::from(key);
    }
    buf.truncate((n as usize).min(256));
    *keep = if ansi { to_ansi_z(&buf) } else { to_wide_z_units(&buf) };
    keep.as_ptr() as usize
}

fn to_wide_z_units(w: &[u16]) -> Vec<u8> {
    let mut v: Vec<u8> = w.iter().flat_map(|c| c.to_le_bytes()).collect();
    v.extend_from_slice(&[0, 0]);
    v
}

pub type PropEnumProcEx = unsafe extern "system" fn(usize, usize, usize, usize) -> i32;
pub type PropEnumProc = unsafe extern "system" fn(usize, usize, usize) -> i32;

unsafe fn enum_props(hwnd: usize, f: usize, lp: usize, ex: bool, ansi: bool) -> i32 {
    let Some(list) = props(hwnd) else { return -1 };
    let mut r = -1;
    for (key, data) in list {
        let mut keep = Vec::new();
        let name = prop_name(key, ansi, &mut keep);
        // SAFETY: the caller's callback.
        r = unsafe {
            if ex { core::mem::transmute::<usize, PropEnumProcEx>(f)(hwnd, name, data, lp) } else { core::mem::transmute::<usize, PropEnumProc>(f)(hwnd, name, data) }
        };
        if r == 0 {
            break;
        }
    }
    r
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPropsExW(hwnd: usize, f: usize, lp: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { enum_props(hwnd, f, lp, true, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPropsExA(hwnd: usize, f: usize, lp: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { enum_props(hwnd, f, lp, true, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPropsW(hwnd: usize, f: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { enum_props(hwnd, f, 0, false, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPropsA(hwnd: usize, f: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { enum_props(hwnd, f, 0, false, true) }
}

// --------------------------------------------------------- rectangles ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowRect(hwnd: usize, r: *mut [i32; 4]) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if r.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's rectangle.
    unsafe { r.write(i.window) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClientRect(hwnd: usize, r: *mut [i32; 4]) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if r.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let c = i.client;
    // SAFETY: the caller's rectangle.
    unsafe { r.write([0, 0, c[2] - c[0], c[3] - c[1]]) };
    1
}

/// The screen position of `hwnd`'s client area (0,0 for none).
fn client_origin(hwnd: usize) -> Option<[i32; 2]> {
    if hwnd == 0 {
        return Some([0, 0]);
    }
    query(hwnd).map(|i| [i.client[0], i.client[1]])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ClientToScreen(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    let Some(o) = client_origin(hwnd) else { return 0 };
    // SAFETY: the caller's point.
    unsafe {
        (*p)[0] += o[0];
        (*p)[1] += o[1];
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScreenToClient(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    let Some(o) = client_origin(hwnd) else { return 0 };
    // SAFETY: the caller's point.
    unsafe {
        (*p)[0] -= o[0];
        (*p)[1] -= o[1];
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapWindowPoints(from: usize, to: usize, pts: *mut [i32; 2], n: u32) -> i32 {
    let (Some(a), Some(b)) = (client_origin(from), client_origin(to)) else { return 0 };
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    for k in 0..n as usize {
        // SAFETY: the caller's `n` points.
        unsafe {
            (*pts.add(k))[0] += dx;
            (*pts.add(k))[1] += dy;
        }
    }
    makelong(dx, dy) as i32
}

/// WINDOWPOS.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WindowPos {
    pub hwnd: usize,
    pub after: usize,
    pub x: i32,
    pub y: i32,
    pub cx: i32,
    pub cy: i32,
    pub flags: u32,
}

/// NCCALCSIZE_PARAMS.
#[repr(C)]
struct NcCalcSizeParams {
    rects: [[i32; 4]; 3],
    pos: *mut WindowPos,
}

/// Sends WM_NCCALCSIZE (wParam TRUE) for the window's current rectangle
/// and stores the client area it gives.
fn recalc_frame(hwnd: usize) {
    let Some(i) = query(hwnd) else { return };
    let (w, c, o) = rel_rects(&i);
    let mut pos = WindowPos { hwnd, after: 0, x: w[0], y: w[1], cx: w[2] - w[0], cy: w[3] - w[1], flags: SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER };
    let mut p = NcCalcSizeParams { rects: [w, w, c], pos: &mut pos };
    send(hwnd, WM_NCCALCSIZE, 1, &mut p as *mut _ as isize, false);
    if exists(hwnd) {
        store_rects(hwnd, w, p.rects[0], o, 0, SWP_NOZORDER);
    }
}

/// SetWindowPos: moves, sizes, changes the z-order or the frame, shows or
/// hides, activates, and repaints what the change uncovered.
pub fn set_pos(hwnd: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> bool {
    set_pos_ex(hwnd, after, x, y, cx, cy, flags, true)
}

pub(crate) const GW_HWNDNEXT: u32 = 2;
const GW_HWNDPREV: u32 = 3;
const HWND_BOTTOM: usize = 1;
const HWND_TOPMOST: usize = usize::MAX;
const HWND_NOTOPMOST: usize = usize::MAX - 1;
/// What WM_WINDOWPOSCHANGED's flags carry when a top-level window
/// appears on the screen or leaves it (measured; not in the headers).
const SWP_SHOWN: u32 = 0x1000_0000;
const SWP_HIDDEN: u32 = 0x2000_0000;

const WS_EX_TOPMOST: u32 = 0x8;

fn topmost(hwnd: usize) -> bool {
    query(hwnd).is_some_and(|i| i.ex_style & WS_EX_TOPMOST != 0)
}

/// Whether putting `hwnd` after `after` changes the z-order (or, for a
/// top-level window, whether it is topmost): topmost windows stay above
/// the others, HWND_TOP is the top of the window's band, HWND_TOPMOST and
/// HWND_NOTOPMOST move it into a band, HWND_BOTTOM takes it out of the
/// topmost band to the bottom, and a window placed after another joins
/// that one's band.
fn z_changes(hwnd: usize, after: usize) -> bool {
    if after == hwnd {
        return false;
    }
    let prev = relation(hwnd, GW_HWNDPREV, 0);
    let top_level = query(hwnd).is_some_and(|i| i.parent == 0);
    if !top_level {
        return match after {
            HWND_BOTTOM => relation(hwnd, GW_HWNDNEXT, 0) != 0,
            0 | HWND_TOPMOST | HWND_NOTOPMOST => prev != 0,
            a => prev != a,
        };
    }
    let on_top = topmost(hwnd);
    match after {
        HWND_BOTTOM => relation(hwnd, GW_HWNDNEXT, 0) != 0 || on_top,
        HWND_TOPMOST => !on_top || prev != 0,
        HWND_NOTOPMOST => on_top,
        // The top of its band: below the topmost windows if it is not one.
        0 => prev != 0 && (on_top || !topmost(prev)),
        a => prev != a || topmost(a) != on_top,
    }
}

/// SetWindowPos, measured on Windows 11 (win/tests/c/wndpos.c,
/// wndshow.c): WM_WINDOWPOSCHANGING; activation, if asked for, of a
/// window that is already visible; nothing more if nothing changes; else
/// WM_NCCALCSIZE (when the size or frame changes), the change, activation
/// of a window being shown, WM_NCPAINT/WM_ERASEBKGND sent now (see
/// [`repaint`]), WM_WINDOWPOSCHANGED (whose default handling sends
/// WM_MOVE and WM_SIZE), and, when the active window was hidden, the
/// activation handed on. `activate` is false for the z-order change that
/// activation itself makes.
#[allow(clippy::too_many_arguments)]
pub fn set_pos_ex(hwnd: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32, activate: bool) -> bool {
    set_pos_state(hwnd, after, x, y, cx, cy, flags, activate, None)
}

/// [`set_pos_ex`] for a change of state (minmax.rs): `was_iconic` says
/// whether the window was minimized before (its style already says what
/// it will be; None: as it is). A minimized window is not on the screen:
/// one that stops being minimized appears (it is activated after
/// WM_NCCALCSIZE and painted whole), one that becomes minimized goes (and
/// paints nothing).
#[allow(clippy::too_many_arguments)]
pub fn set_pos_state(hwnd: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32, activate: bool, was_iconic: Option<bool>) -> bool {
    let Some(i) = query(hwnd) else { return false };
    let iconic = i.style & crate::minmax::WS_MINIMIZE != 0;
    let iconic_before = was_iconic.unwrap_or(iconic);
    let (cw, _, _) = rel_rects(&i);
    // Measured (wndextreme.c): a place has 16 bits, a size too; only what the
    // window itself asks for may be more.
    let place = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
    let size = |v: i32| v.clamp(0, i32::from(u16::MAX));
    let mut wp = WindowPos { hwnd, after, x: place(x), y: place(y), cx: size(cx), cy: size(cy), flags };
    send(hwnd, WM_WINDOWPOSCHANGING, 0, &mut wp as *mut _ as isize, false);
    let Some(i) = query(hwnd) else { return false };
    let f = wp.flags;
    fit_maximized(&i, &mut wp);
    let child = i.style & WS_CHILD != 0;
    let was_visible = i.style & WS_VISIBLE != 0;
    let show = f & SWP_SHOWWINDOW != 0 && !was_visible;
    let hide = f & SWP_HIDEWINDOW != 0 && was_visible;
    let shown_after = show || (was_visible && !hide);
    // Back from minimized: as if shown.
    let appear = show || (iconic_before && !iconic && was_visible && !hide);
    let activating = activate
        && !child
        && f & SWP_NOACTIVATE == 0
        && shown_after
        && i.thread == current_tid()
        && crate::focus::active() != hwnd;
    // A window already visible is activated (and so brought to the top)
    // before the rest of the change.
    if activating && !appear {
        crate::focus::set_active(hwnd);
    }
    let Some(i) = query(hwnd) else { return false };
    let (_, cc, o) = rel_rects(&i);
    let (nx, ny) = if f & SWP_NOMOVE != 0 { (cw[0], cw[1]) } else { (wp.x, wp.y) };
    let (ncx, ncy) = if f & SWP_NOSIZE != 0 { (cw[2] - cw[0], cw[3] - cw[1]) } else { (wp.cx.max(0), wp.cy.max(0)) };
    let moved = (nx, ny) != (cw[0], cw[1]);
    let sized = (ncx, ncy) != (cw[2] - cw[0], cw[3] - cw[1]);
    let z = f & SWP_NOZORDER == 0 && z_changes(hwnd, wp.after);
    let framed = f & SWP_FRAMECHANGED != 0;
    if !(moved || sized || z || framed || show || hide) {
        return true;
    }
    let nw = [nx, ny, nx + ncx, ny + ncy];
    let nc = if sized || framed {
        let mut wp2 = wp;
        let mut p = NcCalcSizeParams { rects: [nw, cw, cc], pos: &mut wp2 };
        send(hwnd, WM_NCCALCSIZE, 1, &mut p as *mut _ as isize, false);
        p.rects[0]
    } else {
        let (dx, dy) = (nx - cw[0], ny - cw[1]);
        [cc[0] + dx, cc[1] + dy, cc[2] + dx, cc[3] + dy]
    };
    if !exists(hwnd) {
        return false;
    }
    let Some(before) = query(hwnd) else { return false };
    let on_before = visible(hwnd) && !iconic_before;
    let redraw = f & SWP_NOREDRAW == 0;
    // The surface as it was, to keep its pixels when the size changes.
    let old_surface = if !child && on_before && sized && redraw { crate::paint::surface(hwnd) } else { None };
    let kflags = if z { 0 } else { SWP_NOZORDER };
    store_rects(hwnd, nw, nc, o, wp.after, kflags);
    if show || hide {
        set_style_quietly(hwnd, if show { before.style | WS_VISIBLE } else { before.style & !WS_VISIBLE });
    }
    let on_after = visible(hwnd) && !iconic;
    if let Some(old) = old_surface {
        crate::paint::keep_surface(hwnd, old);
    }
    let erase = if redraw { repaint(hwnd, &before, on_before, on_after, moved, sized, framed) } else { None };
    if activating && appear {
        crate::focus::set_active(hwnd);
    }
    if let Some((target, force, nc_arg)) = erase {
        if exists(target) {
            crate::paint::erase_now(target, force, nc_arg);
        }
        if nc_arg > 1 {
            // SAFETY: the region made for WM_NCPAINT.
            unsafe { crate::paint::DeleteObject(nc_arg) };
        }
    }
    let mut cf = f;
    if f & crate::minmax::SWP_STATECHANGED != 0 && was_visible {
        // A change of state shows a window that was visible already
        // (measured: SWP_SHOWWINDOW is gone from WM_WINDOWPOSCHANGED).
        cf &= !SWP_SHOWWINDOW;
    }
    if moved && f & crate::minmax::SWP_STATECHANGED == 0 {
        crate::minmax::moved(hwnd, nx, ny);
    }
    if !(on_before || on_after) {
        cf |= SWP_NOREDRAW;
    }
    if !moved {
        cf |= SWP_NOMOVE;
    }
    if !sized {
        cf |= SWP_NOSIZE;
    }
    if !z {
        cf |= SWP_NOZORDER;
    }
    if (nc[2] - nc[0], nc[3] - nc[1]) == (cc[2] - cc[0], cc[3] - cc[1]) {
        cf |= SWP_NOCLIENTSIZE;
    }
    if (nc[0], nc[1]) == (cc[0], cc[1]) {
        cf |= SWP_NOCLIENTMOVE;
    }
    if !child && show && on_after {
        cf |= SWP_SHOWN;
    }
    if !child && hide && on_before {
        cf |= SWP_HIDDEN;
    }
    let mut done = WindowPos { hwnd, after: wp.after, x: nx, y: ny, cx: ncx, cy: ncy, flags: cf };
    send(hwnd, WM_WINDOWPOSCHANGED, 0, &mut done as *mut _ as isize, false);
    if hide && !child && exists(hwnd) && crate::focus::active() == hwnd {
        crate::focus::set_active(crate::focus::successor(hwnd));
    }
    true
}

/// A top-level window with a sizing frame being maximized over the whole
/// screen (WM_GETMINMAXINFO's default) is fitted into the work area, its
/// frame still outside it: Windows does this after WM_WINDOWPOSCHANGING
/// (which asks for the screen) when a taskbar keeps part of it, and so
/// does OpOS for the shell's dock.
fn fit_maximized(i: &abi::WindowInfo, wp: &mut WindowPos) {
    let legacy = i.flags & abi::LEGACY_FRAME != 0;
    if wp.flags & crate::minmax::SWP_STATECHANGED == 0 || i.style & crate::minmax::WS_MAXIMIZE == 0 || i.parent != 0 || !opos_winabi::frame::sizing(i.style, legacy) {
        return;
    }
    let (sw, sh) = screen();
    let wa = crate::shell::work_area();
    if wa == [0, 0, sw, sh] || wp.flags & SWP_NOSIZE != 0 || wp.x > 0 || wp.y > 0 || wp.x + wp.cx < sw || wp.y + wp.cy < sh {
        return;
    }
    wp.x += wa[0];
    wp.y += wa[1];
    wp.cx -= sw - (wa[2] - wa[0]);
    wp.cy -= sh - (wa[3] - wa[1]);
}

const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const CS_VREDRAW: u32 = 0x1;
const CS_HREDRAW: u32 = 0x2;

/// What a change of position, size or visibility leaves to repaint
/// (measured on Windows 11, win/tests/c/wndshow.c): the update regions
/// it adds, and the window to send WM_NCPAINT/WM_ERASEBKGND to now:
/// (window, erase even with nothing to erase, WM_NCPAINT's wParam).
///
/// * A top-level window that appears: all of it and its children, frame
///   included; the window itself is erased now, its children when they
///   paint. One that goes, or moves, leaves nothing (the compositor keeps
///   each window's pixels). One that changes size keeps its pixels in the
///   new surface; its frame and the client area it gained are painted,
///   and it gets WM_NCPAINT (with a region) and WM_ERASEBKGND now, even
///   with nothing to erase.
/// * A child that appears: the parent where it is (unless the parent
///   clips its children) and all of the child; a child that goes or
///   moves: the parent where it was and no longer is; a moving child
///   keeps its pixels. The parent is erased now, the child when it
///   paints; but in a parent that clips its children, an appearing child
///   gets WM_NCPAINT and WM_ERASEBKGND now, as does a child whose frame
///   changes (SWP_FRAMECHANGED, win/tests/c/ctllist.c).
/// * A class with CS_HREDRAW or CS_VREDRAW repaints all of its client
///   area when its width or height changes.
fn repaint(hwnd: usize, before: &abi::WindowInfo, on_before: bool, on_after: bool, moved: bool, sized: bool, framed: bool) -> Option<(usize, bool, usize)> {
    use crate::paint::{invalidate, rect};
    use opos_gdi::Rgn;
    use opos_gdi::region::Op;
    if !(on_before || on_after) {
        return None;
    }
    let Some(now) = query(hwnd) else { return None };
    let child = now.style & WS_CHILD != 0 && now.parent != 0;
    let all = abi::RDW_INVALIDATE | abi::RDW_ERASE | abi::RDW_FRAME | abi::RDW_ALLCHILDREN;
    let cs = crate::class::GetClassLongW(hwnd, -26);
    let (ow, oh) = (before.client[2] - before.client[0], before.client[3] - before.client[1]);
    let (nw, nh) = (now.client[2] - now.client[0], now.client[3] - now.client[1]);
    // The client area gained by a new size (all of it for CS_*REDRAW).
    let gained = || {
        let whole = Rgn::rect(rect([0, 0, nw, nh]));
        if (cs & CS_HREDRAW != 0 && nw != ow) || (cs & CS_VREDRAW != 0 && nh != oh) {
            whole
        } else {
            Rgn::combine(&whole, &Rgn::rect(rect([0, 0, ow, oh])), Op::Diff)
        }
    };
    if !child {
        if on_after && !on_before {
            invalidate(hwnd, None, all);
            return Some((hwnd, false, 1));
        }
        if on_after && (sized || framed) {
            // A new frame that moves the client area within the window (a
            // menu bar that gains or loses rows) repaints all of it.
            let offset = |i: &abi::WindowInfo| (i.client[0] - i.window[0], i.client[1] - i.window[1]);
            let region = if framed && offset(before) != offset(&now) { Rgn::rect(rect([0, 0, nw, nh])) } else { gained() };
            invalidate(hwnd, Some(&region), abi::RDW_INVALIDATE | abi::RDW_ERASE | abi::RDW_FRAME);
            let w = now.window;
            // SAFETY: a plain call; the region goes after WM_NCPAINT.
            let rgn = unsafe { crate::paint::CreateRectRgn(w[0], w[1], w[2], w[3]) };
            // A new frame (SWP_FRAMECHANGED, SetMenu, DrawMenuBar) erases
            // the client area now even with nothing to erase, as a new
            // size does (win/tests/c/menudata.c).
            return Some((hwnd, sized || framed, if rgn == 0 { 1 } else { rgn }));
        }
        return None;
    }
    let parent = now.parent as usize;
    let Some(p) = query(parent) else { return None };
    // Window rectangles in the parent's client coordinates.
    let rel = |r: [i32; 4]| rect([r[0] - p.client[0], r[1] - p.client[1], r[2] - p.client[0], r[3] - p.client[1]]);
    let (old_r, new_r) = (rel(before.window), rel(now.window));
    let erase_parent = abi::RDW_INVALIDATE | abi::RDW_ERASE;
    if on_after && !on_before {
        invalidate(hwnd, None, all);
        if p.style & WS_CLIPCHILDREN == 0 {
            invalidate(parent, Some(&Rgn::rect(new_r)), erase_parent);
            return Some((parent, false, 1));
        }
        // (Measured: in a parent that clips its children the child gets
        // its WM_NCPAINT and WM_ERASEBKGND now.)
        return Some((hwnd, false, 1));
    }
    if on_before && !on_after {
        invalidate(parent, Some(&Rgn::rect(old_r)), erase_parent);
        return Some((parent, false, 1));
    }
    let uncovered = Rgn::combine(&Rgn::rect(old_r), &Rgn::rect(new_r), Op::Diff);
    if moved && !sized {
        crate::paint::move_bits(hwnd, [before.window[0], before.window[1]]);
    }
    if framed && !sized {
        // A new frame: the child's frame and background now (measured).
        invalidate(hwnd, None, abi::RDW_INVALIDATE | abi::RDW_ERASE | abi::RDW_FRAME);
        if !uncovered.is_empty() {
            invalidate(parent, Some(&uncovered), erase_parent);
        }
        return Some((hwnd, true, 1));
    }
    if sized || framed {
        invalidate(hwnd, Some(&gained()), abi::RDW_INVALIDATE | abi::RDW_ERASE | abi::RDW_FRAME);
    }
    if !uncovered.is_empty() {
        invalidate(parent, Some(&uncovered), erase_parent);
    }
    Some((parent, false, 1))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowPos(hwnd: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32 {
    i32::from(set_pos(hwnd, after, x, y, cx, cy, flags))
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveWindow(hwnd: usize, x: i32, y: i32, cx: i32, cy: i32, repaint: i32) -> i32 {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | if repaint != 0 { 0 } else { SWP_NOREDRAW };
    i32::from(set_pos(hwnd, 0, x, y, cx, cy, flags))
}

// ------------------------------------------------------ DefWindowProc ----

/// DefWindowProc for a caller of kind `ansi`.
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn def_proc(hwnd: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    match msg {
        WM_SETTINGCHANGE => {
            // The desktop's settings (the controls' accent) may have
            // changed.
            crate::shell::desktop_changed();
            0
        }
        WM_NCCREATE => {
            if lp != 0 {
                // SAFETY: the CREATESTRUCT of the message.
                let name = unsafe { (lp as *const CreateStruct).read().name };
                if name >= 0x10000 {
                    // SAFETY: the window's name, of the caller's kind.
                    let t = unsafe { if ansi { to_wide(bytes_z(name as *const u8)) } else { wide_z(name as *const u16).to_vec() } };
                    if t.first() != Some(&0xFFFF) {
                        set_kernel_text(hwnd, &t);
                    }
                }
            }
            1
        }
        WM_SETTEXT => {
            let t = if lp == 0 {
                Vec::new()
            } else {
                // SAFETY: the message's string.
                unsafe { if ansi { to_wide(bytes_z(lp as *const u8)) } else { wide_z(lp as *const u16).to_vec() } }
            };
            isize::from(set_kernel_text(hwnd, &t))
        }
        WM_GETTEXT => {
            if wp == 0 || lp == 0 {
                return 0;
            }
            let t = kernel_text(hwnd).unwrap_or_default();
            // SAFETY: the message's buffer of `wp` characters.
            unsafe {
                if ansi { copy_out(lp as *mut u8, wp, &to_ansi(&t)) as isize } else { copy_out(lp as *mut u16, wp, &t) as isize }
            }
        }
        WM_GETTEXTLENGTH => {
            let t = kernel_text(hwnd).unwrap_or_default();
            if ansi { to_ansi(&t).len() as isize } else { t.len() as isize }
        }
        WM_CLOSE => {
            destroy(hwnd);
            0
        }
        WM_NCCALCSIZE => {
            if lp != 0 {
                if let Some(i) = query(hwnd) {
                    // SAFETY: the message's RECT or NCCALCSIZE_PARAMS
                    // (which starts with the rectangle to change).
                    unsafe {
                        let r = lp as *mut [i32; 4];
                        let w = r.read();
                        let mut c = client_of(w, i.style, i.ex_style);
                        crate::menu::bar::nc_calc(hwnd, w, &mut c);
                        r.write(c);
                    }
                }
            }
            0
        }
        WM_WINDOWPOSCHANGING => {
            if lp != 0 {
                // SAFETY: the message's WINDOWPOS.
                let p = unsafe { &mut *(lp as *mut WindowPos) };
                if let Some(i) = query(hwnd) {
                    if p.flags & SWP_NOSIZE == 0 && sizes_from_frame(i.style) {
                        let (lo, hi) = min_max(hwnd, i.style, i.ex_style);
                        // A minimized window keeps its size (measured).
                        if i.style & crate::minmax::WS_MINIMIZE == 0 {
                            p.cx = p.cx.max(lo[0]).min(hi[0]);
                            p.cy = p.cy.max(lo[1]).min(hi[1]);
                        }
                    }
                }
            }
            0
        }
        WM_WINDOWPOSCHANGED => {
            if lp != 0 {
                // SAFETY: the message's WINDOWPOS.
                let f = unsafe { (lp as *const WindowPos).read().flags };
                if let Some(i) = query(hwnd) {
                    let (_, c, _) = rel_rects(&i);
                    // SIZE_RESTORED, SIZE_MINIMIZED, SIZE_MAXIMIZED.
                    let kind = if i.style & crate::minmax::WS_MINIMIZE != 0 {
                        1
                    } else if i.style & crate::minmax::WS_MAXIMIZE != 0 {
                        2
                    } else {
                        0
                    };
                    if f & SWP_HIDEWINDOW != 0 && kind == 2 {
                        // A maximized window hidden is told its size and
                        // place again (measured: WM_SIZE first).
                        send(hwnd, WM_SIZE, kind, makelong(c[2] - c[0], c[3] - c[1]), false);
                        send(hwnd, WM_MOVE, 0, makelong(c[0], c[1]), false);
                    }
                    if f & SWP_NOCLIENTMOVE == 0 {
                        send(hwnd, WM_MOVE, 0, makelong(c[0], c[1]), false);
                    }
                    let state = f & crate::minmax::SWP_STATECHANGED != 0;
                    if f & SWP_NOCLIENTSIZE == 0 || state && kind == 1 {
                        send(hwnd, WM_SIZE, kind, makelong(c[2] - c[0], c[3] - c[1]), false);
                        // A window with a caption that is not on the
                        // screen has its frame worked out again after a
                        // new size (measured: one more WM_NCCALCSIZE, with
                        // the rectangles unchanged; a visible one has not,
                        // nor one made maximized).
                        if i.style & WS_CAPTION == WS_CAPTION && !visible(hwnd) && !state {
                            recalc_frame(hwnd);
                        }
                    }
                }
            }
            0
        }
        crate::paint::WM_PAINT => crate::paint::def_paint(hwnd),
        crate::paint::WM_ERASEBKGND => crate::paint::def_erase(hwnd, wp),
        crate::paint::WM_NCPAINT => {
            crate::ncpaint::def_nc_paint(hwnd, wp);
            0
        }
        crate::print::WM_PRINT => crate::print::def_print(hwnd, wp, lp as u32),
        crate::focus::WM_NCACTIVATE => {
            // The frame keeps the state wParam gives; the caption shows it
            // at once (no message is sent): the compositor draws a
            // top-level window's, user32 a child window's.
            // (The high bits carry a minimized window's state.)
            crate::paint::set_frame_active(hwnd, wp & 0xFFFF != 0);
            if visible(hwnd) && query(hwnd).is_some_and(|i| i.style & WS_CAPTION == WS_CAPTION && i.style & WS_CHILD != 0) {
                crate::ncpaint::def_nc_paint(hwnd, 1);
            }
            1
        }
        crate::focus::WM_ACTIVATE => {
            // Activated and not minimized: the window takes the focus.
            if wp & 0xFFFF != 0 && (wp >> 16) & 0xFFFF == 0 {
                crate::focus::set_focus(hwnd);
            }
            0
        }
        // (Measured, wnddefault.c.) WM_QUERYENDSESSION, WM_QUERYOPEN,
        // WM_ICONERASEBKGND, WM_SETHOTKEY, WM_POWERBROADCAST and
        // WM_DEVICECHANGE.
        0x0011 | 0x0013 | 0x0027 | 0x0032 | 0x0218 | 0x0219 => 1,
        // The list box does what it always does; WM_POINTERACTIVATE.
        crate::controls::WM_VKEYTOITEM | crate::controls::WM_CHARTOITEM | 0x024B => -1,
        crate::controls::WM_SYSTIMER => {
            if wp == crate::caret::TIMER_ID {
                crate::caret::blink(hwnd);
            }
            0
        }
        WM_CANCELMODE => {
            if crate::input::capture() == hwnd {
                crate::input::set_capture(0);
            }
            0
        }
        crate::controls::WM_CTLCOLORMSGBOX..=crate::controls::WM_CTLCOLORSTATIC => crate::controls::def_ctlcolor(msg, wp),
        crate::dialog::WM_CHANGEUISTATE | crate::dialog::WM_UPDATEUISTATE | crate::dialog::WM_QUERYUISTATE => crate::dialog::def_ui(hwnd, msg, wp),
        crate::movesize::WM_SYSCOMMAND => crate::movesize::sys_command(hwnd, wp, lp),
        crate::movesize::WM_KEYDOWN | crate::movesize::WM_KEYUP | crate::movesize::WM_SYSKEYDOWN | crate::movesize::WM_SYSKEYUP | crate::movesize::WM_SYSCHAR => {
            crate::movesize::key(hwnd, msg, wp, lp)
        }
        _ => crate::input::def_proc(hwnd, msg, wp, lp).unwrap_or(0),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefWindowProcW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: forwarded.
    unsafe { def_proc(hwnd, msg, wp, lp, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefWindowProcA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: forwarded.
    unsafe { def_proc(hwnd, msg, wp, lp, true) }
}

/// Moves a window by `(dx, dy)` with no WM_WINDOWPOSCHANGING or
/// WM_WINDOWPOSCHANGED, only WM_MOVE (measured: ScrollWindowEx's
/// SW_SCROLLCHILDREN moves the children so).
pub(crate) fn shift_quietly(hwnd: usize, dx: i32, dy: i32) {
    let Some(i) = query(hwnd) else { return };
    let (w, c, o) = rel_rects(&i);
    let off = |r: [i32; 4]| [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
    store_rects(hwnd, off(w), off(c), o, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
    send(hwnd, WM_MOVE, 0, makelong(c[0] + dx, c[1] + dy), false);
}

/// Sets the stored extended style without messages (the controls'
/// own changes at creation).
pub(crate) fn set_ex_style_quietly(hwnd: usize, ex: u32) {
    let mut out = [0u64; 2];
    // SAFETY: a valid out pair.
    unsafe { NtUserWindowLong(hwnd, GWL_EXSTYLE as isize as usize, ex as usize, (8 | abi::LONG_SET) as usize, out.as_mut_ptr() as usize) };
}
