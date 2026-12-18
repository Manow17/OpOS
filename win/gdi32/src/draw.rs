//! Drawing with pens and brushes: lines, polylines, Bézier curves,
//! rectangles, polygons, ellipses, rounded rectangles, regions, pixels.
//!
//! Which pixels a line, a polygon or a rectangle covers is measured
//! (`opos_gdi::raster`). Ellipses, rounded rectangles and Bézier curves
//! are made into lines in 1/16 pixel as Windows makes them
//! (`opos_gdi::curve`): the brush fills the polygon by the polygon rule,
//! the pen draws each line by the line rule, so cosmetic pens and the
//! NULL pen give Windows's pixels (and R2_XORPEN's: the fill and the
//! outline overlap, a pixel two lines draw changes twice). Pens wider than
//! one pixel are the outline of the widened path, filled once: a band of
//! the pen's width along each segment, and for round caps and joins
//! (CreatePen's) a disc of the pen's width at each point; this matches
//! Windows exactly for rectangles and straight lines (measured with width
//! 3), and is close for slanted ones and curves. Styled cosmetic pens
//! (dashes, dots) use 18/6 dashes and 3/3 dots, not measured. Shapes far
//! larger than the clip cost only what the clip shows.

use crate::dc::touched;
use crate::state::*;
use alloc::vec::Vec;
use opos_gdi::pixel::{self, Bits, Kind};
use opos_gdi::curve;
use opos_gdi::raster;
use opos_gdi::region::Op;
use opos_gdi::rop;
use opos_gdi::{Rect, Rgn};

const CLR_INVALID: u32 = 0xFFFF_FFFF;

/// The pixels a DC draws into.
pub struct Target<'a> {
    pub bits: Bits,
    /// Device (0, 0) in `bits`.
    pub ox: i32,
    pub oy: i32,
    pub pal: &'a [u32],
}

impl Target<'_> {
    pub fn px(&self, cr: u32) -> u32 {
        pixel::to_pixel(self.bits.kind, self.pal, rgb_of(cr))
    }

    pub fn color(&self, px: u32) -> u32 {
        pixel::to_color(self.bits.kind, self.pal, px)
    }
}

/// The drawing target of a DC: its window surface or selected bitmap
/// (None for the screen DC).
pub fn target<'a>(g: &'a Gdi, dc: &Dc) -> Option<Target<'a>> {
    if let Some(s) = dc.surface {
        return Some(Target { bits: s.bits, ox: s.org.0, oy: s.org.1, pal: &[] });
    }
    if dc.screen {
        return None;
    }
    let b = g.bitmap(dc.bitmap as usize)?;
    Some(Target { bits: b.bits, ox: 0, oy: 0, pal: &b.palette })
}

/// A repeating pattern of pixels (None: transparent).
pub struct Pat {
    pub w: i32,
    pub h: i32,
    pub px: Vec<Option<u32>>,
    pub org: (i32, i32),
}

/// What a brush or pen puts down.
pub enum Ink {
    None,
    Solid(u32),
    Pattern(Pat),
}

impl Ink {
    /// The pixel at device (x, y).
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> Option<u32> {
        match self {
            Ink::None => None,
            Ink::Solid(p) => Some(*p),
            Ink::Pattern(p) => {
                let u = (x - p.org.0).rem_euclid(p.w);
                let v = (y - p.org.1).rem_euclid(p.h);
                p.px[(v * p.w + u) as usize]
            }
        }
    }
}

/// HS_* hatches: for each style, the rows of an 8x8 cell (bit 7 = the
/// leftmost pixel). Not measured against Windows.
const HATCHES: [[u8; 8]; 6] = [
    [0, 0, 0, 0, 0, 0, 0, 0xFF],
    [1, 1, 1, 1, 1, 1, 1, 1],
    [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01],
    [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80],
    [1, 1, 1, 1, 1, 1, 1, 0xFF],
    [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
];

/// The ink of brush `h` in DC `dc` drawing into `t`. `opaque_hatch`: the
/// background of a hatch is drawn whatever the background mode (blits).
pub fn brush_ink(g: &Gdi, dc: &Dc, t: &Target, h: u32, opaque_hatch: bool) -> Ink {
    let Some(Obj::Brush(b)) = g.get(h as usize) else { return Ink::None };
    let org = dc.a.brush_org;
    match b.style {
        BS_SOLID => Ink::Solid(t.px(if h == stock(18) { dc.a.brush_color } else { b.color })),
        BS_HATCHED => {
            let fg = t.px(b.color);
            let bg = (opaque_hatch || dc.a.bk_mode != 1).then(|| t.px(dc.a.bk));
            let rows = HATCHES[b.hatch.min(5)];
            let mut px = Vec::with_capacity(64);
            for y in 0..8 {
                for x in 0..8 {
                    px.push(if rows[y] & (0x80 >> x) != 0 { Some(fg) } else { bg });
                }
            }
            Ink::Pattern(Pat { w: 8, h: 8, px, org })
        }
        BS_PATTERN | BS_DIBPATTERN | BS_DIBPATTERNPT => {
            let Some(p) = &b.pattern else { return Ink::None };
            let (text, bk) = (t.px(dc.a.text), t.px(dc.a.bk));
            let px = p
                .pixels
                .iter()
                .map(|&v| {
                    Some(if p.kind == Kind::Mono {
                        if v & 1 == 0 { text } else { bk }
                    } else {
                        t.px(pixel::to_color(p.kind, &p.palette, v))
                    })
                })
                .collect();
            Ink::Pattern(Pat { w: p.width.max(1), h: p.height.max(1), px, org })
        }
        _ => Ink::None,
    }
}

/// A pen as it draws.
pub struct PenInfo {
    pub null: bool,
    pub width: i32,
    pub style: u32,
    pub px: u32,
    pub round_caps: bool,
    pub square_caps: bool,
    pub round_joins: bool,
    pub inside_frame: bool,
}

pub fn pen_info(g: &Gdi, dc: &Dc, t: &Target) -> PenInfo {
    let p = match g.get(dc.pen as usize) {
        Some(Obj::Pen(p)) => *p,
        _ => Pen { style: PS_NULL, width: 1, color: 0, ext: false },
    };
    let color = if dc.pen == stock(19) { dc.a.pen_color } else { p.color };
    let style = p.style & PS_STYLE_MASK;
    let geometric = p.width > 1;
    PenInfo {
        null: style == PS_NULL,
        width: if geometric { p.width } else { 1 },
        style: if geometric && style != PS_INSIDEFRAME { PS_SOLID } else { style },
        px: t.px(color),
        round_caps: p.style & PS_ENDCAP_MASK == 0,
        square_caps: p.style & PS_ENDCAP_MASK == PS_ENDCAP_SQUARE,
        round_joins: p.style & PS_JOIN_MASK == 0,
        inside_frame: style == PS_INSIDEFRAME,
    }
}

/// Puts pixels into a target through a clip region and a binary raster
/// operation, keeping the bounds of what it touched.
pub struct Paint<'a> {
    pub t: Target<'a>,
    pub clip: &'a Rgn,
    single: Option<Rect>,
    pub rop2: u32,
    mask: u32,
    pub bounds: Rect,
}

impl<'a> Paint<'a> {
    pub fn new(t: Target<'a>, clip: &'a Rgn, rop2: u32) -> Paint<'a> {
        let single = (clip.count() == 1).then(|| clip.bounds());
        let mask = t.bits.mask();
        Paint { t, clip, single, rop2, mask, bounds: Rect::default() }
    }

    #[inline]
    pub fn inside(&self, x: i32, y: i32) -> bool {
        match self.single {
            Some(r) => r.contains(x, y),
            None => self.clip.contains(x, y),
        }
    }

    fn grow(&mut self, r: Rect) {
        self.bounds = if self.bounds.is_empty() { r } else { self.bounds.union(&r) };
    }

    /// One pixel at device (x, y), if inside the clip.
    #[inline]
    pub fn plot(&mut self, x: i32, y: i32, px: u32) {
        if self.rop2 == rop::R2_NOP as u32 || !self.inside(x, y) {
            return;
        }
        let (bx, by) = (x + self.t.ox, y + self.t.oy);
        // SAFETY: the clip lies inside the target (DCs keep their visible
        // region inside their bitmap or surface).
        unsafe {
            let d = self.t.bits.get(bx, by);
            self.t.bits.put(bx, by, rop::rop2(self.rop2, px, d) & self.mask);
        }
        self.grow(Rect::new(x, y, x + 1, y + 1));
    }

    /// Fills `area` (device coordinates) with `ink`, inside the clip.
    pub fn fill(&mut self, area: &Rgn, ink: &Ink) {
        if matches!(ink, Ink::None) || self.rop2 == rop::R2_NOP as u32 {
            return;
        }
        let a = match self.single {
            Some(r) => area.clip_rect(&r),
            None => Rgn::combine(area, self.clip, Op::And),
        };
        if a.is_empty() {
            return;
        }
        for r in a.rects() {
            for y in r.top..r.bottom {
                self.span(y, r.left, r.right, ink);
            }
        }
        self.grow(a.bounds());
    }

    /// Pixels [x0, x1) of row y, already clipped.
    fn span(&mut self, y: i32, x0: i32, x1: i32, ink: &Ink) {
        let (ox, oy) = (self.t.ox, self.t.oy);
        match ink {
            Ink::None => {}
            // SAFETY: inside the clip, so inside the target.
            Ink::Solid(px) => unsafe { self.t.bits.span(y + oy, x0 + ox, x1 + ox, self.rop2, *px) },
            Ink::Pattern(_) => {
                for x in x0..x1 {
                    if let Some(px) = ink.at(x, y) {
                        // SAFETY: as above.
                        unsafe {
                            let d = self.t.bits.get(x + ox, y + oy);
                            self.t.bits.put(x + ox, y + oy, rop::rop2(self.rop2, px, d) & self.mask);
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------- strokes ----

fn isqrt(v: i128) -> i128 {
    if v <= 0 {
        return 0;
    }
    let mut x = 1i128 << ((128 - v.leading_zeros()).div_ceil(2));
    loop {
        let y = (x + v / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// The pixels within half the pen's width of point (x, y) (a round cap or
/// join): squared distance below (w/2)^2.
fn disc(x: i32, y: i32, w: i32) -> Rgn {
    let r = w / 2 + 1;
    Rgn::from_rows(y - r, y + r + 1, |yy, spans| {
        let dy = i64::from(yy - y);
        // 4(dx^2 + dy^2) < w^2
        let room = i64::from(w) * i64::from(w) - 4 * dy * dy;
        if room <= 0 {
            return;
        }
        // largest dx with 4dx^2 < room
        let mut dx = (isqrt(i128::from(room)) / 2) as i64;
        while 4 * dx * dx >= room {
            dx -= 1;
        }
        while 4 * (dx + 1) * (dx + 1) < room {
            dx += 1;
        }
        spans.push((x - dx as i32, x + dx as i32 + 1));
    })
}

/// The band of width `w` along segment a-b (points in 1/16 pixel),
/// extended by `ext` sixteenths at both ends.
fn band(a: (i64, i64), b: (i64, i64), w: i32, ext: i64, clip: Option<Rect>) -> Rgn {
    // In 128 bits: the squares (and the products below) of a segment
    // across the whole of the coordinates do not fit in 64.
    let (dx, dy) = (i128::from(b.0) - i128::from(a.0), i128::from(b.1) - i128::from(a.1));
    let len16 = isqrt((dx * dx + dy * dy) * 256);
    if len16 == 0 {
        return Rgn::empty();
    }
    // Half the width across, in 1/16: 8w * (-dy, dx) / len (len = len16/16).
    let round = |v: i128| (if v >= 0 { (v + len16 / 2) / len16 } else { -((-v + len16 / 2) / len16) }) as i64;
    let (nx, ny) = (round(-dy * 128 * i128::from(w)), round(dx * 128 * i128::from(w)));
    let (ex, ey) = (round(dx * 16 * i128::from(ext)), round(dy * 16 * i128::from(ext)));
    let (ax, ay) = (a.0 - ex, a.1 - ey);
    let (bx, by) = (b.0 + ex, b.1 + ey);
    raster::polygons_in(&[[(ax + nx, ay + ny), (bx + nx, by + ny), (bx - nx, by - ny), (ax - nx, ay - ny)]], raster::FillMode::Winding, clip)
}

/// The pixel a point in 1/16 pixel is nearest to (halves down).
fn px_of(v: i64) -> i32 {
    (v - 8).div_euclid(16) as i32 + i32::from((v - 8).rem_euclid(16) != 0)
}

/// The pixels a wide pen covers along a path (device coordinates in 1/16
/// pixel), within `clip` when given.
pub fn wide_region(pts: &[(i64, i64)], closed: bool, pen: &PenInfo, clip: Option<Rect>) -> Rgn {
    let w = pen.width;
    let mut out = Rgn::empty();
    let n = pts.len();
    let segs = if closed { n } else { n.saturating_sub(1) };
    let ext = if pen.square_caps { i64::from(w) * 8 } else { 0 };
    for i in 0..segs {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let is_end = !closed && (i == 0 || i + 1 == segs);
        let e = if is_end { ext } else { 0 };
        out = Rgn::combine(&out, &band(a, b, w, e, clip), Op::Or);
    }
    for (i, &p16) in pts.iter().enumerate() {
        let p = (px_of(p16.0), px_of(p16.1));
        if let Some(c) = clip
            && (p.0 < c.left - w || p.0 >= c.right + w || p.1 < c.top - w || p.1 >= c.bottom + w)
        {
            continue;
        }
        let end = !closed && (i == 0 || i + 1 == n);
        let round = if end { pen.round_caps } else { pen.round_joins };
        if round || n == 1 {
            out = Rgn::combine(&out, &disc(p.0, p.1, w), Op::Or);
        } else if !end {
            // Miter and bevel joins: the corner filled up to the pen's
            // half-width square (an approximation).
            let h = w / 2;
            out = Rgn::combine(&out, &Rgn::rect(Rect::new(p.0 - h, p.1 - h, p.0 - h + w, p.1 - h + w)), Op::Or);
        }
    }
    out
}

/// Draws a path (device coordinates) with the pen.
pub fn stroke(p: &mut Paint, pts: &[(i32, i32)], closed: bool, pen: &PenInfo, bk: Option<u32>) {
    let v: Vec<(i64, i64)> = pts.iter().map(|&(x, y)| (i64::from(x) * 16, i64::from(y) * 16)).collect();
    stroke16(p, &v, closed, pen, bk);
}

/// Draws a path in 1/16 pixel (device coordinates) with the pen.
pub fn stroke16(p: &mut Paint, pts: &[(i64, i64)], closed: bool, pen: &PenInfo, bk: Option<u32>) {
    if pen.null || pts.len() < 2 {
        return;
    }
    let clip = p.clip.bounds();
    if pen.width > 1 {
        // Windows leaves out what is too long for its pens of one pixel;
        // its wide pens fail even shorter lines, not always alike (not
        // followed). Those lines are left out here too.
        if pts.windows(2).chain(closed.then_some([pts[pts.len() - 1], pts[0]].as_slice())).any(|s| too_long(s[0], s[1])) {
            return;
        }
        let r = wide_region(pts, closed, pen, Some(clip));
        p.fill(&r, &Ink::Solid(pen.px));
        return;
    }
    let dashes: &[u64] = match pen.style {
        1 => &[18, 6],
        2 => &[3, 3],
        3 => &[9, 6, 3, 6],
        4 => &[9, 3, 3, 3, 3, 3],
        8 => &[1, 1],
        _ => &[],
    };
    // Windows leaves out a line 2^27 pixels long or longer (measured).
    let segs: Vec<[(i64, i64); 2]> = (0..if closed { pts.len() } else { pts.len() - 1 })
        .map(|i| [pts[i], pts[(i + 1) % pts.len()]])
        .filter(|s| !too_long(s[0], s[1]))
        .collect();
    if dashes.is_empty() {
        for seg in &segs {
            raster::line16(seg[0], seg[1], Some(clip), |s| {
                if let raster::Step::Pixel(x, y) = s {
                    p.plot(x, y, pen.px)
                }
            });
        }
        return;
    }
    let period: u64 = dashes.iter().sum();
    let (mut k, mut left) = (0usize, dashes[0]);
    let mut each = |s: raster::Step| {
        let n = match s {
            raster::Step::Pixel(x, y) => {
                if k % 2 == 0 {
                    p.plot(x, y, pen.px);
                } else if let Some(b) = bk {
                    p.plot(x, y, b);
                }
                1
            }
            raster::Step::Skip(n) => n % period,
        };
        let mut n = n;
        while n > 0 {
            let t = n.min(left);
            left -= t;
            n -= t;
            if left == 0 {
                k = (k + 1) % dashes.len();
                left = dashes[k];
            }
        }
    };
    for seg in &segs {
        raster::line16(seg[0], seg[1], Some(clip), &mut each);
    }
}

/// 2^27 pixels in 1/16 pixel: Windows draws no line (and no polygon) that
/// long.
const TOO_LONG: i64 = 1 << 31;

/// Whether a segment (in 1/16 pixel) is 2^27 pixels long or longer
/// across or down.
fn too_long(a: (i64, i64), b: (i64, i64)) -> bool {
    (b.0 - a.0).abs() >= TOO_LONG || (b.1 - a.1).abs() >= TOO_LONG
}

// ------------------------------------------------------ the drawing ----

/// Runs a drawing operation on DC `hdc`: `f` gets the state, the DC and a
/// painter (None for a DC with nothing to draw on); the bounds it touched
/// become the DC's damage. `bad` if there is no such DC.
fn draw<R>(hdc: usize, bad: R, f: impl FnOnce(&Gdi, &Dc, Option<&mut Paint>) -> R) -> R {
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

fn to_dev(dc: &Dc, pts: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let (dx, dy) = dc.offset();
    pts.iter().map(|&(x, y)| (x + dx, y + dy)).collect()
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveToEx(hdc: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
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

#[unsafe(no_mangle)]
pub extern "system" fn LineTo(hdc: usize, x: i32, y: i32) -> i32 {
    let ok = draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            let pen = pen_info(g, dc, &p.t);
            let bk = bk_px(dc, &p.t);
            let pts = to_dev(dc, &[dc.a.pos, (x, y)]);
            stroke(p, &pts, false, &pen, bk);
        }
        1
    });
    if ok != 0 {
        set_pos(hdc, (x, y));
    }
    ok
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polyline(hdc: usize, pts: *const (i32, i32), n: i32) -> i32 {
    // SAFETY: as documented.
    let v = unsafe { points(pts, n) };
    if v.len() < 2 {
        return 0;
    }
    draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            let pen = pen_info(g, dc, &p.t);
            let bk = bk_px(dc, &p.t);
            stroke(p, &to_dev(dc, &v), false, &pen, bk);
        }
        1
    })
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolylineTo(hdc: usize, pts: *const (i32, i32), n: i32) -> i32 {
    // SAFETY: as documented.
    let v = unsafe { points(pts, n) };
    let Some(&last) = v.last() else { return 0 };
    let ok = draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            let pen = pen_info(g, dc, &p.t);
            let bk = bk_px(dc, &p.t);
            let mut all = alloc::vec![dc.a.pos];
            all.extend_from_slice(&v);
            stroke(p, &to_dev(dc, &all), false, &pen, bk);
        }
        1
    });
    if ok != 0 {
        set_pos(hdc, last);
    }
    ok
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
    draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            let pen = pen_info(g, dc, &p.t);
            let bk = bk_px(dc, &p.t);
            let mut at = 0;
            for &c in counts {
                let c = c as usize;
                stroke(p, &to_dev(dc, &all[at..at + c]), false, &pen, bk);
                at += c;
            }
        }
        1
    })
}

/// A shape: its fill region and outline path, device coordinates.
fn shape(hdc: usize, f: impl FnOnce(&Dc, &PenInfo) -> (Rgn, Vec<Vec<(i32, i32)>>, Option<Rgn>)) -> i32 {
    draw(hdc, 0, |g, dc, p| {
        let Some(p) = p else { return 1 };
        let pen = pen_info(g, dc, &p.t);
        let (fill, paths, outline) = f(dc, &pen);
        let brush = brush_ink(g, dc, &p.t, dc.brush, false);
        p.fill(&fill, &brush);
        if !pen.null {
            match outline {
                Some(o) => p.fill(&o, &Ink::Solid(pen.px)),
                None => {
                    let bk = bk_px(dc, &p.t);
                    for path in &paths {
                        stroke(p, path, true, &pen, bk);
                    }
                }
            }
        }
        1
    })
}

/// The device rectangle of logical corners, made ordered; PS_INSIDEFRAME
/// pens wider than a pixel shrink it so the pen lies inside.
fn figure_rect(dc: &Dc, pen: &PenInfo, l: i32, t: i32, r: i32, b: i32) -> Rect {
    let (dx, dy) = dc.offset();
    let mut rc = Rect::new(l + dx, t + dy, r + dx, b + dy).ordered();
    if pen.inside_frame && pen.width > 1 && !pen.null {
        let h = pen.width / 2;
        rc = Rect::new(rc.left + h, rc.top + h, rc.right - h, rc.bottom - h);
    }
    rc
}

#[unsafe(no_mangle)]
pub extern "system" fn Rectangle(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    shape(hdc, |dc, pen| {
        let rc = figure_rect(dc, pen, l, t, r, b);
        // The brush fills inside the pen (measured with R2_XORPEN: every
        // pixel changes once); without a pen, [l, r - 1) x [t, b - 1).
        let inner = if pen.null {
            Rect::new(rc.left, rc.top, rc.right - 1, rc.bottom - 1)
        } else {
            Rect::new(rc.left + 1, rc.top + 1, rc.right - 1, rc.bottom - 1)
        };
        let fill = if inner.is_empty() { Rgn::empty() } else { Rgn::rect(inner) };
        let path = alloc::vec![(rc.left, rc.top), (rc.right - 1, rc.top), (rc.right - 1, rc.bottom - 1), (rc.left, rc.bottom - 1)];
        (fill, alloc::vec![path], None)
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
    shape(hdc, |dc, _pen| {
        let dev = to_dev(dc, &all);
        let mut lists = Vec::new();
        let mut at = 0usize;
        for &c in counts {
            lists.push(dev[at..at + c as usize].to_vec());
            at += c as usize;
        }
        let l16: Vec<Vec<(i64, i64)>> = lists.iter().map(|l| l.iter().map(|&(x, y)| (i64::from(x) * 16, i64::from(y) * 16)).collect()).collect();
        let fill = raster::polygons_in(&l16, crate::obj::mode_of(dc.a.fill), Some(dc.eff.bounds()));
        (fill, lists, None)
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

/// Draws an ellipse or rounded rectangle made into lines by `make` (in
/// 1/16 pixel; given whether a pen is selected, as Windows's box depends
/// on it): the brush fills the polygon, then the pen draws its lines.
fn curved(hdc: usize, make: impl Fn(&Dc, &PenInfo) -> Option<Vec<(i64, i64)>>) -> i32 {
    draw(hdc, 0, |g, dc, p| {
        let Some(p) = p else { return 1 };
        let pen = pen_info(g, dc, &p.t);
        let Some(pts) = make(dc, &pen) else { return 1 };
        // Measured: a figure 2^27 pixels wide or tall is not drawn (and
        // the call succeeds).
        let span = |f: fn(&(i64, i64)) -> i64| pts.iter().map(f).max().unwrap_or(0) - pts.iter().map(f).min().unwrap_or(0);
        if span(|p| p.0) >= TOO_LONG || span(|p| p.1) >= TOO_LONG {
            return 1;
        }
        let brush = brush_ink(g, dc, &p.t, dc.brush, false);
        if !matches!(brush, Ink::None) {
            let fill = raster::polygons_in(&[&pts[..]], raster::FillMode::Winding, Some(dc.eff.bounds()));
            p.fill(&fill, &brush);
        }
        let bk = bk_px(dc, &p.t);
        stroke16(p, &pts, true, &pen, bk);
        1
    })
}

/// The device corners of a figure (logical corners moved by the DC's
/// origins); PS_INSIDEFRAME pens wider than a pixel shrink it so the pen
/// lies inside.
fn figure_corners(dc: &Dc, pen: &PenInfo, l: i32, t: i32, r: i32, b: i32) -> (i32, i32, i32, i32) {
    let rc = figure_rect(dc, pen, l, t, r, b);
    (rc.left, rc.top, rc.right, rc.bottom)
}

#[unsafe(no_mangle)]
pub extern "system" fn Ellipse(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    curved(hdc, |dc, pen| {
        let (l, t, r, b) = figure_corners(dc, pen, l, t, r, b);
        curve::ellipse_lines(l, t, r, b, !pen.null)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn RoundRect(hdc: usize, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32 {
    curved(hdc, |dc, pen| {
        let (l, t, r, b) = figure_corners(dc, pen, l, t, r, b);
        curve::round_rect(l, t, r, b, w, h, !pen.null)
    })
}

/// Bézier curves through `pts` (device coordinates; the first point, then
/// three for each curve) made into lines, in 1/16 pixel.
fn bezier_lines(pts: &[(i32, i32)]) -> Vec<(i64, i64)> {
    let s = |p: (i32, i32)| (i64::from(p.0) * 16, i64::from(p.1) * 16);
    let mut out = alloc::vec![s(pts[0])];
    for c in pts[1..].chunks_exact(3) {
        let last = *out.last().unwrap_or(&s(pts[0]));
        curve::flatten([last, s(c[0]), s(c[1]), s(c[2])], &mut out);
    }
    out
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyBezier(hdc: usize, pts: *const (i32, i32), n: u32) -> i32 {
    if n < 4 || n % 3 != 1 || i32::try_from(n).is_err() || pts.is_null() {
        return 0;
    }
    // SAFETY: as documented.
    let v = unsafe { points(pts, n as i32) };
    draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            let pen = pen_info(g, dc, &p.t);
            let bk = bk_px(dc, &p.t);
            stroke16(p, &bezier_lines(&to_dev(dc, &v)), false, &pen, bk);
        }
        1
    })
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyBezierTo(hdc: usize, pts: *const (i32, i32), n: u32) -> i32 {
    if n < 3 || n % 3 != 0 || i32::try_from(n).is_err() || pts.is_null() {
        return 0;
    }
    // SAFETY: as documented.
    let v = unsafe { points(pts, n as i32) };
    let last = v[v.len() - 1];
    let ok = draw(hdc, 0, |g, dc, p| {
        if let Some(p) = p {
            let pen = pen_info(g, dc, &p.t);
            let bk = bk_px(dc, &p.t);
            let mut all = alloc::vec![dc.a.pos];
            all.extend_from_slice(&v);
            stroke16(p, &bezier_lines(&to_dev(dc, &all)), false, &pen, bk);
        }
        1
    });
    if ok != 0 {
        set_pos(hdc, last);
    }
    ok
}

// ---------------------------------------------------------- regions ----

fn region_dev(g: &Gdi, dc: &Dc, rgn: usize) -> Option<Rgn> {
    let mut r = g.region(rgn)?.clone();
    let (dx, dy) = dc.offset();
    r.offset(dx, dy);
    Some(r)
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
            p.fill(&edge_of(&r, w.max(1), h.max(1)), &ink);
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
