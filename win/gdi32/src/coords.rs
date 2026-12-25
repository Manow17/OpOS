//! A DC's coordinates: map modes, window and viewport, the world transform.
//!
//! Measured on Windows 11 (win/tests/c/gdixform.c): the metric map modes and
//! MM_ISOTROPIC take their extents from the screen's size in pixels and in
//! millimetres; MM_ANISOTROPIC and an extent of 0 leave the extents alone;
//! MM_ISOTROPIC shortens the viewport's longer side after every change; the
//! other modes accept new extents and ignore them. World transforms can only
//! be set in GM_ADVANCED, but one that is set still counts after
//! SetGraphicsMode(GM_COMPATIBLE).

use crate::dc::{attr, out_pair};
use crate::state::*;
use crate::sys::{self, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER};
use crate::xform::Xform;

const MM_TEXT: i32 = 1;
const MM_TWIPS: i32 = 6;
const MM_ISOTROPIC: i32 = 7;
const MM_ANISOTROPIC: i32 = 8;

pub const GM_COMPATIBLE: i32 = 1;
pub const GM_ADVANCED: i32 = 2;

impl Attrs {
    /// From logical to device coordinates.
    pub fn map(&self) -> Xform {
        let scale = |v: i32, w: i32| if v == w { 1.0 } else { f64::from(v) / f64::from(w) };
        let (sx, sy) = (scale(self.vp_ext.0, self.win_ext.0), scale(self.vp_ext.1, self.win_ext.1));
        let page = Xform {
            m11: sx,
            m22: sy,
            dx: f64::from(self.vp_org.0) - f64::from(self.win_org.0) * sx,
            dy: f64::from(self.vp_org.1) - f64::from(self.win_org.1) * sy,
            ..Xform::IDENTITY
        };
        self.world.then(&page)
    }

    /// MM_ISOTROPIC: the viewport's longer side becomes as long as the
    /// other one asks.
    fn keep_square(&mut self) {
        if self.map_mode != MM_ISOTROPIC {
            return;
        }
        let ((wx, wy), (vx, vy)) = (self.win_ext, self.vp_ext);
        let [wx, wy, ax, ay] = [wx, wy, vx, vy].map(|v| i64::from(v).abs());
        let fit = |other: i64, a: i64, b: i64, sign: i32| {
            let n = ((2 * other * a + b) / (2 * b)).clamp(1, i64::from(i32::MAX)) as i32;
            if sign < 0 { -n } else { n }
        };
        if ax * wy > ay * wx {
            self.vp_ext.0 = fit(ay, wx, wy, vx);
        } else {
            self.vp_ext.1 = fit(ax, wy, wx, vy);
        }
    }

    /// Whether the program can choose the extents.
    fn free_extents(&self) -> bool {
        matches!(self.map_mode, MM_ISOTROPIC | MM_ANISOTROPIC)
    }
}

/// The screen's width and height in millimetres (at 96 pixels to the inch).
pub fn screen_mm() -> (i32, i32) {
    let (w, h) = sys::screen_size();
    (w * 254 / 960, h * 254 / 960)
}

/// The window extents of a metric mode: how many of its units the screen is
/// wide and high.
fn metric_extents(mode: i32) -> (i32, i32) {
    // Units in 25.4 metres.
    let units = match mode {
        2 | MM_ISOTROPIC => 254_000, // MM_LOMETRIC
        3 => 2_540_000,              // MM_HIMETRIC
        4 => 100_000,                // MM_LOENGLISH
        5 => 1_000_000,              // MM_HIENGLISH
        _ => 1_440_000,              // MM_TWIPS
    };
    let (w, h) = screen_mm();
    let of = |mm: i32| ((i64::from(mm) * units + 12_700) / 25_400) as i32;
    (of(w), of(h))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMapMode(hdc: usize, mode: i32) -> i32 {
    attr(hdc, 0, |a| {
        match mode {
            MM_TEXT => (a.win_ext, a.vp_ext) = ((1, 1), (1, 1)),
            2..=MM_TWIPS | MM_ISOTROPIC => {
                let (w, h) = sys::screen_size();
                (a.win_ext, a.vp_ext) = (metric_extents(mode), (w, -h));
            }
            MM_ANISOTROPIC => {}
            _ => return 0,
        }
        let old = core::mem::replace(&mut a.map_mode, mode);
        a.keep_square();
        old
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMapMode(hdc: usize) -> i32 {
    attr(hdc, 0, |a| a.map_mode)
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
        let v = (a.vp_org.0.wrapping_add(dx), a.vp_org.1.wrapping_add(dy));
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
        let v = (a.win_org.0.wrapping_add(dx), a.win_org.1.wrapping_add(dy));
        core::mem::replace(&mut a.win_org, v)
    })
}

/// Sets the extents `which` picks, in the modes that let the program.
fn set_extents(hdc: usize, new: (i32, i32), old: *mut (i32, i32), which: fn(&mut Attrs) -> &mut (i32, i32)) -> i32 {
    pair(hdc, old, |a| {
        let was = *which(a);
        if a.free_extents() && new.0 != 0 && new.1 != 0 {
            *which(a) = new;
            a.keep_square();
        }
        was
    })
}

/// Multiplies and divides the extents `which` picks; 0 for a division by 0
/// and for extents that would become 0.
fn scale_extents(hdc: usize, by: [i32; 4], old: *mut (i32, i32), which: fn(&mut Attrs) -> &mut (i32, i32)) -> i32 {
    let [mx, dx, my, dy] = by.map(i64::from);
    if dx == 0 || dy == 0 {
        return 0;
    }
    let Some(was) = with(|g| g.dc_mut(hdc).map(|dc| (*which(&mut dc.a), dc.a.free_extents()))) else { return 0 };
    let ((x, y), free) = was;
    let new = ((i64::from(x) * mx / dx) as i32, (i64::from(y) * my / dy) as i32);
    if free && (new.0 == 0 || new.1 == 0) {
        return 0;
    }
    set_extents(hdc, new, old, which)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetViewportExtEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    set_extents(hdc, (x, y), old, |a| &mut a.vp_ext)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetViewportExtEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.vp_ext)
}

#[unsafe(no_mangle)]
pub extern "system" fn ScaleViewportExtEx(hdc: usize, mx: i32, dx: i32, my: i32, dy: i32, old: *mut (i32, i32)) -> i32 {
    scale_extents(hdc, [mx, dx, my, dy], old, |a| &mut a.vp_ext)
}

/// An extent of 0 is refused here (SetViewportExtEx only ignores it).
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowExtEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    if (x == 0 || y == 0) && attr(hdc, false, |a| a.free_extents()) {
        return 0;
    }
    set_extents(hdc, (x, y), old, |a| &mut a.win_ext)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowExtEx(hdc: usize, out: *mut (i32, i32)) -> i32 {
    pair(hdc, out, |a| a.win_ext)
}

#[unsafe(no_mangle)]
pub extern "system" fn ScaleWindowExtEx(hdc: usize, mx: i32, dx: i32, my: i32, dy: i32, old: *mut (i32, i32)) -> i32 {
    scale_extents(hdc, [mx, dx, my, dy], old, |a| &mut a.win_ext)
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

/// Replaces each of the caller's `n` points.
///
/// # Safety
/// `pts` holds `n` POINTs.
unsafe fn each_point(pts: *mut (i32, i32), n: i32, f: impl Fn((i32, i32)) -> (i32, i32)) {
    for i in 0..n.max(0) as usize {
        // SAFETY: the caller's array.
        unsafe {
            let p = pts.add(i);
            p.write_unaligned(f(p.read_unaligned()));
        }
    }
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LPtoDP(hdc: usize, pts: *mut (i32, i32), n: i32) -> i32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        let map = dc.a.map();
        // SAFETY: as documented.
        unsafe { each_point(pts, n, |p| map.point(p)) };
        1
    })
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DPtoLP(hdc: usize, pts: *mut (i32, i32), n: i32) -> i32 {
    with(|g| {
        let Some(back) = g.dc(hdc).and_then(|dc| dc.a.map().inverse()) else { return 0 };
        // SAFETY: as documented.
        unsafe { each_point(pts, n, |p| back.back(p)) };
        1
    })
}

// ------------------------------------------------- world transforms ----

#[unsafe(no_mangle)]
pub extern "system" fn SetGraphicsMode(hdc: usize, mode: i32) -> i32 {
    if !matches!(mode, GM_COMPATIBLE | GM_ADVANCED) {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    attr(hdc, 0, |a| core::mem::replace(&mut a.graphics_mode, mode))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetGraphicsMode(hdc: usize) -> i32 {
    attr(hdc, 0, |a| a.graphics_mode)
}

/// The caller's XFORM.
///
/// # Safety
/// `x` is null or an XFORM.
unsafe fn read(x: *const [f32; 6]) -> Option<Xform> {
    // SAFETY: as documented.
    (!x.is_null()).then(|| Xform::from_floats(unsafe { x.read_unaligned() }))
}

/// Replaces the world transform by what `f` makes of it; 0 outside
/// GM_ADVANCED, and for a transform that cannot be undone.
fn change_world(hdc: usize, f: impl FnOnce(&Xform) -> Option<Xform>) -> i32 {
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else {
            sys::set_error(ERROR_INVALID_HANDLE);
            return 0;
        };
        if dc.a.graphics_mode != GM_ADVANCED {
            return 0;
        }
        match f(&dc.a.world) {
            Some(new) if new.determinant() != 0.0 => {
                dc.a.world = new;
                1
            }
            _ => 0,
        }
    })
}

/// # Safety
/// `x` is null or an XFORM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWorldTransform(hdc: usize, x: *const [f32; 6]) -> i32 {
    // SAFETY: as documented.
    let new = unsafe { read(x) };
    change_world(hdc, |_| new)
}

/// # Safety
/// `x` is null or an XFORM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ModifyWorldTransform(hdc: usize, x: *const [f32; 6], mode: u32) -> i32 {
    // SAFETY: as documented.
    let by = unsafe { read(x) };
    change_world(hdc, |world| match mode {
        1 => Some(Xform::IDENTITY), // MWT_IDENTITY
        2 => by.map(|b| b.then(world)), // MWT_LEFTMULTIPLY
        3 => by.map(|b| world.then(&b)), // MWT_RIGHTMULTIPLY
        4 => by, // MWT_SET
        _ => None,
    })
}

/// # Safety
/// `out` is null or an XFORM.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWorldTransform(hdc: usize, out: *mut [f32; 6]) -> i32 {
    if out.is_null() {
        return 0;
    }
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        // SAFETY: as documented.
        unsafe { out.write_unaligned(dc.a.world.floats()) };
        1
    })
}

/// # Safety
/// The pointers are null or XFORMs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CombineTransform(out: *mut [f32; 6], a: *const [f32; 6], b: *const [f32; 6]) -> i32 {
    // SAFETY: as documented.
    let (Some(a), Some(b)) = (unsafe { read(a) }, unsafe { read(b) }) else { return 0 };
    if out.is_null() {
        return 0;
    }
    // SAFETY: as documented.
    unsafe { out.write_unaligned(a.then(&b).floats()) };
    1
}
