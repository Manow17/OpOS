//! Drawing with pens and brushes: lines, polylines, Bézier curves,
//! rectangles, polygons, regions, pixels.
//!
//! Which pixels a line, a polygon or a rectangle covers is measured
//! (`opos_gdi::raster`). Curves are made into lines in 1/16 pixel as Windows
//! makes them (`opos_gdi::curve`): the brush fills the polygon by the polygon
//! rule, the pen draws each line by the line rule, so cosmetic pens and the
//! NULL pen give Windows's pixels (and R2_XORPEN's: the fill and the outline
//! overlap). While a path is recorded ([`crate::path`]) lines and figures go
//! there instead. Shapes far larger than the clip cost only what the clip
//! shows.

use crate::coords::GM_ADVANCED;
use crate::curved::figure_box;
use crate::dc::{dev_region, touched};
use crate::paint::{Ink, Paint, Target, brush_ink, target};
use crate::path::{self, BEZIER, Fine, LINE, Path};
use crate::state::*;
use crate::stroke::{PenInfo, TOO_LONG, pen_info, pen_shape, stroke};
use crate::xform::round;
use alloc::vec::Vec;
use opos_gdi::raster::{self, FillMode};
use opos_gdi::region::Op;
use opos_gdi::rop;
use opos_gdi::{Rect, Rgn};

const CLR_INVALID: u32 = 0xFFFF_FFFF;

/// Runs a drawing operation on DC `hdc`: `f` gets the state, the DC and a
/// painter (None for a DC with nothing to draw on); the bounds it touched
/// become the DC's damage. `bad` if there is no such DC.
pub fn draw<R>(hdc: usize, bad: R, f: impl FnOnce(&Gdi, &Dc, Option<&mut Paint>) -> R) -> R {
    with(|g| {
        let (r, bounds) = {
            let gi: &Gdi = g;
            let Some(dc) = gi.dc(hdc) else {
                crate::sys::set_error(crate::sys::ERROR_INVALID_HANDLE);
                return bad;
            };
            match target(gi, dc) {
                Some(t) => {
                    let mut p = Paint::new(t, &dc.eff, dc.a.rop2 as u32);
                    let r = f(gi, dc, Some(&mut p));
                    (r, p.bounds)
                }
                None => (f(gi, dc, None), Rect::default()),
            }
        };
        touched(g, hdc, bounds);
        r
    })
}

fn set_pos(hdc: usize, pos: (i32, i32)) {
    with(|g| {
        if let Some(dc) = g.dc_mut(hdc) {
            dc.a.pos = pos;
        }
    });
}

fn bk_px(dc: &Dc, t: &Target) -> Option<u32> {
    (dc.a.bk_mode != 1).then(|| t.px(dc.a.bk))
}

/// Fills `path` in mode `fill`, if any, and draws its lines with the pen.
pub fn paint_path(g: &Gdi, dc: &Dc, p: &mut Paint, path: &Path, fill: Option<FillMode>, outline: bool) {
    let trails = path.trails();
    if let Some(mode) = fill {
        let brush = brush_ink(g, dc, &p.t, dc.brush, false);
        if !matches!(brush, Ink::None) {
            p.fill(&path::fill_region(&trails, mode, Some(dc.eff.bounds())), &brush);
        }
    }
    if outline {
        let pen = pen_info(g, dc, &p.t);
        let bk = bk_px(dc, &p.t);
        for t in &trails {
            stroke(p, &t.points, t.closed, &pen, bk);
        }
    }
}

/// Points as logical POINTs from the caller.
///
/// # Safety
/// `pts` holds `n` POINTs.
unsafe fn points(pts: *const (i32, i32), n: i32) -> Vec<(i32, i32)> {
    if pts.is_null() || n <= 0 {
        return Vec::new();
    }
    // SAFETY: as documented.
    unsafe { core::slice::from_raw_parts(pts, n as usize) }.to_vec()
}

/// Logical points in 1/16 pixel.
fn to_dev(dc: &Dc, pts: &[(i32, i32)]) -> Vec<Fine> {
    let map = dc.a.map();
    pts.iter().map(|&p| map.fine(p)).collect()
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveToEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
    path::record(hdc, |_, _, r| r.stop());
    with(|g| {
        let Some(dc) = g.dc_mut(hdc) else { return 0 };
        if !old.is_null() {
            // SAFETY: the caller's POINT.
            unsafe { old.write_unaligned(dc.a.pos) };
        }
        dc.a.pos = (x, y);
        1
    })
}

/// Lines (or Bézier curves) through logical `pts`; `on`: from the current
/// position, which moves to the last one.
fn trail(hdc: usize, pts: &[(i32, i32)], kind: u8, on: bool) -> i32 {
    let recorded = path::record(hdc, |_, dc, r| {
        let dev = to_dev(dc, pts);
        if on {
            r.go_on(dc.a.map().fine(dc.a.pos), &dev, kind);
        } else {
            r.add(&Path::along(&dev, kind));
        }
    });
    let ok = recorded
        || draw(hdc, false, |g, dc, p| {
            let Some(p) = p else { return true };
            let mut dev = to_dev(dc, pts);
            if on {
                dev.insert(0, dc.a.map().fine(dc.a.pos));
            }
            paint_path(g, dc, p, &Path::along(&dev, kind), None, true);
            true
        });
    if ok && on {
        if let Some(&last) = pts.last() {
            set_pos(hdc, last);
        }
    }
    i32::from(ok)
}

#[unsafe(no_mangle)]
pub extern "system" fn LineTo(hdc: usize, x: i32, y: i32) -> i32 {
    trail(hdc, &[(x, y)], LINE, true)
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polyline(hdc: usize, pts: *const (i32, i32), n: i32) -> i32 {
    // SAFETY: as documented.
    let v = unsafe { points(pts, n) };
    if v.len() < 2 { 0 } else { trail(hdc, &v, LINE, false) }
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolylineTo(hdc: usize, pts: *const (i32, i32), n: i32) -> i32 {
    // SAFETY: as documented.
    let v = unsafe { points(pts, n) };
    if v.is_empty() { 0 } else { trail(hdc, &v, LINE, true) }
}

/// # Safety
/// `pts` holds the sum of `counts` POINTs; `counts` holds `n` DWORDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyPolyline(hdc: usize, pts: *const (i32, i32), counts: *const u32, n: u32) -> i32 {
    if counts.is_null() {
        return 0;
    }
    // SAFETY: the caller's arrays.
    let counts = unsafe { core::slice::from_raw_parts(counts, n as usize) };
    let total: usize = counts.iter().map(|&c| c as usize).sum();
    // SAFETY: as above.
    let all = unsafe { points(pts, total as i32) };
    let mut at = 0;
    counts.iter().fold(1, |ok, &c| {
        let one = &all[at..at + c as usize];
        at += c as usize;
        ok & trail(hdc, one, LINE, false)
    })
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyBezier(hdc: usize, pts: *const (i32, i32), n: u32) -> i32 {
    if n < 4 || n % 3 != 1 || i32::try_from(n).is_err() || pts.is_null() {
        return 0;
    }
    // SAFETY: as documented.
    trail(hdc, &unsafe { points(pts, n as i32) }, BEZIER, false)
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyBezierTo(hdc: usize, pts: *const (i32, i32), n: u32) -> i32 {
    if n < 3 || n % 3 != 0 || i32::try_from(n).is_err() || pts.is_null() {
        return 0;
    }
    // SAFETY: as documented.
    trail(hdc, &unsafe { points(pts, n as i32) }, BEZIER, true)
}

/// A shape: its fill region and its outlines (closed paths, in 1/16 pixel).
fn shape(hdc: usize, f: impl FnOnce(&Dc, &PenInfo) -> (Rgn, Vec<Vec<Fine>>)) -> i32 {
    draw(hdc, 0, |g, dc, p| {
        let Some(p) = p else { return 1 };
        let pen = pen_info(g, dc, &p.t);
        let (fill, paths) = f(dc, &pen);
        let brush = brush_ink(g, dc, &p.t, dc.brush, false);
        p.fill(&fill, &brush);
        let bk = bk_px(dc, &p.t);
        for path in &paths {
            stroke(p, path, true, &pen, bk);
        }
        1
    })
}

/// The device rectangle of logical corners, made ordered; PS_INSIDEFRAME
/// pens wider than a pixel shrink it so the pen lies inside. GM_ADVANCED
/// figures reach one pixel further right and down (measured).
pub fn figure_rect(dc: &Dc, pen: &PenInfo, corners: &Rect) -> Rect {
    let mut rc = dc.a.map().rect(corners);
    if dc.a.graphics_mode == GM_ADVANCED {
        rc = Rect::new(rc.left, rc.top, rc.right.saturating_add(1), rc.bottom.saturating_add(1));
    }
    if pen.inside_frame && pen.width > 1 && !pen.null {
        let h = pen.width / 2;
        rc = Rect::new(rc.left + h, rc.top + h, rc.right - h, rc.bottom - h);
    }
    rc
}

#[unsafe(no_mangle)]
pub extern "system" fn Rectangle(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    let recorded = path::record(hdc, |g, dc, rec| {
        if let Some((bx, map)) = figure_box(dc, &pen_shape(g, dc), &Rect::new(l, t, r, b), true) {
            let mut figure = Path::default();
            figure.polygon(&[(bx.2, bx.1), (bx.0, bx.1), (bx.0, bx.3), (bx.2, bx.3)]);
            rec.add(&figure.map(map));
        }
    });
    if recorded {
        return 1;
    }
    shape(hdc, |dc, pen| {
        let map = dc.a.map();
        if !map.upright() {
            let path = map.corners(&Rect::new(l, t, r, b)).to_vec();
            return (raster::polygons_in(&[&path], FillMode::Winding, Some(dc.eff.bounds())), alloc::vec![path]);
        }
        let rc = figure_rect(dc, pen, &Rect::new(l, t, r, b));
        // The brush fills inside the pen (measured with R2_XORPEN: every
        // pixel changes once); without a pen, [l, r - 1) x [t, b - 1).
        let inner = if pen.null {
            Rect::new(rc.left, rc.top, rc.right - 1, rc.bottom - 1)
        } else {
            Rect::new(rc.left + 1, rc.top + 1, rc.right - 1, rc.bottom - 1)
        };
        let fill = if inner.is_empty() { Rgn::empty() } else { Rgn::rect(inner) };
        let path = [(rc.left, rc.top), (rc.right - 1, rc.top), (rc.right - 1, rc.bottom - 1), (rc.left, rc.bottom - 1)];
        (fill, alloc::vec![path.map(|(x, y)| (i64::from(x) * 16, i64::from(y) * 16)).to_vec()])
    })
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polygon(hdc: usize, pts: *const (i32, i32), n: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { PolyPolygon(hdc, pts, &n, 1) }
}

/// # Safety
/// `pts` holds the sum of `counts` POINTs; `counts` holds `n` INTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyPolygon(hdc: usize, pts: *const (i32, i32), counts: *const i32, n: i32) -> i32 {
    if counts.is_null() || n <= 0 {
        return 0;
    }
    // SAFETY: the caller's arrays.
    let counts = unsafe { core::slice::from_raw_parts(counts, n as usize) };
    let total: i32 = counts.iter().map(|&c| c.max(0)).sum();
    // SAFETY: as above.
    let all = unsafe { points(pts, total) };
    if counts.iter().any(|&c| c < 2) {
        return 0;
    }
    // Windows refuses a polygon 2^27 pixels wide or tall (measured).
    let span = |f: fn(&(i32, i32)) -> i32| {
        let (lo, hi) = all.iter().map(f).fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        i64::from(hi) - i64::from(lo)
    };
    if span(|p| p.0) * 16 >= TOO_LONG || span(|p| p.1) * 16 >= TOO_LONG {
        return 0;
    }
    let recorded = path::record(hdc, |_, dc, r| {
        let dev = to_dev(dc, &all);
        let mut figures = Path::default();
        let mut at = 0usize;
        for &c in counts {
            figures.polygon(&dev[at..at + c as usize]);
            at += c as usize;
        }
        r.add(&figures);
    });
    if recorded {
        return 1;
    }
    shape(hdc, |dc, _pen| {
        let dev = to_dev(dc, &all);
        let mut lists = Vec::new();
        let mut at = 0usize;
        for &c in counts {
            lists.push(dev[at..at + c as usize].to_vec());
            at += c as usize;
        }
        let fill = raster::polygons_in(&lists, crate::obj::mode_of(dc.a.fill), Some(dc.eff.bounds()));
        (fill, lists)
    })
}

/// The pixels of `r` with a 4-neighbour outside `r` (an outline `w` x `h`
/// thick).
fn edge_of(r: &Rgn, w: i32, h: i32) -> Rgn {
    let mut inner = r.clone();
    for (dx, dy) in [(w, 0), (-w, 0), (0, h), (0, -h)] {
        let mut s = r.clone();
        s.offset(dx, dy);
        inner = Rgn::combine(&inner, &s, Op::And);
    }
    Rgn::combine(r, &inner, Op::Diff)
}

// ---------------------------------------------------------- regions ----

/// A region given in logical units, in pixels.
fn region_dev(g: &Gdi, dc: &Dc, rgn: usize) -> Option<Rgn> {
    let r = g.region(rgn)?;
    if let Some((dx, dy)) = dc.a.map().offset() {
        let mut r = r.clone();
        r.offset(dx, dy);
        return Some(r);
    }
    Some(r.rects().fold(Rgn::empty(), |all, r| Rgn::combine(&all, &dev_region(dc, &r), Op::Or)))
}

fn fill_region(hdc: usize, rgn: usize, brush: Option<usize>, rop2: Option<u32>) -> i32 {
    draw(hdc, 0, |g, dc, p| {
        let Some(r) = region_dev(g, dc, rgn) else { return 0 };
        let Some(p) = p else { return 1 };
        let ink = match brush {
            Some(b) => brush_ink(g, dc, &p.t, b as u32, false),
            None => brush_ink(g, dc, &p.t, dc.brush, false),
        };
        if let Some(op) = rop2 {
            p.rop2 = op;
        }
        p.fill(&r, &ink);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn FillRgn(hdc: usize, rgn: usize, brush: usize) -> i32 {
    fill_region(hdc, rgn, Some(brush), Some(rop::R2_COPYPEN))
}

#[unsafe(no_mangle)]
pub extern "system" fn PaintRgn(hdc: usize, rgn: usize) -> i32 {
    fill_region(hdc, rgn, None, None)
}

#[unsafe(no_mangle)]
pub extern "system" fn InvertRgn(hdc: usize, rgn: usize) -> i32 {
    draw(hdc, 0, |g, dc, p| {
        let Some(r) = region_dev(g, dc, rgn) else { return 0 };
        if let Some(p) = p {
            p.rop2 = rop::R2_NOT;
            p.fill(&r, &Ink::Solid(0));
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn FrameRgn(hdc: usize, rgn: usize, brush: usize, w: i32, h: i32) -> i32 {
    draw(hdc, 0, |g, dc, p| {
        let Some(r) = region_dev(g, dc, rgn) else { return 0 };
        if let Some(p) = p {
            let ink = brush_ink(g, dc, &p.t, brush as u32, false);
            p.rop2 = rop::R2_COPYPEN;
            let (sx, sy) = dc.a.map().scale();
            let thick = |v: i32, s: f64| round(f64::from(v) * s).max(1);
            p.fill(&edge_of(&r, thick(w, sx), thick(h, sy)), &ink);
        }
        1
    })
}

// ----------------------------------------------------------- pixels ----

#[unsafe(no_mangle)]
pub extern "system" fn SetPixel(hdc: usize, x: i32, y: i32, color: u32) -> u32 {
    draw(hdc, CLR_INVALID, |_g, dc, p| {
        let Some(p) = p else { return CLR_INVALID };
        let (x, y) = dc.to_dev(x, y);
        if !p.inside(x, y) {
            return CLR_INVALID;
        }
        let px = p.t.px(color);
        p.rop2 = rop::R2_COPYPEN;
        p.plot(x, y, px);
        p.t.color(px)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPixelV(hdc: usize, x: i32, y: i32, color: u32) -> i32 {
    i32::from(SetPixel(hdc, x, y, color) != CLR_INVALID)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPixel(hdc: usize, x: i32, y: i32) -> u32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return CLR_INVALID };
        let Some(t) = target(g, dc) else { return CLR_INVALID };
        let (x, y) = dc.to_dev(x, y);
        if !dc.eff.contains(x, y) {
            return CLR_INVALID;
        }
        // SAFETY: inside the visible region, so inside the target.
        let px = unsafe { t.bits.get(x + t.ox, y + t.oy) };
        t.color(px)
    })
}
