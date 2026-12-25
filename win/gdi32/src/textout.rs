//! Drawing strings: TextOut, ExtTextOut.
//!
//! The placement rules are Windows's, measured with OpOS's own fonts loaded
//! there privately: the text's cell is its advances wide and the font's
//! height tall; TA_CENTER puts ceil(width / 2) left of the reference
//! point; the background fills the cell (opaque mode) and ETO_OPAQUE's
//! rectangle (in either mode); ETO_CLIPPED clips the cell and the glyphs,
//! not ETO_OPAQUE's rectangle; TA_UPDATECP moves the current position to
//! the far end (TA_LEFT), the near end (TA_RIGHT) or not at all
//! (TA_CENTER); underlines and strikeouts span the cell at the positions the
//! font gives. Glyphs are blended into the target by their coverage
//! (fully on or off for NONANTIALIASED_QUALITY and palette targets).
//!
//! All of that happens in pixels: under a transform the font is realized at
//! the size it is shown with, advances from lpDx are scaled and their sums
//! rounded. A map mode that mirrors only moves the text; a world transform
//! (and GM_ADVANCED) mirrors and turns the glyphs too. Turned glyphs are
//! the upright ones resampled, where Windows draws the turned outline.
//!
//! While a path is recorded nothing is drawn: the cell (opaque mode), each
//! glyph's unhinted outline and the underline go into the path. A synthetic
//! bold is not made bolder there.

use crate::coords::GM_ADVANCED;
use crate::dc::{dev_region, touched};
use crate::paint::{Ink, Paint, Target};
use crate::font::{Fonts, Real};
use crate::path::{self, BEZIER, Fine, LINE, Path};
use crate::state::*;
use crate::sys::{self, ERROR_INVALID_PARAMETER, set_error};
use crate::text::{advances, bytes, realized, units};
use crate::xform::{Xform, floor, round};
use alloc::rc::Rc;
use alloc::vec::Vec;
use opos_font::{Bitmap, Outline};
use opos_gdi::pixel::Kind;
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn, raster};

const ETO_OPAQUE: u32 = 2;
const ETO_CLIPPED: u32 = 4;
const ETO_GLYPH_INDEX: u32 = 0x10;
const ETO_PDY: u32 = 0x2000;
const TA_UPDATECP: u32 = 1;
const TA_RIGHT: u32 = 2;
const TA_CENTER: u32 = 6;
const TA_BOTTOM: u32 = 8;
const TA_BASELINE: u32 = 24;
const OPAQUE: i32 = 2;
const R2_COPYPEN: u32 = 13;

/// How glyphs are put down.
struct Shade {
    rgb: (u32, u32, u32),
    px: u32,
    /// Fully on or off.
    solid: bool,
    /// Into 32-bit pixels.
    direct: bool,
}

impl Shade {
    fn new(t: &Target, cr: u32, bilevel: bool) -> Shade {
        let solid = bilevel || matches!(t.bits.kind, Kind::Mono | Kind::Index);
        Shade { rgb: opos_gdi::pixel::rgb(cr), px: t.px(cr), solid, direct: t.bits.kind == Kind::Rgb32 }
    }

    /// Covers `c` / 255 of the pixel at device (x, y).
    ///
    /// # Safety
    /// The pixel is inside the target.
    #[inline]
    unsafe fn put(&self, t: &Target, x: i32, y: i32, c: u32) {
        let (x, y) = (x + t.ox, y + t.oy);
        if self.solid || c == 255 {
            if c >= 128 {
                // SAFETY: as documented.
                unsafe { t.bits.put(x, y, self.px) };
            }
            return;
        }
        let mix = |t: u32, d: u32| (d * (255 - c) + t * c + 127) / 255;
        let (r, g, b) = self.rgb;
        // SAFETY: as documented.
        unsafe {
            let d = t.bits.get(x, y);
            let v = if self.direct {
                mix(r, (d >> 16) & 0xFF) << 16 | mix(g, (d >> 8) & 0xFF) << 8 | mix(b, d & 0xFF)
            } else {
                let d = t.color(d);
                t.px(mix(r, d & 0xFF) | mix(g, (d >> 8) & 0xFF) << 8 | mix(b, (d >> 16) & 0xFF) << 16)
            };
            t.bits.put(x, y, v);
        }
    }
}

/// Where a line of text lies: its own coordinates are pixels from the
/// reference point, along the line and down.
enum Line {
    /// Upright, the reference point at this pixel.
    At(i32, i32),
    /// Mirrored or turned: the way to device coordinates and back.
    Turned(Xform, Xform),
}

impl Line {
    fn of(dc: &Dc, reference: (i32, i32)) -> Line {
        let map = dc.a.map();
        let (x, y) = map.point(reference);
        let whole = dc.a.graphics_mode == GM_ADVANCED || dc.a.world != Xform::IDENTITY;
        if map.upright() && (!whole || (map.m11 > 0.0 && map.m22 > 0.0)) {
            return Line::At(x, y);
        }
        let (sx, sy) = map.scale();
        let line = Xform { m11: map.m11 / sx, m12: map.m12 / sx, m21: map.m21 / sy, m22: map.m22 / sy, dx: f64::from(x), dy: f64::from(y) };
        match line.inverse() {
            Some(back) => Line::Turned(line, back),
            None => Line::At(x, y),
        }
    }

    /// A point, in 1/16 pixel (rounded left and down, as Windows does).
    fn fine(&self, x: f64, y: f64) -> Fine {
        match self {
            Line::At(ox, oy) => (16 * i64::from(*ox) + floor(x * 16.0), 16 * i64::from(*oy) - floor(-y * 16.0)),
            Line::Turned(line, _) => {
                let (x, y) = line.apply(x, y);
                (floor(x * 16.0 + 0.5), floor(y * 16.0 + 0.5))
            }
        }
    }

    /// The pixels of a rectangle, as far as `clip` goes.
    fn area(&self, r: Rect, clip: &Rgn) -> Rgn {
        match self {
            Line::At(x, y) => Rgn::rect(r.offset(*x, *y)),
            Line::Turned(line, _) => raster::polygons_in(&[line.corners(&r)], raster::FillMode::Winding, Some(clip.bounds())),
        }
    }

    /// Draws glyph image `b` with its corner at (x, y).
    fn glyph(&self, p: &mut Paint, x: i32, y: i32, b: &Bitmap, shade: &Shade) {
        let (w, h) = (b.width as i32, b.height as i32);
        if w == 0 || h == 0 {
            return;
        }
        match self {
            Line::At(ox, oy) => {
                let (gx, gy) = (ox + x, oy + y);
                let area = Rect::new(gx, gy, gx + w, gy + h).intersect(&p.clip.bounds());
                for y in area.top..area.bottom {
                    let row = &b.data[((y - gy) * w) as usize..];
                    for x in area.left..area.right {
                        let c = u32::from(row[(x - gx) as usize]);
                        if c != 0 && p.inside(x, y) {
                            // SAFETY: inside the clip, so inside the target.
                            unsafe { shade.put(&p.t, x, y, c) };
                        }
                    }
                }
                if !area.is_empty() {
                    p.grow(area);
                }
            }
            Line::Turned(_, back) => {
                let area = Rgn::combine(&self.area(Rect::new(x - 1, y - 1, x + w + 1, y + h + 1), p.clip), p.clip, Op::And);
                for r in area.rects() {
                    for py in r.top..r.bottom {
                        for px in r.left..r.right {
                            let (u, v) = back.apply(f64::from(px) + 0.5, f64::from(py) + 0.5);
                            let c = coverage(b, u - f64::from(x) - 0.5, v - f64::from(y) - 0.5);
                            if c != 0 {
                                // SAFETY: inside the clip, so inside the target.
                                unsafe { shade.put(&p.t, px, py, c) };
                            }
                        }
                    }
                }
                if !area.is_empty() {
                    p.grow(area.bounds());
                }
            }
        }
    }
}

/// The coverage at (u, v) between the pixel centres of a glyph image.
fn coverage(b: &Bitmap, u: f64, v: f64) -> u32 {
    let (x, y) = (floor(u), floor(v));
    let (fx, fy) = (u - x as f64, v - y as f64);
    let at = |x: i64, y: i64| {
        let inside = (0..i64::from(b.width)).contains(&x) && (0..i64::from(b.height)).contains(&y);
        if inside { f64::from(b.data[y as usize * b.width as usize + x as usize]) } else { 0.0 }
    };
    let row = |y: i64| at(x, y) * (1.0 - fx) + at(x + 1, y) * fx;
    round(row(y) * (1.0 - fy) + row(y + 1) * fy).clamp(0, 255) as u32
}

/// Where each character starts, in pixels from the first (along the line
/// and up), and where the next one would.
fn pen_positions(steps: impl Iterator<Item = (f64, f64)>) -> Vec<(i32, i32)> {
    let mut at = (0.0, 0.0);
    let mut out = alloc::vec![(0, 0)];
    for (x, y) in steps {
        at = (at.0 + x, at.1 + y);
        out.push((round(at.0), round(at.1)));
    }
    out
}

/// Adds a rectangle on the line to a path.
fn outline_cell(out: &mut Path, line: &Line, r: Rect) {
    out.polygon(&[(r.left, r.top), (r.right, r.top), (r.right, r.bottom), (r.left, r.bottom)].map(|(x, y)| line.fine(f64::from(x), f64::from(y))));
}

/// Adds a glyph's outline to a path, its origin at (x, y) on the line.
fn outline_glyph(out: &mut Path, line: &Line, f: &Fonts, r: &Real, gid: u16, (x, y): (i32, i32)) {
    let (sx, sy) = (r.sx as f64 / 65536.0, r.sy as f64 / 65536.0);
    // Font units to 1/64 pixel, as outlines are scaled.
    let scaled = |v: f64| floor(v * 64.0 + 0.5) as f64 / 64.0;
    let at = |(u, v): (f64, f64)| line.fine(f64::from(x) + scaled(u * sx + r.slant * v * sy), f64::from(y) - scaled(v * sy));
    for contour in f.face(r.face).font.outline(gid, None).contours {
        let mut begin = None;
        Outline { contours: alloc::vec![contour] }.walk(|a, control, b| {
            let (a, b) = (at(a), at(b));
            let first = *begin.get_or_insert_with(|| {
                out.start(a);
                a
            });
            if let Some(c) = control.map(at) {
                // A quadratic curve's control point, as a cubic one's two.
                let third = |p: Fine| ((p.0 + 2 * c.0 + 1).div_euclid(3), (p.1 + 2 * c.1 + 1).div_euclid(3));
                out.go(&[third(a), third(b), b], BEZIER);
            } else if b != first {
                out.go(&[b], LINE);
            }
        });
        if let Some(first) = begin {
            out.go(&[first], LINE);
            out.close();
        }
    }
}

/// ExtTextOutW with the string already as UTF-16 units (or glyph
/// indices) and the advances as given.
pub fn ext_text_out(hdc: usize, x: i32, y: i32, opts: u32, rect: Option<Rect>, text: &[u16], dx: Option<&[i32]>) -> i32 {
    with(|g| {
        let Some(r) = realized(g, hdc) else { return 0 };
        let glyphs = opts & ETO_GLYPH_INDEX != 0;
        // Positions and glyph images (the font table is borrowed mutably for
        // the cache, then the DC and its target are read).
        let (pens, gids) = {
            let gi: &Gdi = g;
            let dc = gi.dc(hdc).expect("checked above");
            let f = gi.fonts.as_ref().expect("realized above");
            let (sx, sy) = (r.zoom.x, r.zoom.y);
            let extra = dc.a.char_extra;
            let step = |v: i32| f64::from(v.saturating_add(extra)) * sx;
            let pens = match dx {
                Some(d) if opts & ETO_PDY != 0 => pen_positions((0..text.len()).map(|i| (step(d[2 * i]), f64::from(d[2 * i + 1]) * sy))),
                Some(d) => pen_positions(d.iter().map(|&d| (step(d), 0.0))),
                None => pen_positions(advances(f, &r, dc, text, glyphs).into_iter().map(|a| (f64::from(a), 0.0))),
            };
            let gids: Vec<u16> = text.iter().map(|&c| if glyphs { c } else { f.gid(&r, c) }).collect();
            (pens, gids)
        };
        let fonts = g.fonts();
        let bmps: Vec<Rc<Bitmap>> = gids.iter().map(|&gid| fonts.glyph(&r, gid)).collect();
        let total = pens.last().map_or(0, |p| p.0);

        let gi: &Gdi = g;
        let dc = gi.dc(hdc).expect("checked above");
        let align = dc.a.text_align;
        let reference = if align & TA_UPDATECP != 0 { dc.a.pos } else { (x, y) };
        // Along the line: its start and where it leaves the position.
        let (start, end) = match align & TA_CENTER {
            TA_RIGHT => (-total, -total),
            TA_CENTER => (total / 2 - total, 0),
            _ => (0, total),
        };
        let top = if align & TA_BASELINE == TA_BASELINE {
            -r.ascent
        } else if align & TA_BOTTOM != 0 {
            -r.height
        } else {
            0
        };
        let line = Line::of(dc, reference);
        // A line that stays upright under a mirroring map mode runs
        // backwards in logical units.
        let backwards = matches!(line, Line::At(..)) && dc.a.map().m11 < 0.0;
        let new_x = reference.0.saturating_add(r.logical_x(if backwards { -end } else { end }));
        let rect = rect.map(|rc| dev_region(dc, &rc.ordered()));
        let base = top + r.ascent;
        let cell = Rect::new(start, top, start + total, top + r.height).ordered();
        let rules = [(r.underline, r.ul), (r.strikeout, r.so)].map(|(drawn, (off, thick))| {
            (drawn && !text.is_empty()).then(|| Rect::new(start, base + off, start + total, base + off + thick).ordered())
        });
        let mut outline = dc.a.records().then(Path::default);
        let mut bounds = Rect::default();
        if let Some(out) = &mut outline {
            if dc.a.bk_mode == OPAQUE && !text.is_empty() {
                outline_cell(out, &line, cell);
            }
            let f = gi.fonts.as_ref().expect("realized above");
            for (pen, &gid) in pens.iter().zip(&gids) {
                outline_glyph(out, &line, f, &r, gid, (start + pen.0, base - pen.1));
            }
            for rule in rules.into_iter().flatten() {
                outline_cell(out, &line, rule);
            }
        } else if let Some(t) = crate::paint::target(gi, dc) {
            let clip = match &rect {
                Some(rc) if opts & ETO_CLIPPED != 0 => Rgn::combine(&dc.eff, rc, Op::And),
                _ => dc.eff.clone(),
            };
            let bk = Ink::Solid(t.px(dc.a.bk));
            let shade = Shade::new(&t, rgb_of(dc.a.text), r.bilevel);
            let mut p = Paint::new(t, &clip, R2_COPYPEN);
            if let Some(rc) = &rect {
                if opts & ETO_OPAQUE != 0 {
                    p.fill(rc, &bk);
                }
            }
            if dc.a.bk_mode == OPAQUE && !text.is_empty() {
                p.fill(&line.area(cell, &clip), &bk);
            }
            for (pen, b) in pens.iter().zip(&bmps) {
                line.glyph(&mut p, start + pen.0 + b.left, base - pen.1 + b.top, b, &shade);
            }
            for rule in rules.into_iter().flatten() {
                p.fill(&line.area(rule, &clip), &Ink::Solid(shade.px));
            }
            bounds = p.bounds;
        }
        if let Some(outline) = outline {
            path::record_in(g, hdc, |_, _, rec| rec.add(&outline));
        }
        touched(g, hdc, bounds);
        if align & TA_UPDATECP != 0 {
            if let Some(dc) = g.dc_mut(hdc) {
                dc.a.pos.0 = new_x;
            }
        }
        1
    })
}

fn rect_arg(rc: *const Rect) -> Option<Rect> {
    // SAFETY: a RECT from the caller, if any.
    (!rc.is_null()).then(|| unsafe { rc.read_unaligned() })
}

/// The lpDx array of an ExtTextOut call (two values per character with
/// ETO_PDY).
///
/// # Safety
/// `dx` holds that many values or is null.
unsafe fn dx_arg<'a>(dx: *const i32, n: usize, opts: u32) -> Option<&'a [i32]> {
    if dx.is_null() {
        return None;
    }
    let len = if opts & ETO_PDY != 0 { 2 * n } else { n };
    // SAFETY: as documented.
    Some(unsafe { core::slice::from_raw_parts(dx, len) })
}

/// # Safety
/// `s` holds `n` characters; `rc` and `dx` are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtTextOutW(hdc: usize, x: i32, y: i32, opts: u32, rc: *const Rect, s: *const u16, n: u32, dx: *const i32) -> i32 {
    let n = n as i32;
    if n < 0 || (n > 0 && s.is_null()) {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's string and advances.
    unsafe { ext_text_out(hdc, x, y, opts, rect_arg(rc), units(s, n), dx_arg(dx, n as usize, opts)) }
}

/// # Safety
/// As ExtTextOutW, with `n` bytes (or glyph indices with ETO_GLYPH_INDEX).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtTextOutA(hdc: usize, x: i32, y: i32, opts: u32, rc: *const Rect, s: *const u8, n: u32, dx: *const i32) -> i32 {
    let n = n as i32;
    if n < 0 || (n > 0 && s.is_null()) {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if opts & ETO_GLYPH_INDEX != 0 {
        // SAFETY: glyph indices are 16-bit either way.
        return unsafe { ExtTextOutW(hdc, x, y, opts, rc, s as *const u16, n as u32, dx) };
    }
    // SAFETY: the caller's string and advances.
    let w = sys::to_wide(unsafe { bytes(s, n) });
    // SAFETY: as above.
    unsafe { ext_text_out(hdc, x, y, opts, rect_arg(rc), &w, dx_arg(dx, w.len(), opts)) }
}

/// # Safety
/// `s` holds `n` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TextOutW(hdc: usize, x: i32, y: i32, s: *const u16, n: i32) -> i32 {
    // SAFETY: as documented.
    unsafe { ExtTextOutW(hdc, x, y, 0, core::ptr::null(), s, n as u32, core::ptr::null()) }
}

/// # Safety
/// `s` holds `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TextOutA(hdc: usize, x: i32, y: i32, s: *const u8, n: i32) -> i32 {
    // SAFETY: as documented.
    unsafe { ExtTextOutA(hdc, x, y, 0, core::ptr::null(), s, n as u32, core::ptr::null()) }
}
