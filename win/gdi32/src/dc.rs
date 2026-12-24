//! Device contexts: memory DCs (a bitmap selected into them), the screen
//! DC (no pixels of its own: programs never draw on the screen directly,
//! the compositor does), and window DCs, which user32 makes on a window's
//! surface with [`OpGdiCreateSurfaceDC`]. Attributes, MM_TEXT coordinates
//! (viewport and window origins), clipping and SaveDC/RestoreDC.
//!
//! Measured on Windows 11 (win/tests/c/gdiobj.c, gdidraw.c): a memory DC
//! starts with a 1x1 monochrome bitmap, BLACK_PEN, WHITE_BRUSH, text black,
//! background white and OPAQUE, R2_COPYPEN, BLACKONWHITE, MM_TEXT and
//! ALTERNATE; its GetDeviceCaps are the screen's (32 bits per pixel,
//! RASTERCAPS 0x7E99, NUMCOLORS -1). SetBkMode, SetROP2 and
//! SetPolyFillMode take any value. IntersectClipRect returns COMPLEXREGION
//! whatever the result; ExcludeClipRect NULLREGION when nothing is left and
//! COMPLEXREGION otherwise; SelectClipRgn the complexity of what is left
//! visible. A bitmap can be selected into one DC at a time.

use crate::state::*;
use crate::sys::{self, ERROR_INVALID_PARAMETER};
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gdi::pixel::{Bits, Kind};
use opos_gdi::region::{COMPLEXREGION, NULLREGION, Op};
use opos_gdi::{Rect, Rgn};

const ERROR: i32 = 0;
const CLR_INVALID: u32 = 0xFFFF_FFFF;

pub fn new_dc(kind: u32, vis: Rgn) -> Dc {
    Dc {
        kind,
        surface: None,
        screen: false,
        bitmap: 0,
        pen: stock(7),
        brush: stock(0),
        font: stock(13),
        palette: stock(15),
        a: Attrs::new(),
        eff: vis.clone(),
        vis,
        saved: Vec::new(),
        dirty: Rect::default(),
    }
}

fn add_dc(g: &mut Gdi, dc: Dc) -> usize {
    let (pen, brush, font, palette, bitmap) = (dc.pen, dc.brush, dc.font, dc.palette, dc.bitmap);
    let h = g.add(Obj::Dc(Box::new(dc)));
    if h == 0 {
        return 0;
    }
    for o in [pen, brush, font, palette] {
        if let Some(s) = g.slot_mut(o as usize) {
            s.selected += 1;
        }
    }
    // The stock 1x1 bitmap is in every new memory DC at once: it is not
    // recorded as being in one (measured: it goes back into any of them).
    if bitmap != g.default_bitmap {
        if let Some(b) = g.bitmap_mut(bitmap as usize) {
            b.dc = h;
        }
    }
    h as usize
}

fn bitmap_rect(g: &Gdi, h: u32) -> Rect {
    g.bitmap(h as usize).map_or(Rect::default(), |b| Rect::new(0, 0, b.bits.width, b.bits.height))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCompatibleDC(_hdc: usize) -> usize {
    with(|g| {
        let bm = g.default_bitmap;
        let mut dc = new_dc(OBJ_MEMDC, Rgn::rect(bitmap_rect(g, bm)));
        dc.bitmap = bm;
        add_dc(g, dc)
    })
}

/// The screen DC: the screen's size and capabilities, nothing to draw on.
pub fn screen_dc() -> usize {
    with(|g| {
        let (w, h) = sys::screen_size();
        let mut dc = new_dc(OBJ_DC, Rgn::empty());
        dc.screen = true;
        dc.vis = Rgn::rect(Rect::new(0, 0, w, h));
        dc.update_eff();
        add_dc(g, dc)
    })
}

/// # Safety
/// The strings are NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDCW(_driver: *const u16, _device: *const u16, _port: *const u16, _mode: *const u8) -> usize {
    screen_dc()
}

/// # Safety
/// The strings are NUL-terminated or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDCA(_driver: *const u8, _device: *const u8, _port: *const u8, _mode: *const u8) -> usize {
    screen_dc()
}

/// # Safety
/// As CreateDCW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateICW(driver: *const u16, device: *const u16, port: *const u16, mode: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { CreateDCW(driver, device, port, mode) }
}

/// # Safety
/// As CreateDCA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateICA(driver: *const u8, device: *const u8, port: *const u8, mode: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { CreateDCA(driver, device, port, mode) }
}

/// Deselects everything a DC holds (before it goes).
fn release_objects(g: &mut Gdi, dc: &Dc) {
    for o in [dc.pen, dc.brush, dc.font, dc.palette] {
        g.deselect(o as usize);
    }
    g.unbind_bitmap(dc.bitmap as usize);
}

fn delete(g: &mut Gdi, h: usize) -> bool {
    let Some(Obj::Dc(dc)) = g.remove(h) else { return false };
    report(&dc);
    release_objects(g, &dc);
    // The objects its saved states held (counted as selected by SaveDC).
    for st in &dc.saved {
        for o in [st.pen, st.brush, st.font, st.palette] {
            g.deselect(o as usize);
        }
    }
    g.dirty_dcs.retain(|&d| d as usize != h);
    true
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteDC(h: usize) -> i32 {
    with(|g| {
        if g.dc(h).is_none() {
            return 0;
        }
        i32::from(delete(g, h))
    })
}

// ------------------------------------------------------ window DCs ----

/// What user32 hands over to make a DC on a window's surface.
#[repr(C)]
pub struct SurfaceDcInfo {
    /// The top-level window whose surface it is (damage goes there).
    pub hwnd: u64,
    /// The surface's first pixel (top row), its size and row pitch.
    pub bits: u64,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    /// Where the DC's (0, 0) is in the surface.
    pub org_x: i32,
    pub org_y: i32,
    /// The visible part, rectangles in DC (device) coordinates.
    pub count: u32,
    pub rects: u64,
    /// Where the DC's (0, 0) is on the screen.
    pub screen_x: i32,
    pub screen_y: i32,
}

/// # Safety
/// `info` is valid; its rectangles lie inside the surface.
unsafe fn surface_of(info: &SurfaceDcInfo) -> (Surface, Rgn) {
    let bits = Bits { base: info.bits as *mut u8, stride: info.stride as isize, width: info.width, height: info.height, bpp: 32, kind: Kind::Rgb32 };
    let mut v = Vec::with_capacity(info.count as usize);
    for i in 0..info.count as usize {
        // SAFETY: the caller's array of `count` rectangles.
        v.push(unsafe { (info.rects as *const Rect).add(i).read_unaligned() });
    }
    // Never past the surface, whatever the caller says.
    let room = Rect::new(-info.org_x, -info.org_y, info.width - info.org_x, info.height - info.org_y);
    let vis = Rgn::from_rects(&v).clip_rect(&room);
    (Surface { hwnd: info.hwnd as usize, bits, org: (info.org_x, info.org_y), screen: (info.screen_x, info.screen_y) }, vis)
}

/// OpOS's own: a DC on a window's surface (user32's GetDC, GetWindowDC,
/// BeginPaint).
///
/// # Safety
/// `info` points at a valid [`SurfaceDcInfo`]; the surface stays mapped
/// while the DC lives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpGdiCreateSurfaceDC(info: *const SurfaceDcInfo) -> usize {
    if info.is_null() {
        return 0;
    }
    // SAFETY: the caller's structure.
    let (s, vis) = unsafe { surface_of(&*info) };
    with(|g| {
        let mut dc = new_dc(OBJ_DC, vis);
        dc.surface = Some(s);
        add_dc(g, dc)
    })
}

/// OpOS's own: points a window DC at a (new) surface and visible region;
/// the clip region and attributes stay.
///
/// # Safety
/// As OpGdiCreateSurfaceDC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpGdiUpdateSurfaceDC(h: usize, info: *const SurfaceDcInfo) -> i32 {
    if info.is_null() {
        return 0;
    }
    // SAFETY: the caller's structure.
    let (s, vis) = unsafe { surface_of(&*info) };
    with(|g| {
        let Some(dc) = g.dc_mut(h) else { return 0 };
        if dc.surface.is_some_and(|o| o.hwnd != s.hwnd || o.bits.base != s.bits.base) {
            report(dc);
        }
        dc.surface = Some(s);
        dc.vis = vis;
        dc.update_eff();
        1
    })
}

/// OpOS's own: reports a window DC's damage and deletes it (ReleaseDC,
/// EndPaint).
#[unsafe(no_mangle)]
pub extern "system" fn OpGdiDeleteSurfaceDC(h: usize) -> i32 {
    with(|g| i32::from(g.dc(h).is_some_and(|d| d.surface.is_some()) && delete(g, h)))
}

/// OpOS's own: the screen DC (user32's GetDC(NULL)).
#[unsafe(no_mangle)]
pub extern "system" fn OpGdiCreateScreenDC() -> usize {
    screen_dc()
}

/// Sends a DC's damage to the kernel.
fn report(dc: &Dc) {
    if let Some(s) = dc.surface {
        if !dc.dirty.is_empty() {
            let r = dc.dirty;
            sys::damage(s.hwnd, &[[r.left, r.top, r.right, r.bottom]]);
        }
    }
}

/// Notes that a DC's pixels changed in `r` (device coordinates).
pub fn touched(g: &mut Gdi, h: usize, r: Rect) {
    if r.is_empty() {
        return;
    }
    let Some(dc) = g.dc_mut(h) else { return };
    let Some(s) = dc.surface else { return };
    let r = r.offset(s.org.0, s.org.1);
    let first = dc.dirty.is_empty();
    dc.dirty = if first { r } else { dc.dirty.union(&r) };
    if first {
        g.dirty_dcs.push(h as u32);
    }
}

/// Reports the damage of every window DC (GdiFlush, and user32 before it
/// looks at the thread's messages).
pub fn flush_all() {
    with(|g| {
        let list = core::mem::take(&mut g.dirty_dcs);
        for h in list {
            if let Some(dc) = g.dc_mut(h as usize) {
                report(dc);
                dc.dirty = Rect::default();
            }
        }
    })
}

// ------------------------------------------------------- selecting ----

#[unsafe(no_mangle)]
pub extern "system" fn SelectObject(hdc: usize, h: usize) -> usize {
    with(|g| {
        if g.dc(hdc).is_none() {
            sys::set_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
        let Some(o) = g.get(h) else { return 0 };
        let h32 = h as u32;
        match o {
            Obj::Region(r) => {
                let r = r.clone();
                let dc = g.dc_mut(hdc).unwrap();
                dc.a.clip = Some(r);
                dc.update_eff();
                return dc.eff.complexity() as usize;
            }
            Obj::Bitmap(b) => {
                let dc = g.dc(hdc).unwrap();
                if dc.kind != OBJ_MEMDC || (b.dc != 0 && b.dc as usize != hdc) {
                    return 0;
                }
                let r = Rect::new(0, 0, b.bits.width, b.bits.height);
                let old = dc.bitmap;
                if h32 != g.default_bitmap {
                    g.bitmap_mut(h).unwrap().dc = hdc as u32;
                }
                if old != h32 {
                    g.unbind_bitmap(old as usize);
                }
                let dc = g.dc_mut(hdc).unwrap();
                dc.bitmap = h32;
                dc.vis = Rgn::rect(r);
                dc.update_eff();
                return old as usize;
            }
            Obj::Dc(_) => return 0,
            _ => {}
        }
        let kind = o.kind();
        let dc = g.dc_mut(hdc).unwrap();
        let slot = match kind {
            OBJ_PEN | OBJ_EXTPEN => &mut dc.pen,
            OBJ_BRUSH => &mut dc.brush,
            OBJ_FONT => &mut dc.font,
            _ => return 0,
        };
        let old = core::mem::replace(slot, h32);
        if old != h32 {
            if let Some(s) = g.slot_mut(h) {
                s.selected += 1;
            }
            g.deselect(old as usize);
        }
        old as usize
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectPalette(hdc: usize, pal: usize, _background: i32) -> usize {
    with(|g| {
        if !matches!(g.get(pal), Some(Obj::Palette(_))) {
            return 0;
        }
        let Some(dc) = g.dc_mut(hdc) else { return 0 };
        let old = core::mem::replace(&mut dc.palette, pal as u32);
        if let Some(s) = g.slot_mut(pal) {
            s.selected += 1;
        }
        g.deselect(old as usize);
        old as usize
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn RealizePalette(hdc: usize) -> u32 {
    with(|g| if g.dc(hdc).is_some() { 0 } else { u32::MAX })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentObject(hdc: usize, kind: u32) -> usize {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        (match kind {
            OBJ_PEN | OBJ_EXTPEN => dc.pen,
            OBJ_BRUSH => dc.brush,
            OBJ_PAL => dc.palette,
            OBJ_FONT => dc.font,
            OBJ_BITMAP => dc.bitmap,
            _ => 0,
        }) as usize
    })
}

// ------------------------------------------------------ attributes ----

/// Reads or replaces one attribute of a DC; `bad` if there is no such DC.
fn attr<T: Copy>(hdc: usize, bad: T, f: impl FnOnce(&mut Attrs) -> T) -> T {
    with(|g| match g.dc_mut(hdc) {
        Some(dc) => f(&mut dc.a),
        None => {
            sys::set_error(ERROR_INVALID_PARAMETER);
            bad
        }
    })
}

macro_rules! attribute {
    ($set:ident, $get:ident, $field:ident, $t:ty, $bad:expr) => {
        #[unsafe(no_mangle)]
        pub extern "system" fn $set(hdc: usize, v: $t) -> $t {
            attr(hdc, $bad, |a| core::mem::replace(&mut a.$field, v))
        }
        #[unsafe(no_mangle)]
        pub extern "system" fn $get(hdc: usize) -> $t {
            attr(hdc, $bad, |a| a.$field)
        }
    };
}

attribute!(SetTextColor, GetTextColor, text, u32, CLR_INVALID);
attribute!(SetBkColor, GetBkColor, bk, u32, CLR_INVALID);
attribute!(SetBkMode, GetBkMode, bk_mode, i32, 0);
attribute!(SetROP2, GetROP2, rop2, i32, 0);
attribute!(SetPolyFillMode, GetPolyFillMode, fill, i32, 0);
attribute!(SetStretchBltMode, GetStretchBltMode, stretch, i32, 0);
attribute!(SetDCPenColor, GetDCPenColor, pen_color, u32, CLR_INVALID);
attribute!(SetDCBrushColor, GetDCBrushColor, brush_color, u32, CLR_INVALID);
attribute!(SetTextAlign, GetTextAlign, text_align, u32, u32::MAX);
attribute!(SetTextCharacterExtra, GetTextCharacterExtra, char_extra, i32, 0x8000_0000u32 as i32);
attribute!(SetArcDirection, GetArcDirection, arc_direction, i32, 0);
attribute!(SetLayout, GetLayout, layout, u32, u32::MAX);
attribute!(SetGraphicsMode, GetGraphicsMode, graphics_mode, i32, 0);
attribute!(SetICMMode, GetICMMode, icm, i32, 0);
attribute!(SetRelAbs, GetRelAbs, relabs, i32, 0);

#[unsafe(no_mangle)]
pub extern "system" fn SetMapMode(hdc: usize, mode: i32) -> i32 {
    attr(hdc, 0, |a| core::mem::replace(&mut a.map_mode, mode))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMapMode(hdc: usize) -> i32 {
    attr(hdc, 0, |a| a.map_mode)
}

/// Writes a POINT/SIZE if the pointer is not null.
fn out_pair(p: *mut (i32, i32), v: (i32, i32)) {
    if !p.is_null() {
        // SAFETY: the caller's POINT or SIZE.
        unsafe { p.write_unaligned(v) };
    }
}

fn pair(hdc: usize, out: *mut (i32, i32), f: impl FnOnce(&mut Attrs) -> (i32, i32)) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else { return 0 };
        let old = f(&mut dc.a);
        out_pair(out, old);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetViewportOrgEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| core::mem::replace(&mut a.vp_org, (x, y)))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetViewportOrgEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.vp_org)
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetViewportOrgEx(hdc: usize, dx: i32, dy: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| {
        let v = (a.vp_org.0 + dx, a.vp_org.1 + dy);
        core::mem::replace(&mut a.vp_org, v)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowOrgEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| core::mem::replace(&mut a.win_org, (x, y)))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowOrgEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.win_org)
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetWindowOrgEx(hdc: usize, dx: i32, dy: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| {
        let v = (a.win_org.0 + dx, a.win_org.1 + dy);
        core::mem::replace(&mut a.win_org, v)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetViewportExtEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| if a.map_mode == 1 { a.vp_ext } else { core::mem::replace(&mut a.vp_ext, (x, y)) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetViewportExtEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.vp_ext)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowExtEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| if a.map_mode == 1 { a.win_ext } else { core::mem::replace(&mut a.win_ext, (x, y)) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowExtEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.win_ext)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetBrushOrgEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| core::mem::replace(&mut a.brush_org, (x, y)))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetBrushOrgEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.brush_org)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentPositionEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.pos)
}

/// The DC origin (a window DC's place in its surface; 0 for others).
#[unsafe(no_mangle)]
pub extern "system" fn GetDCOrgEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        out_pair(out, dc.surface.map_or((0, 0), |s| s.screen));
        1
    })
}

fn convert(hdc: usize, pts: *mut (i32, i32), n: i32, to_dev: bool) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        for i in 0..n.max(0) as usize {
            // SAFETY: the caller's array of `n` POINTs.
            unsafe {
                let p = pts.add(i);
                let (x, y) = p.read_unaligned();
                p.write_unaligned(if to_dev { dc.to_dev(x, y) } else { dc.to_log(x, y) });
            }
        }
        1
    })
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LPtoDP(hdc: usize, pts: *mut (i32, i32), n: i32) -> i32 {
    convert(hdc, pts, n, true)
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DPtoLP(hdc: usize, pts: *mut (i32, i32), n: i32) -> i32 {
    convert(hdc, pts, n, false)
}

// -------------------------------------------------------- clipping ----

fn clip_op(hdc: usize, f: impl FnOnce(&mut Dc) -> i32) -> i32 {
    with(|g| match g.dc_mut(hdc) {
        Some(dc) => {
            let r = f(dc);
            dc.update_eff();
            r
        }
        None => ERROR,
    })
}

/// A logical rectangle in device coordinates.
fn dev_rect(dc: &Dc, l: i32, t: i32, r: i32, b: i32) -> Rect {
    let (dx, dy) = dc.offset();
    Rect::new(l, t, r, b).ordered().offset(dx, dy)
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectClipRgn(hdc: usize, rgn: usize) -> i32 {
    ExtSelectClipRgn(hdc, rgn, 5)
}

#[unsafe(no_mangle)]
pub extern "system" fn ExtSelectClipRgn(hdc: usize, rgn: usize, mode: i32) -> i32 {
    with(|g| {
        let r = g.region(rgn).cloned();
        let Some(dc) = g.dc_mut(hdc) else { return ERROR };
        match (mode, r) {
            (5, r) => dc.a.clip = r,
            (_, None) => {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return ERROR;
            }
            (1..=4, Some(r)) => {
                let base = dc.a.clip.clone().unwrap_or_else(|| dc.vis.clone());
                let op = match mode {
                    1 => Op::And,
                    2 => Op::Or,
                    3 => Op::Xor,
                    _ => Op::Diff,
                };
                dc.a.clip = Some(Rgn::combine(&base, &r, op));
            }
            _ => {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return ERROR;
            }
        }
        dc.update_eff();
        dc.eff.complexity()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn IntersectClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    clip_op(hdc, |dc| {
        let rect = dev_rect(dc, l, t, r, b);
        dc.a.clip = Some(match &dc.a.clip {
            Some(c) => c.clip_rect(&rect),
            None => Rgn::rect(rect),
        });
        COMPLEXREGION
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn ExcludeClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    clip_op(hdc, |dc| {
        let rect = dev_rect(dc, l, t, r, b);
        let base = dc.a.clip.clone().unwrap_or_else(|| dc.vis.clone());
        let c = Rgn::combine(&base, &Rgn::rect(rect), Op::Diff);
        let k = if c.is_empty() { NULLREGION } else { COMPLEXREGION };
        dc.a.clip = Some(c);
        k
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetClipRgn(hdc: usize, dx: i32, dy: i32) -> i32 {
    clip_op(hdc, |dc| {
        if let Some(c) = &mut dc.a.clip {
            c.offset(dx, dy);
        }
        0
    });
    with(|g| g.dc(hdc).map_or(ERROR, |dc| dc.eff.complexity()))
}

/// # Safety
/// `out` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipBox(hdc: usize, out: *mut Rect) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return ERROR };
        let (dx, dy) = dc.offset();
        let b = if dc.eff.is_empty() { Rect::default() } else { dc.eff.bounds().offset(-dx, -dy) };
        if !out.is_null() {
            // SAFETY: the caller's RECT.
            unsafe { out.write_unaligned(b) };
        }
        dc.eff.complexity()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipRgn(hdc: usize, rgn: usize) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return -1 };
        let c = dc.a.clip.clone();
        let Some(r) = g.region_mut(rgn) else { return -1 };
        match c {
            Some(c) => {
                *r = c;
                1
            }
            None => 0,
        }
    })
}

/// GetRandomRgn(SYSRGN): the visible region, in screen coordinates for
/// window DCs (here: surface coordinates).
#[unsafe(no_mangle)]
pub extern "system" fn GetRandomRgn(hdc: usize, rgn: usize, which: i32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return -1 };
        let r = match which {
            1 => match &dc.a.clip {
                Some(c) => c.clone(),
                None => return 0,
            },
            // SYSRGN: the visible region, on the screen.
            4 => {
                let mut v = dc.vis.clone();
                if let Some(s) = dc.surface {
                    v.offset(s.screen.0, s.screen.1);
                }
                v
            }
            _ => dc.eff.clone(),
        };
        let Some(out) = g.region_mut(rgn) else { return -1 };
        *out = r;
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PtVisible(hdc: usize, x: i32, y: i32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return -1 };
        let (x, y) = dc.to_dev(x, y);
        i32::from(dc.eff.contains(x, y))
    })
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RectVisible(hdc: usize, r: *const Rect) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let r = unsafe { r.read_unaligned() };
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        i32::from(dc.eff.overlaps(&dev_rect(dc, r.left, r.top, r.right, r.bottom)))
    })
}

// ------------------------------------------------ SaveDC, RestoreDC ----

#[unsafe(no_mangle)]
pub extern "system" fn SaveDC(hdc: usize) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else { return 0 };
        let s = Saved { a: dc.a.clone(), bitmap: dc.bitmap, pen: dc.pen, brush: dc.brush, font: dc.font, palette: dc.palette };
        dc.saved.push(s);
        let n = dc.saved.len() as i32;
        let objs = [dc.pen, dc.brush, dc.font, dc.palette];
        // Saved objects count as selected, so they are not deleted under the
        // saved state.
        for o in objs {
            if let Some(s) = g.slot_mut(o as usize) {
                s.selected += 1;
            }
        }
        n
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn RestoreDC(hdc: usize, level: i32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else { return 0 };
        let n = dc.saved.len() as i32;
        let target = if level < 0 { n + level + 1 } else { level };
        if target < 1 || target > n {
            return 0;
        }
        let mut dropped = dc.saved.split_off(target as usize - 1);
        let s = dropped.remove(0);
        let old = [dc.pen, dc.brush, dc.font, dc.palette];
        let old_bitmap = dc.bitmap;
        dc.a = s.a;
        dc.pen = s.pen;
        dc.brush = s.brush;
        dc.font = s.font;
        dc.palette = s.palette;
        let new_bitmap = s.bitmap;
        // The objects the dropped states held, and the old selection, are
        // released; the restored ones were counted when saved.
        let mut release: Vec<u32> = old.to_vec();
        for d in &dropped {
            release.extend([d.pen, d.brush, d.font, d.palette]);
        }
        for o in release {
            g.deselect(o as usize);
        }
        if new_bitmap != old_bitmap && g.bitmap(new_bitmap as usize).is_some_and(|b| b.dc == 0) {
            let r = bitmap_rect(g, new_bitmap);
            if new_bitmap != g.default_bitmap {
                g.bitmap_mut(new_bitmap as usize).unwrap().dc = hdc as u32;
            }
            g.unbind_bitmap(old_bitmap as usize);
            let dc = g.dc_mut(hdc).unwrap();
            dc.bitmap = new_bitmap;
            dc.vis = Rgn::rect(r);
        }
        g.dc_mut(hdc).unwrap().update_eff();
        1
    })
}

// ------------------------------------------------------------ caps ----

#[unsafe(no_mangle)]
pub extern "system" fn GetDeviceCaps(hdc: usize, index: i32) -> i32 {
    with(|g| {
        if g.dc(hdc).is_none() {
            return 0;
        }
        let (w, h) = sys::screen_size();
        match index {
            0 => 0x4000,     // DRIVERVERSION
            2 => 1,          // TECHNOLOGY: DT_RASDISPLAY
            4 => w * 254 / 960,   // HORZSIZE (mm at 96 DPI)
            6 => h * 254 / 960,   // VERTSIZE
            8 | 118 => w,    // HORZRES, DESKTOPHORZRES
            10 | 117 => h,   // VERTRES, DESKTOPVERTRES
            12 => 32,        // BITSPIXEL
            14 => 1,         // PLANES
            16 | 18 => -1,   // NUMBRUSHES, NUMPENS
            24 => -1,        // NUMCOLORS
            28 => 511,       // CURVECAPS
            30 => 254,       // LINECAPS
            32 => 255,       // POLYGONALCAPS
            34 => 0x7E04,    // TEXTCAPS
            36 => 1,         // CLIPCAPS
            38 => 0x7E99,    // RASTERCAPS
            40 | 42 => 36,   // ASPECTX, ASPECTY
            44 => 51,        // ASPECTXY
            88 | 90 => 96,   // LOGPIXELSX, LOGPIXELSY
            104 => 0,        // SIZEPALETTE
            106 => 20,       // NUMRESERVED
            108 => 24,       // COLORRES
            116 => 60,       // VREFRESH
            _ => 0,
        }
    })
}

/// # Safety
/// `out` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBoundsRect(_hdc: usize, out: *mut Rect, _flags: u32) -> u32 {
    if !out.is_null() {
        // SAFETY: the caller's RECT.
        unsafe { out.write_unaligned(Rect::default()) };
    }
    1 // DCB_RESET
}
