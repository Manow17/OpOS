//! Text: drawing strings (TextOut, ExtTextOut), measuring them
//! (GetTextExtentPoint32, GetTextExtentExPoint, GetCharWidth32,
//! GetCharABCWidths), asking about the selected font (GetTextMetrics,
//! GetTextFace, GetGlyphIndices, GetFontData) and adding fonts
//! (AddFontResource(Ex), AddFontMemResourceEx and their removal).
//!
//! The placement rules are Windows's, measured with OpOS's own fonts loaded
//! there privately: the text's cell is its advances wide and the font's
//! height tall; TA_CENTER puts ceil(width / 2) left of the reference
//! point; the background fills the cell (opaque mode) and ETO_OPAQUE's
//! rectangle (in either mode); ETO_CLIPPED clips the cell and the glyphs,
//! not ETO_OPAQUE's rectangle; TA_UPDATECP moves the current position to
//! the far end (TA_LEFT), the near end (TA_RIGHT) or not at all
//! (TA_CENTER); character extra is added to every advance, lpDx's too;
//! justification goes to the break characters, the first ones getting the
//! remainder; underlines and strikeouts span the cell at the positions the
//! font gives. Glyphs are blended into the target by their coverage
//! (fully on or off for NONANTIALIASED_QUALITY and palette targets).

use crate::dc::touched;
use crate::draw::{Ink, Paint};
use crate::font::{Fonts, Real};
use crate::state::*;
use crate::sys::{self, set_error, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER};
use alloc::rc::Rc;
use alloc::vec::Vec;
use opos_font::Bitmap;
use opos_gdi::pixel::Kind;
use opos_gdi::{Rect, Rgn};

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
const GDI_ERROR: u32 = 0xFFFF_FFFF;
const GGI_MARK_NONEXISTING_GLYPHS: u32 = 1;

/// The LOGFONT of the font a DC has selected.
fn font_key(g: &Gdi, dc: &Dc) -> [u8; 92] {
    for h in [dc.font, crate::state::stock(13)] {
        if let Some(Obj::Font(f)) = g.get(h as usize) {
            return f.log;
        }
    }
    [0; 92]
}

/// The DC's font, realized; None (last error set) for a bad DC.
fn realized(g: &mut Gdi, hdc: usize) -> Option<Rc<Real>> {
    let Some(dc) = g.dc(hdc) else {
        set_error(ERROR_INVALID_HANDLE);
        return None;
    };
    let key = font_key(g, dc);
    g.fonts().realize(&key)
}

/// A string from the caller.
///
/// # Safety
/// `s` holds `n` units (or is null with `n` zero).
unsafe fn units<'a>(s: *const u16, n: i32) -> &'a [u16] {
    if s.is_null() || n <= 0 {
        return &[];
    }
    // SAFETY: as documented.
    unsafe { core::slice::from_raw_parts(s, n as usize) }
}

/// # Safety
/// `s` holds `n` bytes (or is null with `n` zero).
unsafe fn bytes<'a>(s: *const u8, n: i32) -> &'a [u8] {
    if s.is_null() || n <= 0 {
        return &[];
    }
    // SAFETY: as documented.
    unsafe { core::slice::from_raw_parts(s, n as usize) }
}

/// The advance of each character: its glyph's, plus the DC's character
/// extra, plus its share of the justification.
fn advances(f: &Fonts, r: &Real, dc: &Dc, text: &[u16], glyphs: bool) -> Vec<i32> {
    let extra = dc.a.char_extra;
    let (jx, jn) = dc.a.just;
    let brk = if glyphs { f.gid(r, r.brk) } else { r.brk };
    let mut k = 0;
    text.iter()
        .map(|&c| {
            let gid = if glyphs { c } else { f.gid(r, c) };
            let mut a = f.advance(r, gid) + extra;
            if jn > 0 && c == brk {
                a += jx / jn + i32::from(k < jx % jn);
                k += 1;
            }
            a
        })
        .collect()
}

// ------------------------------------------------------------ drawing ----

/// A glyph image placed in device coordinates.
struct Placed {
    x: i32,
    y: i32,
    bmp: Rc<Bitmap>,
}

/// Blends `bmp` at (x, y) into the target in colour `cr`, inside the clip.
fn blend(p: &mut Paint, g: &Placed, cr: u32, px: u32, bilevel: bool) {
    let b = &g.bmp;
    if b.width == 0 {
        return;
    }
    let area = Rect::new(g.x, g.y, g.x + b.width as i32, g.y + b.height as i32).intersect(&p.clip.bounds());
    if area.is_empty() {
        return;
    }
    let bits = p.t.bits;
    let (ox, oy) = (p.t.ox, p.t.oy);
    let direct = bits.bpp == 32 && matches!(bits.kind, Kind::Rgb32);
    let solid = bilevel || matches!(bits.kind, Kind::Mono | Kind::Index);
    let (tr, tg, tb) = (cr & 0xFF, (cr >> 8) & 0xFF, (cr >> 16) & 0xFF);
    for y in area.top..area.bottom {
        let row = &b.data[((y - g.y) as usize) * b.width as usize..];
        for x in area.left..area.right {
            let c = u32::from(row[(x - g.x) as usize]);
            if c == 0 || !p.inside(x, y) {
                continue;
            }
            let (bx, by) = (x + ox, y + oy);
            // SAFETY: inside the clip, so inside the target.
            unsafe {
                if solid || c == 255 {
                    if c >= 128 {
                        bits.put(bx, by, px);
                    }
                } else if direct {
                    let d = bits.get(bx, by);
                    let mix = |t: u32, d: u32| (d * (255 - c) + t * c + 127) / 255;
                    let v = mix(tr, (d >> 16) & 0xFF) << 16 | mix(tg, (d >> 8) & 0xFF) << 8 | mix(tb, d & 0xFF);
                    bits.put(bx, by, v);
                } else {
                    let d = p.t.color(bits.get(bx, by));
                    let mix = |t: u32, d: u32| (d * (255 - c) + t * c + 127) / 255;
                    let v = mix(tr, d & 0xFF) | mix(tg, (d >> 8) & 0xFF) << 8 | mix(tb, (d >> 16) & 0xFF) << 16;
                    bits.put(bx, by, p.t.px(v));
                }
            }
        }
    }
    p.bounds = if p.bounds.is_empty() { area } else { p.bounds.union(&area) };
}

/// ExtTextOutW with the string already as UTF-16 units (or glyph
/// indices) and the advances as given.
pub fn ext_text_out(hdc: usize, x: i32, y: i32, opts: u32, rect: Option<Rect>, text: &[u16], dx: Option<&[i32]>) -> i32 {
    with(|g| {
        let Some(r) = realized(g, hdc) else { return 0 };
        let glyphs = opts & ETO_GLYPH_INDEX != 0;
        let pdy = opts & ETO_PDY != 0;
        // Advances and glyph images (the font table is borrowed mutably for
        // the cache, then the DC and its target are read).
        let (adv, placed_rel) = {
            let gi: &Gdi = g;
            let dc = gi.dc(hdc).expect("checked above");
            let f = gi.fonts.as_ref().expect("realized above");
            let adv: Vec<(i32, i32)> = match dx {
                Some(d) if pdy => (0..text.len()).map(|i| (d[2 * i] + dc.a.char_extra, d[2 * i + 1])).collect(),
                Some(d) => (0..text.len()).map(|i| (d[i] + dc.a.char_extra, 0)).collect(),
                None => advances(f, &r, dc, text, glyphs).into_iter().map(|a| (a, 0)).collect(),
            };
            let gids: Vec<u16> = text.iter().map(|&c| if glyphs { c } else { f.gid(&r, c) }).collect();
            (adv, gids)
        };
        let fonts = g.fonts();
        let bmps: Vec<Rc<Bitmap>> = placed_rel.iter().map(|&gid| fonts.glyph(&r, gid)).collect();
        let total: i32 = adv.iter().map(|a| a.0).sum();

        let gi: &Gdi = g;
        let dc = gi.dc(hdc).expect("checked above");
        let align = dc.a.text_align;
        let (rx, ry) = if align & TA_UPDATECP != 0 { dc.a.pos } else { (x, y) };
        let x0 = match align & TA_CENTER {
            TA_RIGHT => rx - total,
            TA_CENTER => rx - (total - total / 2),
            _ => rx,
        };
        let top = if align & TA_BASELINE == TA_BASELINE {
            ry - r.ascent
        } else if align & TA_BOTTOM != 0 {
            ry - r.height
        } else {
            ry
        };
        let new_pos = match align & TA_CENTER {
            TA_RIGHT => x0,
            TA_CENTER => rx,
            _ => x0 + total,
        };
        let (ox, oy) = dc.offset();
        let (dx0, dtop) = (x0 + ox, top + oy);
        let rect = rect.map(|rc| rc.ordered().offset(ox, oy));
        let mut bounds = Rect::default();
        if let Some(t) = crate::draw::target(gi, dc) {
            let clip = match rect {
                Some(rc) if opts & ETO_CLIPPED != 0 => dc.eff.clip_rect(&rc),
                _ => dc.eff.clone(),
            };
            let bk = t.px(dc.a.bk);
            let ink = t.px(dc.a.text);
            let cr = rgb_of(dc.a.text);
            let bilevel = r.bilevel;
            let mut p = Paint::new(t, &clip, R2_COPYPEN);
            if let Some(rc) = rect {
                if opts & ETO_OPAQUE != 0 {
                    p.fill(&Rgn::rect(rc), &Ink::Solid(bk));
                }
            }
            if dc.a.bk_mode == OPAQUE && !text.is_empty() {
                let cell = Rect::new(dx0, dtop, dx0 + total, dtop + r.height).ordered();
                p.fill(&Rgn::rect(cell), &Ink::Solid(bk));
            }
            let base = dtop + r.ascent;
            let (mut pen_x, mut pen_y) = (0, 0);
            for (a, b) in adv.iter().zip(&bmps) {
                let pl = Placed { x: dx0 + pen_x + b.left, y: base - pen_y + b.top, bmp: b.clone() };
                blend(&mut p, &pl, cr, ink, bilevel);
                pen_x += a.0;
                pen_y += a.1;
            }
            if !text.is_empty() {
                let span = |(off, th): (i32, i32)| Rect::new(dx0, base + off, dx0 + total, base + off + th).ordered();
                if r.underline {
                    p.fill(&Rgn::rect(span(r.ul)), &Ink::Solid(ink));
                }
                if r.strikeout {
                    p.fill(&Rgn::rect(span(r.so)), &Ink::Solid(ink));
                }
            }
            bounds = p.bounds;
        }
        touched(g, hdc, bounds);
        if align & TA_UPDATECP != 0 {
            if let Some(dc) = g.dc_mut(hdc) {
                dc.a.pos.0 = new_pos;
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

#[unsafe(no_mangle)]
pub extern "system" fn SetTextJustification(hdc: usize, extra: i32, count: i32) -> i32 {
    with(|g| match g.dc_mut(hdc) {
        Some(dc) => {
            dc.a.just = if count > 0 { (extra, count) } else { (0, 0) };
            1
        }
        None => {
            set_error(ERROR_INVALID_HANDLE);
            0
        }
    })
}

// ---------------------------------------------------------- measuring ----

/// The extent of a string and the advance of each character.
fn measure(hdc: usize, text: &[u16], glyphs: bool) -> Option<(Vec<i32>, i32)> {
    with(|g| {
        let r = realized(g, hdc)?;
        let gi: &Gdi = g;
        let dc = gi.dc(hdc)?;
        let adv = advances(gi.fonts.as_ref()?, &r, dc, text, glyphs);
        Some((adv, r.height))
    })
}

fn put_size(out: *mut (i32, i32), v: (i32, i32)) {
    if !out.is_null() {
        // SAFETY: the caller's SIZE.
        unsafe { out.write_unaligned(v) };
    }
}

fn extent(hdc: usize, text: &[u16], n: i32, out: *mut (i32, i32), glyphs: bool) -> i32 {
    if n < 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some((adv, h)) = measure(hdc, text, glyphs) else { return 0 };
    if adv.is_empty() {
        put_size(out, (0, 0));
    } else {
        put_size(out, (adv.iter().sum(), h));
    }
    1
}

/// # Safety
/// `s` holds `n` characters; `out` is a SIZE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPoint32W(hdc: usize, s: *const u16, n: i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    extent(hdc, unsafe { units(s, n) }, n, out, false)
}

/// # Safety
/// As GetTextExtentPoint32W.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPointW(hdc: usize, s: *const u16, n: i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    extent(hdc, unsafe { units(s, n) }, n, out, false)
}

/// # Safety
/// `s` holds `n` bytes; `out` is a SIZE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPoint32A(hdc: usize, s: *const u8, n: i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    let w = sys::to_wide(unsafe { bytes(s, n) });
    extent(hdc, &w, n, out, false)
}

/// # Safety
/// As GetTextExtentPoint32A.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPointA(hdc: usize, s: *const u8, n: i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    unsafe { GetTextExtentPoint32A(hdc, s, n, out) }
}

/// # Safety
/// `gi` holds `n` glyph indices; `out` is a SIZE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPointI(hdc: usize, gi: *const u16, n: i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    extent(hdc, unsafe { units(gi, n) }, n, out, true)
}

fn extent_ex(hdc: usize, text: &[u16], n: i32, max: i32, fit: *mut i32, dx: *mut i32, out: *mut (i32, i32), glyphs: bool) -> i32 {
    if n < 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some((adv, h)) = measure(hdc, text, glyphs) else { return 0 };
    let mut sum = 0;
    let mut fits = 0;
    for (i, a) in adv.iter().enumerate() {
        sum += a;
        if max < 0 || sum <= max {
            if fits == i {
                fits = i + 1;
            }
        }
        if !dx.is_null() {
            // SAFETY: the caller's array of `n` values.
            unsafe { dx.add(i).write_unaligned(sum) };
        }
    }
    if !fit.is_null() {
        // SAFETY: the caller's int.
        unsafe { fit.write_unaligned(fits as i32) };
    }
    put_size(out, if adv.is_empty() { (0, 0) } else { (sum, h) });
    1
}

/// # Safety
/// `s` holds `n` characters; the out pointers are null or valid (`dx` for
/// `n` values).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentExPointW(hdc: usize, s: *const u16, n: i32, max: i32, fit: *mut i32, dx: *mut i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    extent_ex(hdc, unsafe { units(s, n) }, n, max, fit, dx, out, false)
}

/// # Safety
/// As GetTextExtentExPointW, with `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentExPointA(hdc: usize, s: *const u8, n: i32, max: i32, fit: *mut i32, dx: *mut i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    let w = sys::to_wide(unsafe { bytes(s, n) });
    extent_ex(hdc, &w, n, max, fit, dx, out, false)
}

/// # Safety
/// As GetTextExtentExPointW, with glyph indices.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentExPointI(hdc: usize, gi: *const u16, n: i32, max: i32, fit: *mut i32, dx: *mut i32, out: *mut (i32, i32)) -> i32 {
    // SAFETY: as documented.
    extent_ex(hdc, unsafe { units(gi, n) }, n, max, fit, dx, out, true)
}

/// Runs `f` for each character code first..=last (or each of the glyph
/// indices) with the font table and the realized font.
fn per_char(hdc: usize, first: u32, last: u32, mut f: impl FnMut(&Fonts, &Real, usize, u16)) -> i32 {
    if last < first {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    with(|g| {
        let Some(r) = realized(g, hdc) else { return 0 };
        let fonts = g.fonts.as_ref().expect("realized above");
        for (i, c) in (first..=last).enumerate() {
            f(fonts, &r, i, fonts.gid(&r, c.min(0xFFFF) as u16));
        }
        1
    })
}

fn ansi_char(c: u32) -> u32 {
    let w = sys::to_wide(&[c as u8]);
    w.first().map_or(c, |&u| u32::from(u))
}

/// # Safety
/// `out` holds last - first + 1 values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidth32W(hdc: usize, first: u32, last: u32, out: *mut i32) -> i32 {
    // SAFETY: as documented.
    per_char(hdc, first, last, |f, r, i, gid| unsafe { out.add(i).write_unaligned(f.advance(r, gid)) })
}

/// # Safety
/// As GetCharWidth32W.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidthW(hdc: usize, first: u32, last: u32, out: *mut i32) -> i32 {
    // SAFETY: as documented.
    unsafe { GetCharWidth32W(hdc, first, last, out) }
}

/// # Safety
/// As GetCharWidth32W, for ANSI codes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidth32A(hdc: usize, first: u32, last: u32, out: *mut i32) -> i32 {
    if last < first {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    for (i, c) in (first..=last).enumerate() {
        let w = ansi_char(c);
        // SAFETY: one value of the caller's array.
        if unsafe { GetCharWidth32W(hdc, w, w, out.add(i)) } == 0 {
            return 0;
        }
    }
    1
}

/// # Safety
/// As GetCharWidth32A.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidthA(hdc: usize, first: u32, last: u32, out: *mut i32) -> i32 {
    // SAFETY: as documented.
    unsafe { GetCharWidth32A(hdc, first, last, out) }
}

/// # Safety
/// `gi` holds `n` glyph indices (or is null: glyphs first..first+n);
/// `out` holds `n` values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidthI(hdc: usize, first: u32, n: u32, gi: *const u16, out: *mut i32) -> i32 {
    with(|g| {
        let Some(r) = realized(g, hdc) else { return 0 };
        let f = g.fonts.as_ref().expect("realized above");
        for i in 0..n as usize {
            // SAFETY: the caller's arrays.
            unsafe {
                let gid = if gi.is_null() { (first as usize + i) as u16 } else { gi.add(i).read_unaligned() };
                out.add(i).write_unaligned(f.advance(&r, gid));
            }
        }
        1
    })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Abc {
    a: i32,
    b: u32,
    c: i32,
}

/// # Safety
/// `out` holds last - first + 1 ABCs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsW(hdc: usize, first: u32, last: u32, out: *mut Abc) -> i32 {
    per_char(hdc, first, last, |f, r, i, gid| {
        let (a, b, c) = f.abc(r, gid);
        // SAFETY: as documented.
        unsafe { out.add(i).write_unaligned(Abc { a, b, c }) }
    })
}

/// # Safety
/// As GetCharABCWidthsW, for ANSI codes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsA(hdc: usize, first: u32, last: u32, out: *mut Abc) -> i32 {
    if last < first {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    for (i, c) in (first..=last).enumerate() {
        let w = ansi_char(c);
        // SAFETY: one ABC of the caller's array.
        if unsafe { GetCharABCWidthsW(hdc, w, w, out.add(i)) } == 0 {
            return 0;
        }
    }
    1
}

/// # Safety
/// As GetCharWidthI, with ABCs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsI(hdc: usize, first: u32, n: u32, gi: *const u16, out: *mut Abc) -> i32 {
    with(|g| {
        let Some(r) = realized(g, hdc) else { return 0 };
        let f = g.fonts.as_ref().expect("realized above");
        for i in 0..n as usize {
            // SAFETY: the caller's arrays.
            unsafe {
                let gid = if gi.is_null() { (first as usize + i) as u16 } else { gi.add(i).read_unaligned() };
                let (a, b, c) = f.abc(&r, gid);
                out.add(i).write_unaligned(Abc { a, b, c });
            }
        }
        1
    })
}

/// # Safety
/// `s` holds `n` characters, `out` `n` glyph indices.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphIndicesW(hdc: usize, s: *const u16, n: i32, out: *mut u16, flags: u32) -> u32 {
    with(|g| {
        let Some(r) = realized(g, hdc) else { return GDI_ERROR };
        let f = g.fonts.as_ref().expect("realized above");
        // SAFETY: as documented.
        let text = unsafe { units(s, n) };
        for (i, &c) in text.iter().enumerate() {
            let mut gid = f.gid(&r, c);
            if gid == 0 && flags & GGI_MARK_NONEXISTING_GLYPHS != 0 {
                gid = 0xFFFF;
            }
            // SAFETY: as documented.
            unsafe { out.add(i).write_unaligned(gid) };
        }
        text.len() as u32
    })
}

/// # Safety
/// `s` holds `n` bytes, `out` `n` glyph indices.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphIndicesA(hdc: usize, s: *const u8, n: i32, out: *mut u16, flags: u32) -> u32 {
    // SAFETY: as documented.
    let w = sys::to_wide(unsafe { bytes(s, n) });
    // SAFETY: as documented.
    unsafe { GetGlyphIndicesW(hdc, w.as_ptr(), w.len() as i32, out, flags) }
}

// ------------------------------------------------------- font queries ----

#[repr(C)]
pub struct TextMetricW {
    height: i32,
    ascent: i32,
    descent: i32,
    int_lead: i32,
    ext_lead: i32,
    ave: i32,
    max: i32,
    weight: i32,
    overhang: i32,
    aspect_x: i32,
    aspect_y: i32,
    first: u16,
    last: u16,
    default: u16,
    brk: u16,
    italic: u8,
    underlined: u8,
    struck: u8,
    pitch: u8,
    charset: u8,
}

#[repr(C)]
pub struct TextMetricA {
    height: i32,
    ascent: i32,
    descent: i32,
    int_lead: i32,
    ext_lead: i32,
    ave: i32,
    max: i32,
    weight: i32,
    overhang: i32,
    aspect_x: i32,
    aspect_y: i32,
    first: u8,
    last: u8,
    default: u8,
    brk: u8,
    italic: u8,
    underlined: u8,
    struck: u8,
    pitch: u8,
    charset: u8,
}

fn flag(b: bool) -> u8 {
    if b { 255 } else { 0 }
}

/// The realized font of a DC, for the metric queries.
fn real_of(hdc: usize) -> Option<Rc<Real>> {
    with(|g| realized(g, hdc))
}

/// # Safety
/// `out` is a TEXTMETRICW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextMetricsW(hdc: usize, out: *mut TextMetricW) -> i32 {
    let Some(r) = real_of(hdc) else { return 0 };
    if out.is_null() {
        return 0;
    }
    let t = TextMetricW {
        height: r.height,
        ascent: r.ascent,
        descent: r.descent,
        int_lead: r.int_lead,
        ext_lead: r.ext_lead,
        ave: r.ave,
        max: r.max,
        weight: r.weight,
        overhang: 0,
        aspect_x: 96,
        aspect_y: 96,
        first: r.first,
        last: r.last,
        default: r.default,
        brk: r.brk,
        italic: flag(r.italic),
        underlined: flag(r.underline),
        struck: flag(r.strikeout),
        pitch: r.pitch_family,
        charset: 0,
    };
    // SAFETY: as documented.
    unsafe { out.write_unaligned(t) };
    1
}

/// # Safety
/// `out` is a TEXTMETRICA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextMetricsA(hdc: usize, out: *mut TextMetricA) -> i32 {
    let Some(r) = real_of(hdc) else { return 0 };
    if out.is_null() {
        return 0;
    }
    let t = TextMetricA {
        height: r.height,
        ascent: r.ascent,
        descent: r.descent,
        int_lead: r.int_lead,
        ext_lead: r.ext_lead,
        ave: r.ave,
        max: r.max,
        weight: r.weight,
        overhang: 0,
        aspect_x: 96,
        aspect_y: 96,
        first: r.first.saturating_sub(2).min(255) as u8,
        last: r.last.min(255) as u8,
        default: r.default.min(255) as u8,
        brk: r.brk.min(255) as u8,
        italic: flag(r.italic),
        underlined: flag(r.underline),
        struck: flag(r.strikeout),
        pitch: r.pitch_family,
        charset: 0,
    };
    // SAFETY: as documented.
    unsafe { out.write_unaligned(t) };
    1
}

/// The family name of the DC's font.
fn face_name(hdc: usize) -> Option<Vec<u16>> {
    with(|g| {
        let r = realized(g, hdc)?;
        Some(g.fonts.as_ref()?.rec(r.face).family.clone())
    })
}

/// # Safety
/// `out` holds `n` characters or is null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextFaceW(hdc: usize, n: i32, out: *mut u16) -> i32 {
    let Some(name) = face_name(hdc) else { return 0 };
    if out.is_null() {
        return name.len() as i32 + 1;
    }
    if n <= 0 {
        return 0;
    }
    let k = name.len().min(n as usize - 1);
    // SAFETY: as documented.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, k);
        out.add(k).write(0);
    }
    k as i32 + 1
}

/// # Safety
/// `out` holds `n` bytes or is null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextFaceA(hdc: usize, n: i32, out: *mut u8) -> i32 {
    let Some(name) = face_name(hdc) else { return 0 };
    let name = sys::to_ansi(&name);
    if out.is_null() {
        return name.len() as i32 + 1;
    }
    if n <= 0 {
        return 0;
    }
    let k = name.len().min(n as usize - 1);
    // SAFETY: as documented.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, k);
        out.add(k).write(0);
    }
    k as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTextCharset(hdc: usize) -> i32 {
    if real_of(hdc).is_some() { 0 } else { -1 }
}

/// # Safety
/// `sig` is null or a FONTSIGNATURE (24 bytes).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextCharsetInfo(hdc: usize, sig: *mut u8, _flags: u32) -> i32 {
    if !sig.is_null() {
        // SAFETY: as documented.
        unsafe { core::ptr::write_bytes(sig, 0, 24) };
    }
    GetTextCharset(hdc)
}

/// # Safety
/// `buf` holds `size` bytes or is null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFontData(hdc: usize, table: u32, offset: u32, buf: *mut u8, size: u32) -> u32 {
    with(|g| {
        let Some(r) = realized(g, hdc) else { return GDI_ERROR };
        let font = &g.fonts.as_ref().expect("realized above").face(r.face).font;
        let data = if table == 0 { Some(font.bytes()) } else { font.table(&table.to_le_bytes()) };
        let Some(data) = data else { return GDI_ERROR };
        let Some(rest) = data.get(offset as usize..) else { return GDI_ERROR };
        if buf.is_null() || size == 0 {
            return rest.len() as u32;
        }
        let k = rest.len().min(size as usize);
        // SAFETY: as documented.
        unsafe { core::ptr::copy_nonoverlapping(rest.as_ptr(), buf, k) };
        k as u32
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKerningPairsW(_hdc: usize, _n: u32, _pairs: usize) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKerningPairsA(_hdc: usize, _n: u32, _pairs: usize) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFontLanguageInfo(_hdc: usize) -> u32 {
    0
}

// -------------------------------------------------------- font files ----

/// A NUL-terminated wide string from the caller, without the NUL.
///
/// # Safety
/// `s` is null or NUL-terminated.
unsafe fn wstr(s: *const u16) -> Option<Vec<u16>> {
    if s.is_null() {
        return None;
    }
    let mut v = Vec::new();
    // SAFETY: as documented.
    unsafe {
        while v.len() < 32768 {
            let c = s.add(v.len()).read();
            if c == 0 {
                break;
            }
            v.push(c);
        }
    }
    Some(v)
}

/// # Safety
/// `s` is null or NUL-terminated.
unsafe fn astr(s: *const u8) -> Option<Vec<u16>> {
    if s.is_null() {
        return None;
    }
    let mut v = Vec::new();
    // SAFETY: as documented.
    unsafe {
        while v.len() < 32768 && s.add(v.len()).read() != 0 {
            v.push(s.add(v.len()).read());
        }
    }
    Some(sys::to_wide(&v))
}

fn add_file(name: Option<Vec<u16>>) -> i32 {
    let Some(name) = name else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let mut z = name.clone();
    z.push(0);
    let Some(data) = sys::read_file(&z) else { return 0 };
    with(|g| g.fonts().add(data, Some(name)).map_or(0, |n| n as i32))
}

fn remove_file(name: Option<Vec<u16>>) -> i32 {
    let Some(name) = name else { return 0 };
    with(|g| i32::from(g.fonts().remove_file(&name)))
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceExW(name: *const u16, _flags: u32, _res: usize) -> i32 {
    // SAFETY: as documented.
    add_file(unsafe { wstr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceExA(name: *const u8, _flags: u32, _res: usize) -> i32 {
    // SAFETY: as documented.
    add_file(unsafe { astr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceW(name: *const u16) -> i32 {
    // SAFETY: as documented.
    add_file(unsafe { wstr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceA(name: *const u8) -> i32 {
    // SAFETY: as documented.
    add_file(unsafe { astr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceExW(name: *const u16, _flags: u32, _res: usize) -> i32 {
    // SAFETY: as documented.
    remove_file(unsafe { wstr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceExA(name: *const u8, _flags: u32, _res: usize) -> i32 {
    // SAFETY: as documented.
    remove_file(unsafe { astr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceW(name: *const u16) -> i32 {
    // SAFETY: as documented.
    remove_file(unsafe { wstr(name) })
}

/// # Safety
/// `name` is NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceA(name: *const u8) -> i32 {
    // SAFETY: as documented.
    remove_file(unsafe { astr(name) })
}

/// # Safety
/// `data` holds `size` bytes; `count` is null or a DWORD.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontMemResourceEx(data: *const u8, size: u32, _res: usize, count: *mut u32) -> usize {
    if data.is_null() || size == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as documented.
    let bytes = unsafe { core::slice::from_raw_parts(data, size as usize) }.to_vec();
    let h = with(|g| g.fonts().add(bytes, None));
    match h {
        Some(h) => {
            if !count.is_null() {
                // SAFETY: as documented.
                unsafe { count.write_unaligned(1) };
            }
            h as usize
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveFontMemResourceEx(h: usize) -> i32 {
    with(|g| i32::from(g.fonts().remove_mem(h as u32)))
}
