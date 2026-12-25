//! Painting: window DCs (GetDC, GetDCEx, GetWindowDC, ReleaseDC), update
//! regions (InvalidateRect and its kin, GetUpdateRect, UpdateWindow,
//! RedrawWindow), BeginPaint/EndPaint, what DefWindowProc does for
//! WM_PAINT, WM_ERASEBKGND and WM_NCPAINT, system colours, and the
//! rectangle helpers (SetRect, IntersectRect ...).
//!
//! The kernel keeps each window's update region and its pending
//! WM_NCPAINT, WM_ERASEBKGND and internal paint; gdi32 draws. A window DC
//! is a gdi32 DC on the top-level window's surface, offset to the window
//! and clipped to what of it is visible ([`get_dc`]), which the kernel
//! works out. Measured on Windows 11 (win/tests/c/wndshow.c, wndpaint.c):
//!
//! * BeginPaint takes the update region; it sends WM_NCPAINT (wParam 1)
//!   if the frame is to be drawn and then WM_ERASEBKGND with its DC if
//!   the background is to be erased; PAINTSTRUCT.fErase says whether the
//!   background is still to be erased (WM_ERASEBKGND returned 0).
//! * WM_PAINT comes from GetMessage/PeekMessage for a window whose update
//!   region is not empty (or that asked for an internal paint), parents
//!   before children, after posted messages and before timers.
//! * DefWindowProc's WM_ERASEBKGND fills with the class's background
//!   brush (a COLOR_* + 1 value meaning that system colour's brush) and
//!   returns 1; with no brush it returns 0.

use crate::sys::*;
use crate::window::{self, send};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn};
use opos_winabi::user as abi;

pub const WM_PAINT: u32 = 0x000F;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_NCPAINT: u32 = 0x0085;

pub const DCX_WINDOW: u32 = 0x1;
pub const DCX_CACHE: u32 = 0x2;
pub const DCX_CLIPCHILDREN: u32 = 0x8;
pub const DCX_CLIPSIBLINGS: u32 = 0x10;
pub const DCX_PARENTCLIP: u32 = 0x20;
pub const DCX_EXCLUDERGN: u32 = 0x40;
pub const DCX_INTERSECTRGN: u32 = 0x80;
pub const DCX_EXCLUDEUPDATE: u32 = 0x100;
pub const DCX_INTERSECTUPDATE: u32 = 0x200;
pub const DCX_USESTYLE: u32 = 0x1_0000;
/// user32's own DCs (frames, menus, moving pixels): the window's
/// WS_CLIPCHILDREN and WS_CLIPSIBLINGS clip, CS_PARENTDC does not.
pub const DCX_SYSTEM: u32 = 0x2000_0000;

const RDW_UPDATENOW: u32 = 0x100;
const RDW_ERASENOW: u32 = 0x200;

const CS_OWNDC: u32 = 0x20;
const CS_CLASSDC: u32 = 0x40;
const CS_PARENTDC: u32 = 0x80;
const ERROR_DC_NOT_FOUND: u32 = 1425;
const GCL_STYLE: i32 = -26;
const GCLP_HBRBACKGROUND: i32 = -10;

const PATCOPY: u32 = 0x00F0_0021;
const DSTINVERT: u32 = 0x0055_0009;

// ----------------------------------------------------------- gdi32 ----

/// What gdi32's OpGdiCreateSurfaceDC takes.
#[repr(C)]
struct SurfaceDcInfo {
    hwnd: u64,
    bits: u64,
    width: i32,
    height: i32,
    stride: i32,
    org_x: i32,
    org_y: i32,
    count: u32,
    rects: u64,
    screen_x: i32,
    screen_y: i32,
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpGdiCreateSurfaceDC(info: *const SurfaceDcInfo) -> usize;
    fn OpGdiUpdateSurfaceDC(h: usize, info: *const SurfaceDcInfo) -> i32;
    fn OpGdiDeleteSurfaceDC(h: usize) -> i32;
    fn OpGdiCreateScreenDC() -> usize;
    fn OpGdiFillRect(hdc: usize, r: *const Rect, brush: usize, rop3: u32) -> i32;
    fn OpGdiMakePermanent(h: usize) -> i32;
    pub fn GdiFlush() -> i32;
    fn DeleteDC(h: usize) -> i32;
    fn CreateSolidBrush(color: u32) -> usize;
    pub fn DeleteObject(h: usize) -> i32;
    fn SetTextColor(hdc: usize, color: u32) -> u32;
    fn SetBkMode(hdc: usize, mode: i32) -> i32;
    pub fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> usize;
    fn ExtCreateRegion(xform: usize, size: u32, data: *const u8) -> usize;
    fn GetRegionData(h: usize, size: u32, out: *mut u8) -> u32;
    fn CombineRgn(dst: usize, a: usize, b: usize, mode: i32) -> i32;
    fn BitBlt(dst: usize, x: i32, y: i32, cx: i32, cy: i32, src: usize, sx: i32, sy: i32, rop: u32) -> i32;
    fn GetObjectType(h: usize) -> u32;
}

/// The rectangles of a region handle (None if it is not one).
pub(crate) fn region_of(h: usize) -> Option<Rgn> {
    // SAFETY: a size query.
    let need = unsafe { GetRegionData(h, 0, core::ptr::null_mut()) };
    if need < 32 {
        return None;
    }
    let mut buf = vec![0u8; need as usize];
    // SAFETY: a buffer of `need` bytes.
    if unsafe { GetRegionData(h, need, buf.as_mut_ptr()) } == 0 {
        return None;
    }
    let n = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
    let mut v = Vec::with_capacity(n);
    for i in 0..n {
        let at = 32 + 16 * i;
        let f = |k: usize| i32::from_le_bytes([buf[at + 4 * k], buf[at + 4 * k + 1], buf[at + 4 * k + 2], buf[at + 4 * k + 3]]);
        v.push(Rect::new(f(0), f(1), f(2), f(3)));
    }
    Some(Rgn::from_rects(&v))
}

/// Sets region handle `h` to `r`; returns its complexity (0 on failure).
pub(crate) fn set_region(h: usize, r: &Rgn) -> i32 {
    let rects: Vec<Rect> = r.rects().collect();
    let mut data = vec![0u8; 32 + 16 * rects.len()];
    let put = |d: &mut [u8], at: usize, v: i32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut data, 0, 32);
    put(&mut data, 4, 1);
    put(&mut data, 8, rects.len() as i32);
    put(&mut data, 12, 16 * rects.len() as i32);
    let b = r.bounds();
    for (k, v) in [b.left, b.top, b.right, b.bottom].into_iter().enumerate() {
        put(&mut data, 16 + 4 * k, v);
    }
    for (i, rc) in rects.iter().enumerate() {
        for (k, v) in [rc.left, rc.top, rc.right, rc.bottom].into_iter().enumerate() {
            put(&mut data, 32 + 16 * i + 4 * k, v);
        }
    }
    // SAFETY: a well-formed RGNDATA.
    let tmp = unsafe { ExtCreateRegion(0, data.len() as u32, data.as_ptr()) };
    if tmp == 0 {
        return 0;
    }
    // SAFETY: two region handles; RGN_COPY.
    let c = unsafe { CombineRgn(h, tmp, 0, 5) };
    // SAFETY: our own region.
    unsafe { DeleteObject(tmp) };
    c
}

// ------------------------------------------------------- kernel calls ----

/// The window's update state: (flags, bounds, rectangles in client
/// coordinates); `op` is UPD_GET or UPD_BEGIN (which takes the region and
/// the erase, frame and internal-paint marks).
pub(crate) fn update_state(hwnd: usize, op: u32) -> Option<(u32, Rect, Vec<Rect>)> {
    let mut cap = 16usize;
    loop {
        let mut buf = vec![Rect::default(); cap];
        let mut info = abi::UpdateInfo::default();
        // SAFETY: a buffer of `cap` rectangles and the out structure.
        let s = unsafe { NtUserUpdate(hwnd, op as usize, buf.as_mut_ptr() as usize, cap, 0, &mut info as *mut _ as usize) };
        if s == STATUS_TOO_SMALL || (s >= 0 && info.count as usize > cap) {
            cap = info.count as usize + 16;
            continue;
        }
        check(s).ok()?;
        buf.truncate(info.count as usize);
        let b = info.bounds;
        return Some((info.flags, Rect::new(b[0], b[1], b[2], b[3]), buf));
    }
}

fn update_flags(hwnd: usize) -> u32 {
    let mut info = abi::UpdateInfo::default();
    // SAFETY: the out structure; no rectangles asked for.
    let s = unsafe { NtUserUpdate(hwnd, abi::UPD_GET as usize, 0, 0, 0, &mut info as *mut _ as usize) };
    if s < 0 { 0 } else { info.flags }
}

/// Takes the pending WM_NCPAINT and WM_ERASEBKGND marks.
fn take_nc(hwnd: usize) {
    // SAFETY: no buffers.
    unsafe { NtUserUpdate(hwnd, abi::UPD_TAKE_NC as usize, 0, 0, 0, 0) };
}

/// Adds `area` (client coordinates; None: the whole client area) to the
/// update region of `hwnd` (RDW_* flags say what else).
pub fn invalidate(hwnd: usize, area: Option<&Rgn>, flags: u32) -> bool {
    let rects: Vec<Rect> = area.map(|r| r.rects().collect()).unwrap_or_default();
    let p = if area.is_some() { rects.as_ptr() as usize } else { 0 };
    // An empty area still needs a pointer (an empty list, not "all").
    let empty = [Rect::default(); 1];
    let p = if area.is_some() && rects.is_empty() { empty.as_ptr() as usize } else { p };
    // SAFETY: `rects.len()` rectangles (or none).
    check(unsafe { NtUserUpdate(hwnd, abi::UPD_INVALIDATE as usize, p, rects.len(), flags as usize, 0) }).is_ok()
}

pub fn validate(hwnd: usize, area: Option<&Rgn>, flags: u32) -> bool {
    let rects: Vec<Rect> = area.map(|r| r.rects().collect()).unwrap_or_default();
    let empty = [Rect::default(); 1];
    let p = match area {
        None => 0,
        Some(_) if rects.is_empty() => empty.as_ptr() as usize,
        Some(_) => rects.as_ptr() as usize,
    };
    // SAFETY: as for `invalidate`.
    check(unsafe { NtUserUpdate(hwnd, abi::UPD_VALIDATE as usize, p, rects.len(), flags as usize, 0) }).is_ok()
}

/// The windows of `hwnd`'s tree (parents first) with painting pending.
fn pending(hwnd: usize) -> Vec<usize> {
    let mut cap = 16usize;
    loop {
        let mut buf = vec![0u64; cap];
        let mut info = abi::UpdateInfo::default();
        // SAFETY: a buffer of `cap` handles and the out structure.
        let s = unsafe { NtUserUpdate(hwnd, abi::UPD_PENDING as usize, buf.as_mut_ptr() as usize, cap, 0, &mut info as *mut _ as usize) };
        if s < 0 {
            return Vec::new();
        }
        if info.count as usize > cap {
            cap = info.count as usize + 16;
            continue;
        }
        return buf[..info.count as usize].iter().map(|&h| h as usize).collect();
    }
}

/// What the kernel says about a DC on `hwnd` and its visible rectangles
/// (in DC coordinates).
fn dc_info(hwnd: usize, flags: u32) -> Option<(abi::DcInfo, Vec<Rect>)> {
    let mut cap = 16usize;
    loop {
        let mut buf = vec![Rect::default(); cap];
        let mut info = abi::DcInfo::default();
        // SAFETY: the in/out structure and `cap` rectangles.
        let s = unsafe { NtUserGetDCInfo(hwnd, flags as usize, &mut info as *mut _ as usize, buf.as_mut_ptr() as usize, cap) };
        if s == STATUS_TOO_SMALL {
            cap = info.count as usize + 16;
            continue;
        }
        check(s).ok()?;
        buf.truncate(info.count as usize);
        return Some((info, buf));
    }
}

// ------------------------------------------------------------- DCs ----

struct Entry {
    hdc: usize,
    hwnd: usize,
    /// A class or own DC (CS_OWNDC, CS_CLASSDC): kept until the window goes.
    own: bool,
    /// GetDCEx's region, which the system owns and deletes with the DC.
    rgn: usize,
}

static DCS: Lock<Vec<Entry>> = Lock::new(Vec::new());
/// DCs given back lately: releasing one again fails without an error, as
/// releasing one of Windows's cached DCs does.
static RELEASED: Lock<Vec<usize>> = Lock::new(Vec::new());
/// Changes the bits `mask` of what `hwnd`'s frame shows to `value`
/// (`user::FRAME_*`, kept by the kernel, which the compositor draws from);
/// returns what it showed before.
fn frame_state(hwnd: usize, mask: u32, value: u32) -> u32 {
    let mut old = 0u32;
    // SAFETY: an out value.
    unsafe { NtUserFrameState(hwnd, mask as usize, value as usize, (&raw mut old) as usize) };
    old
}

/// Records whether `hwnd`'s frame is drawn active: set and cleared by
/// DefWindowProc's WM_NCACTIVATE (its wParam), as Windows keeps the state
/// the last WM_NCACTIVATE gave, not the active window.
pub fn set_frame_active(hwnd: usize, on: bool) {
    frame_state(hwnd, abi::FRAME_ACTIVE, if on { abi::FRAME_ACTIVE } else { 0 });
}

fn frame_active(hwnd: usize) -> bool {
    frame_state(hwnd, 0, 0) & abi::FRAME_ACTIVE != 0
}

/// Shows caption button `hit` (HTMINBUTTON, HTMAXBUTTON, HTCLOSE; 0:
/// none) of `hwnd` held down (`pressed`: drawn pushed, as while the
/// cursor is over it).
pub fn set_frame_button(hwnd: usize, hit: u32, pressed: bool) {
    let v = (hit << abi::FRAME_BUTTON_SHIFT) & abi::FRAME_BUTTON | if pressed { abi::FRAME_PRESSED } else { 0 };
    frame_state(hwnd, abi::FRAME_BUTTON | abi::FRAME_PRESSED, v);
}

fn class_style(hwnd: usize) -> u32 {
    crate::class::GetClassLongW(hwnd, GCL_STYLE)
}

/// A DC on `hwnd` (0: the screen) with GetDCEx's `flags`; `clip` is
/// GetDCEx's region (screen coordinates).
///
/// Measured: without DCX_CACHE or DCX_USESTYLE, a window whose class has
/// no DC of its own gets none; DCX_PARENTCLIP (and CS_PARENTDC with
/// DCX_USESTYLE, unless the window has WS_CLIPSIBLINGS or
/// WS_CLIPCHILDREN) clips to the parent's visible area instead of the
/// window's, children included even if the parent has WS_CLIPCHILDREN
/// (win/tests/c/wndparentdc.c; the standard controls' classes all have
/// CS_PARENTDC); without DCX_USESTYLE the window's own WS_CLIPCHILDREN
/// and WS_CLIPSIBLINGS do not clip either.
pub fn get_dc(hwnd: usize, clip: Option<&Rgn>, flags: u32) -> usize {
    if hwnd == 0 {
        // SAFETY: a plain call.
        let h = unsafe { OpGdiCreateScreenDC() };
        if h != 0 {
            DCS.with(|d| d.push(Entry { hdc: h, hwnd: 0, own: false, rgn: 0 }));
        }
        return h;
    }
    let Some(w) = query(hwnd) else { return 0 };
    let cs = class_style(hwnd);
    let class_dc = cs & (CS_OWNDC | CS_CLASSDC) != 0;
    if flags & (DCX_CACHE | DCX_USESTYLE) == 0 && !class_dc {
        return 0;
    }
    let mut kflags = flags & (DCX_WINDOW | DCX_CLIPCHILDREN | DCX_CLIPSIBLINGS);
    if flags & (DCX_USESTYLE | DCX_SYSTEM) == 0 {
        kflags |= abi::DCX_NO_STYLE;
    }
    let mut parent_clip = flags & DCX_PARENTCLIP != 0;
    if flags & DCX_USESTYLE != 0 {
        if w.style & 0x0200_0000 != 0 {
            kflags |= DCX_CLIPCHILDREN;
        }
        if w.style & 0x0400_0000 != 0 {
            kflags |= DCX_CLIPSIBLINGS;
        }
        parent_clip |= cs & CS_PARENTDC != 0 && w.style & 0x0600_0000 == 0;
    }
    let Some((info, rects)) = dc_info(hwnd, kflags) else { return 0 };
    let mut vis = Rgn::from_rects(&rects);
    if parent_clip && w.style & window::WS_CHILD != 0 && w.parent != 0 {
        // The parent's visible client area, in this DC's coordinates.
        if let (Some((pi, prects)), Some(p)) = (dc_info(w.parent as usize, abi::DCX_KEEP_CHILDREN), query(w.parent as usize)) {
            let mut pv = Rgn::from_rects(&prects);
            pv.offset(p.client[0] - info.screen_x, p.client[1] - info.screen_y);
            let _ = pi;
            vis = pv;
        }
    }
    if let Some(c) = clip {
        let mut c = c.clone();
        c.offset(-info.screen_x, -info.screen_y);
        if flags & DCX_INTERSECTRGN != 0 {
            vis = Rgn::combine(&vis, &c, Op::And);
        } else if flags & DCX_EXCLUDERGN != 0 {
            vis = Rgn::combine(&vis, &c, Op::Diff);
        }
    }
    if flags & (DCX_INTERSECTUPDATE | DCX_EXCLUDEUPDATE) != 0 {
        if let Some((_, _, list)) = update_state(hwnd, abi::UPD_GET) {
            let mut u = Rgn::from_rects(&list);
            u.offset(w.client[0] - info.screen_x, w.client[1] - info.screen_y);
            vis = Rgn::combine(&vis, &u, if flags & DCX_INTERSECTUPDATE != 0 { Op::And } else { Op::Diff });
        }
    }
    let list: Vec<Rect> = vis.rects().collect();
    let s = SurfaceDcInfo {
        hwnd: info.top,
        bits: info.bits,
        width: info.width,
        height: info.height,
        stride: info.stride,
        org_x: info.org_x,
        org_y: info.org_y,
        count: list.len() as u32,
        rects: list.as_ptr() as u64,
        screen_x: info.screen_x,
        screen_y: info.screen_y,
    };
    let own = flags & (DCX_WINDOW | DCX_CACHE) == 0 && class_dc;
    if own {
        if let Some(h) = DCS.with(|d| d.iter().find(|e| e.own && e.hwnd == hwnd).map(|e| e.hdc)) {
            // SAFETY: a valid description.
            unsafe { OpGdiUpdateSurfaceDC(h, &s) };
            return h;
        }
    }
    // SAFETY: a valid description; `list` lives through the call.
    let h = unsafe { OpGdiCreateSurfaceDC(&s) };
    if h != 0 {
        DCS.with(|d| d.push(Entry { hdc: h, hwnd, own, rgn: 0 }));
    }
    h
}

/// ReleaseDC (measured): 1 for a DC GetDC gave out; 0 without an error
/// for one already given back (or deleted with DeleteDC); 0 with
/// ERROR_DC_NOT_FOUND for any other handle, memory DCs included.
pub fn release_dc(hwnd: usize, hdc: usize) -> i32 {
    let _ = hwnd;
    // SAFETY: plain calls.
    let alive = unsafe { GetObjectType(hdc) } != 0;
    let e = DCS.with(|d| {
        let i = d.iter().position(|e| e.hdc == hdc)?;
        if d[i].own && alive {
            return Some((true, d[i].hwnd, 0));
        }
        let e = d.remove(i);
        Some((false, e.hwnd, e.rgn))
    });
    let Some((own, w, rgn)) = e else {
        if !RELEASED.with(|r| r.contains(&hdc)) {
            set_error(ERROR_DC_NOT_FOUND);
        }
        return 0;
    };
    if rgn != 0 {
        // SAFETY: the region GetDCEx took over.
        unsafe { DeleteObject(rgn) };
    }
    if !alive {
        // Deleted with DeleteDC meanwhile.
        return 0;
    }
    if own {
        // SAFETY: a plain call.
        unsafe { GdiFlush() };
        return 1;
    }
    // SAFETY: our screen or window DC.
    unsafe {
        if w == 0 {
            DeleteDC(hdc);
        } else {
            OpGdiDeleteSurfaceDC(hdc);
        }
    }
    RELEASED.with(|r| {
        if r.len() >= 64 {
            r.remove(0);
        }
        r.push(hdc);
    });
    1
}

/// Deletes the own DC of a window that goes.
pub fn forget_window(hwnd: usize) {
    let own: Vec<usize> = DCS.with(|d| {
        let v = d.iter().filter(|e| e.hwnd == hwnd).map(|e| e.hdc).collect();
        d.retain(|e| e.hwnd != hwnd);
        v
    });
    for h in own {
        // SAFETY: our window DC.
        unsafe { OpGdiDeleteSurfaceDC(h) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDC(hwnd: usize) -> usize {
    if hwnd != 0 && !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    get_dc(hwnd, None, DCX_USESTYLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowDC(hwnd: usize) -> usize {
    if hwnd != 0 && !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    get_dc(hwnd, None, DCX_WINDOW | DCX_USESTYLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDCEx(hwnd: usize, rgn: usize, flags: u32) -> usize {
    if hwnd != 0 && !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let takes = flags & (DCX_INTERSECTRGN | DCX_EXCLUDERGN) != 0 && rgn != 0;
    let clip = if takes { Some(region_of(rgn).unwrap_or_else(Rgn::empty)) } else { None };
    let h = get_dc(hwnd, clip.as_ref(), flags & !DCX_SYSTEM);
    if h != 0 && takes {
        // The region is the system's now; it goes with the DC.
        DCS.with(|d| {
            if let Some(e) = d.iter_mut().find(|e| e.hdc == h) {
                e.rgn = rgn;
            }
        });
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseDC(hwnd: usize, hdc: usize) -> i32 {
    release_dc(hwnd, hdc)
}

#[unsafe(no_mangle)]
pub extern "system" fn WindowFromDC(hdc: usize) -> usize {
    // (The screen's DC is the desktop's.)
    DCS.with(|d| d.iter().find(|e| e.hdc == hdc).map_or(0, |e| if e.hwnd == 0 { window::DESKTOP } else { e.hwnd }))
}

// ------------------------------------------------------ BeginPaint ----

/// PAINTSTRUCT.
#[repr(C)]
#[derive(Default)]
pub struct PaintStruct {
    pub hdc: usize,
    pub erase: i32,
    pub paint: [i32; 4],
    pub restore: i32,
    pub inc_update: i32,
    pub reserved: [u8; 32],
}

/// The client area's origin on the screen.
fn client_origin(hwnd: usize) -> [i32; 2] {
    query(hwnd).map_or([0, 0], |i| [i.client[0], i.client[1]])
}

/// A DC on the client area clipped to `area` (client coordinates).
fn dc_for(hwnd: usize, area: &Rgn) -> usize {
    let o = client_origin(hwnd);
    let mut s = area.clone();
    s.offset(o[0], o[1]);
    get_dc(hwnd, Some(&s), DCX_INTERSECTRGN | DCX_USESTYLE)
}

/// # Safety
/// `ps` is null or points at a PAINTSTRUCT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BeginPaint(hwnd: usize, ps: *mut PaintStruct) -> usize {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    if ps.is_null() {
        return 0;
    }
    let Some((flags, bounds, rects)) = update_state(hwnd, abi::UPD_BEGIN) else { return 0 };
    if flags & abi::UPDATE_FRAME != 0 {
        send(hwnd, WM_NCPAINT, 1, 0, false);
    }
    let area = Rgn::from_rects(&rects);
    crate::caret::paint_begin(hwnd);
    // The whole client area invalid at once: the DC GetDC gives (a
    // CS_PARENTDC child's covers its parent's client area).
    let hdc = if flags & abi::UPDATE_WHOLE != 0 { get_dc(hwnd, None, DCX_USESTYLE) } else { dc_for(hwnd, &area) };
    let erase = if flags & abi::UPDATE_ERASE != 0 && hdc != 0 { send(hwnd, WM_ERASEBKGND, hdc, 0, false) == 0 } else { false };
    let b = if area.is_empty() { Rect::default() } else { bounds };
    // SAFETY: the caller's PAINTSTRUCT.
    unsafe {
        ps.write(PaintStruct { hdc, erase: i32::from(erase), paint: [b.left, b.top, b.right, b.bottom], restore: 0, inc_update: 0, reserved: [0; 32] });
    }
    hdc
}

/// # Safety
/// `ps` is null or points at the PAINTSTRUCT BeginPaint filled.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EndPaint(hwnd: usize, ps: *const PaintStruct) -> i32 {
    if ps.is_null() {
        return 0;
    }
    // SAFETY: the caller's PAINTSTRUCT.
    let hdc = unsafe { (*ps).hdc };
    release_dc(hwnd, hdc);
    crate::caret::paint_end(hwnd);
    1
}

/// Sends what is pending of WM_NCPAINT (with `nc` as wParam) and
/// WM_ERASEBKGND now; `force` sends WM_ERASEBKGND even with no erase
/// pending (after a window's size changes, as Windows does).
pub fn erase_now(hwnd: usize, force: bool, nc: usize) {
    let Some((flags, _, rects)) = update_state(hwnd, abi::UPD_GET) else { return };
    if flags & (abi::UPDATE_FRAME | abi::UPDATE_ERASE) == 0 && !force {
        return;
    }
    take_nc(hwnd);
    if flags & abi::UPDATE_FRAME != 0 {
        send(hwnd, WM_NCPAINT, nc, 0, false);
    }
    if flags & abi::UPDATE_ERASE != 0 || force {
        let hdc = dc_for(hwnd, &Rgn::from_rects(&rects));
        if hdc != 0 {
            send(hwnd, WM_ERASEBKGND, hdc, 0, false);
            release_dc(hwnd, hdc);
        }
    }
}

/// Paints now: WM_PAINT to the windows of `hwnd`'s tree (or `hwnd` alone)
/// that need it, parents first; the others get what is pending of
/// WM_NCPAINT and WM_ERASEBKGND.
pub fn update_now(hwnd: usize, children: bool) {
    let list = if children { pending(hwnd) } else { vec![hwnd] };
    for h in list {
        let f = update_flags(h);
        if f & (abi::UPDATE_REGION | abi::UPDATE_INTERNAL) != 0 {
            send(h, WM_PAINT, 0, 0, false);
        } else if f & (abi::UPDATE_ERASE | abi::UPDATE_FRAME) != 0 {
            erase_now(h, false, 1);
        }
    }
}

// --------------------------------------------- invalidation calls ----

fn rect_arg(r: *const [i32; 4]) -> Option<Rgn> {
    if r.is_null() {
        return None;
    }
    // SAFETY: the caller's RECT.
    let r = unsafe { r.read_unaligned() };
    Some(Rgn::rect(Rect::new(r[0], r[1], r[2], r[3]).ordered()))
}

/// InvalidateRect(NULL, ...): every top-level window.
fn invalidate_all(flags: u32) {
    for h in window::list(0, 0, false) {
        invalidate(h, None, flags | abi::RDW_ALLCHILDREN | abi::RDW_FRAME);
    }
}

/// # Safety
/// `r` is null or points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InvalidateRect(hwnd: usize, r: *const [i32; 4], erase: i32) -> i32 {
    let flags = abi::RDW_INVALIDATE | if erase != 0 { abi::RDW_ERASE } else { 0 };
    if hwnd == 0 {
        invalidate_all(flags);
        return 1;
    }
    if !window::exists(hwnd) {
        // Measured: TRUE, with the error set.
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 1;
    }
    i32::from(invalidate(hwnd, rect_arg(r).as_ref(), flags))
}

#[unsafe(no_mangle)]
pub extern "system" fn InvalidateRgn(hwnd: usize, rgn: usize, erase: i32) -> i32 {
    let flags = abi::RDW_INVALIDATE | if erase != 0 { abi::RDW_ERASE } else { 0 };
    if hwnd == 0 {
        invalidate_all(flags);
        return 1;
    }
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let area = if rgn == 0 { None } else { Some(region_of(rgn).unwrap_or_else(Rgn::empty)) };
    i32::from(invalidate(hwnd, area.as_ref(), flags))
}

/// # Safety
/// `r` is null or points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ValidateRect(hwnd: usize, r: *const [i32; 4]) -> i32 {
    if hwnd == 0 {
        return 1;
    }
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    i32::from(validate(hwnd, rect_arg(r).as_ref(), 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn ValidateRgn(hwnd: usize, rgn: usize) -> i32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let area = if rgn == 0 { None } else { Some(region_of(rgn).unwrap_or_else(Rgn::empty)) };
    i32::from(validate(hwnd, area.as_ref(), 0))
}

/// # Safety
/// `r` is null or points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUpdateRect(hwnd: usize, r: *mut [i32; 4], erase: i32) -> i32 {
    let Some((flags, b, rects)) = update_state(hwnd, abi::UPD_GET) else { return 0 };
    let any = !rects.is_empty();
    if !r.is_null() {
        let b = if any { b } else { Rect::default() };
        // SAFETY: the caller's RECT.
        unsafe { r.write([b.left, b.top, b.right, b.bottom]) };
    }
    if erase != 0 && flags & (abi::UPDATE_ERASE | abi::UPDATE_FRAME) != 0 {
        erase_now(hwnd, false, 1);
    }
    i32::from(any)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUpdateRgn(hwnd: usize, rgn: usize, erase: i32) -> i32 {
    let Some((flags, _, rects)) = update_state(hwnd, abi::UPD_GET) else { return 0 };
    let c = set_region(rgn, &Rgn::from_rects(&rects));
    if erase != 0 && flags & (abi::UPDATE_ERASE | abi::UPDATE_FRAME) != 0 {
        erase_now(hwnd, false, 1);
    }
    c
}

#[unsafe(no_mangle)]
pub extern "system" fn UpdateWindow(hwnd: usize) -> i32 {
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    update_now(hwnd, true);
    1
}

/// # Safety
/// `r` is null or points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RedrawWindow(hwnd: usize, r: *const [i32; 4], rgn: usize, flags: u32) -> i32 {
    if hwnd == 0 {
        if flags & abi::RDW_INVALIDATE != 0 {
            invalidate_all(flags & (abi::RDW_ERASE | abi::RDW_INTERNALPAINT));
        }
        return 1;
    }
    if !window::exists(hwnd) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let area = if !r.is_null() {
        rect_arg(r)
    } else if rgn != 0 {
        Some(region_of(rgn).unwrap_or_else(Rgn::empty))
    } else {
        None
    };
    let kids = abi::RDW_ALLCHILDREN | abi::RDW_NOCHILDREN;
    if flags & abi::RDW_INVALIDATE != 0 {
        invalidate(hwnd, area.as_ref(), flags & (abi::RDW_ERASE | abi::RDW_FRAME | abi::RDW_INTERNALPAINT | kids));
    } else if flags & abi::RDW_INTERNALPAINT != 0 {
        invalidate(hwnd, Some(&Rgn::empty()), abi::RDW_INTERNALPAINT);
    }
    if flags & abi::RDW_VALIDATE != 0 {
        validate(hwnd, area.as_ref(), flags & (abi::RDW_NOERASE | abi::RDW_NOFRAME | abi::RDW_NOINTERNALPAINT | abi::RDW_ALLCHILDREN));
    }
    let children = flags & abi::RDW_NOCHILDREN == 0;
    if flags & RDW_UPDATENOW != 0 {
        update_now(hwnd, children);
    } else if flags & RDW_ERASENOW != 0 {
        let list = if children { pending(hwnd) } else { vec![hwnd] };
        for h in list {
            erase_now(h, false, 1);
        }
    }
    1
}

// ------------------------------------------------ DefWindowProc parts ----

/// The brush a class background value stands for (COLOR_* + 1 values are
/// system colours).
fn brush_of(b: usize) -> usize {
    if b != 0 && b <= 31 { sys_brush(b as u32 - 1) } else { b }
}

/// DefWindowProc's WM_ERASEBKGND.
pub fn def_erase(hwnd: usize, hdc: usize) -> isize {
    let b = brush_of(crate::class::GetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND));
    if b == 0 || hdc == 0 {
        return 0;
    }
    let Some(i) = query(hwnd) else { return 0 };
    let r = Rect::new(0, 0, i.client[2] - i.client[0], i.client[3] - i.client[1]);
    // SAFETY: a valid RECT.
    unsafe { OpGdiFillRect(hdc, &r, b, PATCOPY) };
    1
}

/// DefWindowProc's WM_PAINT: BeginPaint and EndPaint.
pub fn def_paint(hwnd: usize) -> isize {
    let mut ps = PaintStruct { hdc: 0, erase: 0, paint: [0; 4], restore: 0, inc_update: 0, reserved: [0; 32] };
    // SAFETY: our PAINTSTRUCT.
    unsafe {
        if BeginPaint(hwnd, &mut ps) != 0 {
            EndPaint(hwnd, &ps);
        }
    }
    0
}

const WS_CAPTION: u32 = 0x00C0_0000;
const WS_EX_CLIENTEDGE: u32 = 0x200;
const COLOR_BTNFACE: u32 = 15;
const COLOR_BTNSHADOW: u32 = 16;
const COLOR_BTNHIGHLIGHT: u32 = 20;
const COLOR_3DDKSHADOW: u32 = 21;
const COLOR_3DLIGHT: u32 = 22;
const COLOR_WINDOWFRAME: u32 = 6;
const DT_SINGLELINE: u32 = 0x20;
const DT_VCENTER: u32 = 0x4;
const DT_NOPREFIX: u32 = 0x800;
const TRANSPARENT: i32 = 1;

/// A theme colour (premultiplied-free `0xAARRGGBB`) over an opaque one,
/// as a COLORREF.
fn colorref(argb: u32, under: u32) -> u32 {
    let a = argb >> 24;
    let ch = |i: u32| (((argb >> i) & 0xFF) * a + ((under >> i) & 0xFF) * (255 - a) + 127) / 255;
    ch(16) | (ch(8) << 8) | (ch(0) << 16)
}

/// DefWindowProc's WM_NCPAINT (`rgn` is 1, all, or a region in screen
/// coordinates).
///
/// A top-level window's frame and caption are the compositor's
/// (desktop/compositor/src/theme.rs): it shows the window's surface only
/// inside the frame (from the frame's inner edge and the client area,
/// whichever reaches further out), so here only what lies between the
/// frame and the client area is drawn: the room WM_NCCALCSIZE left there
/// in the button-face colour, and a client edge (WS_EX_CLIENTEDGE) as a
/// sunken 3-D edge.
///
/// Whether `hwnd` is a child window whose frame DefWindowProc draws in
/// the theme's colours (a caption, or a border wider than a control's):
/// what a change of the light or dark mode draws again.
pub fn theme_framed(hwnd: usize) -> bool {
    let Some(i) = query(hwnd) else { return false };
    let (b, _) = opos_winabi::frame::size(i.style, i.ex_style, window::legacy());
    i.style & window::WS_CHILD != 0 && (i.style & WS_CAPTION == WS_CAPTION || b > 1)
}

/// A child window's frame is drawn here: a border without a caption is a
/// one-pixel outline in the window-frame colour (a control's), the rest
/// of the frame is the theme's frame colour, and a caption is the theme's
/// caption bar with the window's text (no caption buttons are drawn,
/// though they are hit-tested), in the apps' mode (light or dark) as the
/// compositor draws top-level windows' frames.
pub fn def_nc_paint(hwnd: usize, rgn: usize) {
    use opos_winabi::frame;
    let t = abi::apps_palette(crate::shell::desktop());
    let Some(i) = query(hwnd) else { return };
    let (w, c) = (i.window, i.client);
    if c == w {
        return;
    }
    let (style, ex) = (i.style, i.ex_style);
    let child = style & window::WS_CHILD != 0;
    let (ww, wh) = (w[2] - w[0], w[3] - w[1]);
    let client = Rect::new(c[0] - w[0], c[1] - w[1], c[2] - w[0], c[3] - w[1]);
    let (b, top) = frame::size(style, ex, window::legacy());
    // Inside the frame: what the compositor shows of a top-level window.
    let inner = Rect::new(b.min(client.left), top.min(client.top), (ww - b).max(client.right), (wh - b).max(client.bottom));
    if !child && inner.left == client.left && inner.top == client.top && inner.right == client.right && inner.bottom == client.bottom {
        return;
    }
    let clip = if rgn > 1 { region_of(rgn) } else { None };
    let hdc = match &clip {
        Some(r) => get_dc(hwnd, Some(r), DCX_WINDOW | DCX_CACHE | DCX_INTERSECTRGN | DCX_SYSTEM),
        None => get_dc(hwnd, None, DCX_WINDOW | DCX_CACHE | DCX_SYSTEM),
    };
    if hdc == 0 {
        return;
    }
    let fill = |r: &Rect, brush: usize| {
        if r.right > r.left && r.bottom > r.top {
            // SAFETY: a valid RECT.
            unsafe { OpGdiFillRect(hdc, r, brush, PATCOPY) };
        }
    };
    let fill_color = |r: &Rect, color: u32| {
        // SAFETY: a plain call.
        let brush = unsafe { CreateSolidBrush(color) };
        fill(r, brush);
        // SAFETY: the brush made above.
        unsafe { DeleteObject(brush) };
    };
    let all = Rgn::rect(Rect::new(0, 0, ww, wh));
    let caption = style & WS_CAPTION == WS_CAPTION;
    if child && (b > 0 || caption) {
        let active = frame_active(hwnd);
        let frame_c = colorref(if active { t.frame_active } else { t.frame_inactive } | 0xFF00_0000, 0);
        let outer = Rgn::combine(&all, &Rgn::rect(inner), Op::Diff);
        if b == 1 && !caption {
            // A control's border.
            for r in outer.rects() {
                fill(&r, sys_brush(COLOR_WINDOWFRAME));
            }
        } else {
            for r in outer.rects() {
                fill_color(&r, frame_c);
            }
            let rim = colorref(if active { t.border_active } else { t.border_inactive }, frame_c.swap_bytes() >> 8);
            for r in [Rect::new(0, 0, ww, 1), Rect::new(0, wh - 1, ww, wh), Rect::new(0, 0, 1, wh), Rect::new(ww - 1, 0, ww, wh)] {
                fill_color(&r, rim);
            }
        }
        if caption && inner.top > b {
            let bar = Rect::new(b, b, ww - b, inner.top);
            let under = frame_c.swap_bytes() >> 8;
            fill_color(&bar, colorref(if active { t.caption_active } else { t.caption_inactive }, under));
            let mut text = [0u16; 256];
            let mut len = 0usize;
            // SAFETY: a buffer of 256 units and an out length.
            unsafe { NtUserWindowText(hwnd, 0, text.as_mut_ptr() as usize, text.len(), (&raw mut len) as usize) };
            let mut tr = Rect::new(bar.left + 8, bar.top, bar.right - 8, bar.bottom);
            // SAFETY: our DC; the text and rectangle are valid.
            unsafe {
                SetTextColor(hdc, colorref(if active { t.text_active } else { t.text_inactive }, 0));
                SetBkMode(hdc, TRANSPARENT);
                crate::text::DrawTextW(hdc, text.as_ptr(), len.min(256) as i32, (&raw mut tr).cast(), DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            }
        }
    }
    // Between the frame and the client area.
    let between = Rgn::combine(&Rgn::rect(inner), &Rgn::rect(client), Op::Diff);
    for r in between.rects() {
        fill(&r, sys_brush(COLOR_BTNFACE));
    }
    if ex & WS_EX_CLIENTEDGE != 0 {
        // Around the client area and its scroll bars (what is inside the
        // frame, of which the edge is the innermost part).
        let e = Rect::new(inner.left - frame::CX_EDGE, inner.top - frame::CX_EDGE, inner.right + frame::CX_EDGE, inner.bottom + frame::CX_EDGE);
        let edge = |r: Rect, tl: u32, br: u32| {
            fill(&Rect::new(r.left, r.top, r.right - 1, r.top + 1), sys_brush(tl));
            fill(&Rect::new(r.left, r.top, r.left + 1, r.bottom - 1), sys_brush(tl));
            fill(&Rect::new(r.left, r.bottom - 1, r.right, r.bottom), sys_brush(br));
            fill(&Rect::new(r.right - 1, r.top, r.right, r.bottom), sys_brush(br));
        };
        edge(e, COLOR_BTNSHADOW, COLOR_BTNHIGHLIGHT);
        edge(Rect::new(e.left + 1, e.top + 1, e.right - 1, e.bottom - 1), COLOR_3DDKSHADOW, COLOR_3DLIGHT);
    }
    crate::controls::scrollbar::nc_paint(hwnd, hdc);
    if !child {
        crate::menu::bar::paint(hwnd, hdc);
    }
    release_dc(hwnd, hdc);
}

/// The surface of top-level window `hwnd` in this process: (first byte,
/// width, height, row pitch).
pub fn surface(hwnd: usize) -> Option<(u64, i32, i32, i32)> {
    let (info, _) = dc_info(hwnd, DCX_WINDOW)?;
    (info.bits != 0 && info.top == hwnd as u64).then_some((info.bits, info.width, info.height, info.stride))
}

/// Copies the pixels of a window's old surface (before a new size) into
/// its new one, as far as both reach, so that only what the window gained
/// is painted again.
pub fn keep_surface(hwnd: usize, old: (u64, i32, i32, i32)) {
    let Some(new) = surface(hwnd) else { return };
    if new.0 == old.0 {
        return;
    }
    let (w, h) = (old.1.min(new.1), old.2.min(new.2));
    if w <= 0 || h <= 0 {
        return;
    }
    for y in 0..h as u64 {
        // SAFETY: both surfaces are mapped in this process (the kernel
        // keeps the old view for two more sizes), `w` pixels of row `y`
        // lie inside each.
        unsafe {
            core::ptr::copy_nonoverlapping((old.0 + y * old.3 as u64) as *const u8, (new.0 + y * new.3 as u64) as *mut u8, 4 * w as usize);
        }
    }
    let r = [0, 0, w, h];
    // SAFETY: one rectangle.
    unsafe { NtUserSurfaceDamage(hwnd, r.as_ptr() as usize, 1) };
}

/// Copies what a window showed at `from` (its window rectangle before a
/// move, screen coordinates) to where it is now, within its top-level
/// window's surface (a child window moving keeps its pixels, as on
/// Windows).
pub fn move_bits(hwnd: usize, from: [i32; 2]) {
    let Some(i) = query(hwnd) else { return };
    let top = window::top_level(hwnd);
    let Some(t) = query(top) else { return };
    let hdc = get_dc(top, None, DCX_WINDOW | DCX_CACHE | DCX_SYSTEM);
    if hdc == 0 {
        return;
    }
    let (w, h) = (i.window[2] - i.window[0], i.window[3] - i.window[1]);
    let (sx, sy) = (from[0] - t.window[0], from[1] - t.window[1]);
    let (dx, dy) = (i.window[0] - t.window[0], i.window[1] - t.window[1]);
    // SAFETY: our DC, copying within it.
    unsafe { BitBlt(hdc, dx, dy, w, h, hdc, sx, sy, 0x00CC_0020) };
    release_dc(top, hdc);
}

// ---------------------------------------------------- system colours ----

/// Windows 11's default colours (COLORREF), COLOR_SCROLLBAR (0) to
/// COLOR_MENUBAR (30), measured with GetSysColor (25 is unused: 0).
const SYS_COLORS: [u32; 31] = [
    0xC8C8C8, 0x000000, 0xD1B499, 0xDBCDBF, 0xF0F0F0, 0xFFFFFF, 0x646464, 0x000000, 0x000000, 0x000000, 0xB4B4B4, 0xFCF7F4, 0xABABAB, 0xD47800,
    0xFFFFFF, 0xF0F0F0, 0xA0A0A0, 0x6D6D6D, 0x000000, 0x000000, 0xFFFFFF, 0x696969, 0xE3E3E3, 0x000000, 0xE1FFFF, 0x000000, 0xCC6600, 0xEAD1B9,
    0xF2E4D7, 0xD47800, 0xF0F0F0,
];

static BRUSHES: [AtomicUsize; 31] = [const { AtomicUsize::new(0) }; 31];

/// The brush of system colour `i` (made once, permanent).
pub fn sys_brush(i: u32) -> usize {
    let Some(slot) = BRUSHES.get(i as usize) else { return 0 };
    let h = slot.load(Ordering::Acquire);
    if h != 0 {
        return h;
    }
    // SAFETY: plain calls.
    let b = unsafe { CreateSolidBrush(SYS_COLORS[i as usize]) };
    if b == 0 {
        return 0;
    }
    // SAFETY: our own brush.
    unsafe { OpGdiMakePermanent(b) };
    match slot.compare_exchange(0, b, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => b,
        Err(other) => {
            // SAFETY: the brush made above, not handed out (permanent
            // objects are not freed: it stays unused).
            other
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSysColor(i: i32) -> u32 {
    SYS_COLORS.get(i as usize).copied().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSysColorBrush(i: i32) -> usize {
    if !(0..31).contains(&i) {
        return 0;
    }
    sys_brush(i as u32)
}

// --------------------------------------------------------- filling ----

fn brush_arg(b: usize) -> usize {
    brush_of(b)
}

/// The dotted focus rectangle: every other pixel of a one-pixel ring
/// inverted (so drawing it again takes it away), as Windows draws it.
///
/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawFocusRect(hdc: usize, r: *const [i32; 4]) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let r = unsafe { r.read_unaligned() };
    if r[2] <= r[0] || r[3] <= r[1] {
        return 1;
    }
    let dot = |x: i32, y: i32| {
        if (x + y) & 1 == 0 {
            // SAFETY: a plain call on the caller's DC.
            unsafe { crate::controls::draw::PatBlt(hdc, x, y, 1, 1, crate::controls::draw::DSTINVERT) };
        }
    };
    for x in r[0]..r[2] {
        dot(x, r[1]);
        if r[3] - 1 > r[1] {
            dot(x, r[3] - 1);
        }
    }
    for y in r[1] + 1..r[3] - 1 {
        dot(r[0], y);
        if r[2] - 1 > r[0] {
            dot(r[2] - 1, y);
        }
    }
    1
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FillRect(hdc: usize, r: *const [i32; 4], brush: usize) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT (RECT and Rect have one layout).
    unsafe { OpGdiFillRect(hdc, r as *const Rect, brush_arg(brush), PATCOPY) }
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FrameRect(hdc: usize, r: *const [i32; 4], brush: usize) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let rc = rect(unsafe { r.read_unaligned() }).ordered();
    let b = brush_arg(brush);
    if rc.is_empty() {
        return 1;
    }
    let sides = [
        Rect::new(rc.left, rc.top, rc.right, rc.top + 1),
        Rect::new(rc.left, rc.bottom - 1, rc.right, rc.bottom),
        Rect::new(rc.left, rc.top, rc.left + 1, rc.bottom),
        Rect::new(rc.right - 1, rc.top, rc.right, rc.bottom),
    ];
    let mut ok = 1;
    for s in sides {
        // SAFETY: a valid RECT.
        ok &= unsafe { OpGdiFillRect(hdc, &s, b, PATCOPY) };
    }
    ok
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InvertRect(hdc: usize, r: *const [i32; 4]) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    unsafe { OpGdiFillRect(hdc, r as *const Rect, 0, DSTINVERT) }
}

// ------------------------------------------------------- rectangles ----

/// A RECT's four values as a rectangle.
pub fn rect(a: [i32; 4]) -> Rect {
    Rect::new(a[0], a[1], a[2], a[3])
}

/// Reads a RECT (None for a null pointer).
unsafe fn rd(r: *const [i32; 4]) -> Option<[i32; 4]> {
    // SAFETY: the caller's RECT.
    if r.is_null() { None } else { Some(unsafe { r.read_unaligned() }) }
}

fn empty(r: [i32; 4]) -> bool {
    r[2] <= r[0] || r[3] <= r[1]
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetRect(r: *mut [i32; 4], l: i32, t: i32, rt: i32, b: i32) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    unsafe { r.write_unaligned([l, t, rt, b]) };
    1
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetRectEmpty(r: *mut [i32; 4]) -> i32 {
    // SAFETY: forwarded.
    unsafe { SetRect(r, 0, 0, 0, 0) }
}

/// # Safety
/// The pointers are RECTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyRect(d: *mut [i32; 4], s: *const [i32; 4]) -> i32 {
    // SAFETY: the caller's RECT.
    let Some(v) = (unsafe { rd(s) }) else { return 0 };
    if d.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    unsafe { d.write_unaligned(v) };
    1
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InflateRect(r: *mut [i32; 4], dx: i32, dy: i32) -> i32 {
    // SAFETY: the caller's RECT.
    let Some(v) = (unsafe { rd(r) }) else { return 0 };
    // SAFETY: the caller's RECT.
    unsafe { r.write_unaligned([v[0] - dx, v[1] - dy, v[2] + dx, v[3] + dy]) };
    1
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OffsetRect(r: *mut [i32; 4], dx: i32, dy: i32) -> i32 {
    // SAFETY: the caller's RECT.
    let Some(v) = (unsafe { rd(r) }) else { return 0 };
    // SAFETY: the caller's RECT.
    unsafe { r.write_unaligned([v[0] + dx, v[1] + dy, v[2] + dx, v[3] + dy]) };
    1
}

/// # Safety
/// The pointers are RECTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IntersectRect(d: *mut [i32; 4], a: *const [i32; 4], b: *const [i32; 4]) -> i32 {
    // SAFETY: the caller's RECTs.
    let (Some(x), Some(y)) = (unsafe { rd(a) }, unsafe { rd(b) }) else { return 0 };
    if d.is_null() {
        return 0;
    }
    let r = [x[0].max(y[0]), x[1].max(y[1]), x[2].min(y[2]), x[3].min(y[3])];
    let ok = !empty(x) && !empty(y) && !empty(r);
    // SAFETY: the caller's RECT.
    unsafe { d.write_unaligned(if ok { r } else { [0; 4] }) };
    i32::from(ok)
}

/// # Safety
/// The pointers are RECTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnionRect(d: *mut [i32; 4], a: *const [i32; 4], b: *const [i32; 4]) -> i32 {
    // SAFETY: the caller's RECTs.
    let (Some(x), Some(y)) = (unsafe { rd(a) }, unsafe { rd(b) }) else { return 0 };
    if d.is_null() {
        return 0;
    }
    let r = match (empty(x), empty(y)) {
        (true, true) => [0; 4],
        (true, false) => y,
        (false, true) => x,
        (false, false) => [x[0].min(y[0]), x[1].min(y[1]), x[2].max(y[2]), x[3].max(y[3])],
    };
    // SAFETY: the caller's RECT.
    unsafe { d.write_unaligned(r) };
    i32::from(!empty(r))
}

/// # Safety
/// The pointers are RECTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubtractRect(d: *mut [i32; 4], a: *const [i32; 4], b: *const [i32; 4]) -> i32 {
    // SAFETY: the caller's RECTs.
    let (Some(x), Some(y)) = (unsafe { rd(a) }, unsafe { rd(b) }) else { return 0 };
    if d.is_null() {
        return 0;
    }
    // The result is a rectangle only when `b` covers a whole side of `a`.
    let mut r = x;
    if !empty(x) && !empty(y) {
        let covers_x = y[0] <= x[0] && y[2] >= x[2];
        let covers_y = y[1] <= x[1] && y[3] >= x[3];
        if covers_x && covers_y {
            r = [0; 4];
        } else if covers_x && y[1] <= x[1] && y[3] > x[1] {
            r[1] = y[3];
        } else if covers_x && y[3] >= x[3] && y[1] < x[3] {
            r[3] = y[1];
        } else if covers_y && y[0] <= x[0] && y[2] > x[0] {
            r[0] = y[2];
        } else if covers_y && y[2] >= x[2] && y[0] < x[2] {
            r[2] = y[0];
        }
    }
    let r = if empty(r) { [0; 4] } else { r };
    // SAFETY: the caller's RECT.
    unsafe { d.write_unaligned(r) };
    i32::from(!empty(r))
}

/// # Safety
/// The pointers are RECTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualRect(a: *const [i32; 4], b: *const [i32; 4]) -> i32 {
    // SAFETY: the caller's RECTs.
    let (Some(x), Some(y)) = (unsafe { rd(a) }, unsafe { rd(b) }) else { return 0 };
    i32::from(x == y)
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsRectEmpty(r: *const [i32; 4]) -> i32 {
    // SAFETY: the caller's RECT.
    unsafe { rd(r) }.map_or(1, |v| i32::from(empty(v)))
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PtInRect(r: *const [i32; 4], pt: u64) -> i32 {
    // A POINT passed by value comes in one register: x low, y high.
    let (x, y) = (pt as u32 as i32, (pt >> 32) as u32 as i32);
    // SAFETY: the caller's RECT.
    unsafe { rd(r) }.map_or(0, |v| i32::from(x >= v[0] && x < v[2] && y >= v[1] && y < v[3]))
}
