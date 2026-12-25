//! Text: measuring strings (GetTextExtentPoint32, GetTextExtentExPoint,
//! GetCharWidth32, GetCharABCWidths), asking about the selected font
//! (GetTextMetrics, GetTextFace, GetGlyphIndices, GetFontData) and adding
//! fonts (AddFontResource(Ex), AddFontMemResourceEx and their removal).
//! [`crate::textout`] draws, [`crate::fontinfo`] has the rarer queries and
//! [`crate::glyph`] outlines and images of single glyphs.
//!
//! Character extra is added to every advance, lpDx's too; justification
//! goes to the break characters, the first ones getting the remainder.
//! Under a transform the font is realized at the size it is shown with; what
//! is measured then are its pixels divided by the scale and rounded
//! (measured on Windows 11).

use crate::font::{Fonts, Real, Zoom};
use crate::state::*;
use crate::sys::{self, set_error, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER};
use crate::xform::{Xform, round};
use alloc::rc::Rc;
use alloc::vec::Vec;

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

/// The DC's font, realized at the size its transform shows it with; None
/// (last error set) for a bad DC.
pub fn realized(g: &mut Gdi, hdc: usize) -> Option<Rc<Real>> {
    let Some(dc) = g.dc(hdc) else {
        set_error(ERROR_INVALID_HANDLE);
        return None;
    };
    let key = font_key(g, dc);
    let (x, y) = dc.a.map().scale();
    let zoom = Zoom { x, y, stretch: dc.a.world != Xform::IDENTITY };
    g.fonts().realize(&key, zoom)
}

/// A string from the caller.
///
/// # Safety
/// `s` holds `n` units (or is null with `n` zero).
pub unsafe fn units<'a>(s: *const u16, n: i32) -> &'a [u16] {
    if s.is_null() || n <= 0 {
        return &[];
    }
    // SAFETY: as documented.
    unsafe { core::slice::from_raw_parts(s, n as usize) }
}

/// # Safety
/// `s` holds `n` bytes (or is null with `n` zero).
pub unsafe fn bytes<'a>(s: *const u8, n: i32) -> &'a [u8] {
    if s.is_null() || n <= 0 {
        return &[];
    }
    // SAFETY: as documented.
    unsafe { core::slice::from_raw_parts(s, n as usize) }
}

/// The advance of each character in pixels: its glyph's, plus the DC's
/// character extra, plus its share of the justification.
pub fn advances(f: &Fonts, r: &Real, dc: &Dc, text: &[u16], glyphs: bool) -> Vec<i32> {
    let pixels = |v: i32| round(f64::from(v) * r.zoom.x);
    let extra = pixels(dc.a.char_extra);
    let (jx, jn) = (pixels(dc.a.just.0), dc.a.just.1);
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

/// The width of a string after each of its characters, and its height (both
/// logical).
fn measure(hdc: usize, text: &[u16], glyphs: bool) -> Option<(Vec<i32>, i32)> {
    with(|g| {
        let r = realized(g, hdc)?;
        let gi: &Gdi = g;
        let dc = gi.dc(hdc)?;
        let mut sum = 0;
        let widths = advances(gi.fonts.as_ref()?, &r, dc, text, glyphs).into_iter().map(|a| {
            sum += a;
            r.logical_x(sum)
        });
        Some((widths.collect(), r.logical_y(r.height)))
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
    let Some((widths, h)) = measure(hdc, text, glyphs) else { return 0 };
    put_size(out, widths.last().map_or((0, 0), |&w| (w, h)));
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

/// Without `fit` the maximum does not count; with it only the widths that
/// fit are written to `dx` (measured).
fn extent_ex(hdc: usize, text: &[u16], n: i32, max: i32, fit: *mut i32, dx: *mut i32, out: *mut (i32, i32), glyphs: bool) -> i32 {
    if n < 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some((widths, h)) = measure(hdc, text, glyphs) else { return 0 };
    let all = fit.is_null() || max < 0;
    let fits = widths.iter().take_while(|&&w| all || w <= max).count();
    if !dx.is_null() {
        for (i, &w) in widths[..fits].iter().enumerate() {
            // SAFETY: the caller's array of `n` values.
            unsafe { dx.add(i).write_unaligned(w) };
        }
    }
    if !fit.is_null() {
        // SAFETY: the caller's int.
        unsafe { fit.write_unaligned(fits as i32) };
    }
    put_size(out, widths.last().map_or((0, 0), |&w| (w, h)));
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
pub fn per_char(hdc: usize, first: u32, last: u32, mut f: impl FnMut(&Fonts, &Real, usize, u16)) -> i32 {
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

pub fn ansi_char(c: u32) -> u32 {
    let w = sys::to_wide(&[c as u8]);
    w.first().map_or(c, |&u| u32::from(u))
}

/// # Safety
/// `out` holds last - first + 1 values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidth32W(hdc: usize, first: u32, last: u32, out: *mut i32) -> i32 {
    // SAFETY: as documented.
    per_char(hdc, first, last, |f, r, i, gid| unsafe { out.add(i).write_unaligned(r.logical_x(f.advance(r, gid))) })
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
                out.add(i).write_unaligned(r.logical_x(f.advance(&r, gid)));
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

impl Abc {
    fn of(f: &Fonts, r: &Real, gid: u16) -> Abc {
        let (a, b, c) = f.abc(r, gid);
        Abc { a: r.logical_x(a), b: r.logical_x(b as i32) as u32, c: r.logical_x(c) }
    }
}

/// # Safety
/// `out` holds last - first + 1 ABCs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsW(hdc: usize, first: u32, last: u32, out: *mut Abc) -> i32 {
    per_char(hdc, first, last, |f, r, i, gid| {
        // SAFETY: as documented.
        unsafe { out.add(i).write_unaligned(Abc::of(f, r, gid)) }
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
                out.add(i).write_unaligned(Abc::of(f, &r, gid));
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

impl TextMetricW {
    pub fn of(r: &Real) -> TextMetricW {
        TextMetricW {
            height: r.logical_y(r.height),
            ascent: r.logical_y(r.ascent),
            descent: r.logical_y(r.descent),
            int_lead: r.logical_y(r.int_lead),
            ext_lead: r.logical_y(r.ext_lead),
            ave: r.logical_x(r.ave),
            max: r.logical_x(r.max),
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
        }
    }
}

fn flag(b: bool) -> u8 {
    if b { 255 } else { 0 }
}

/// The realized font of a DC, for the metric queries.
pub fn real_of(hdc: usize) -> Option<Rc<Real>> {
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
    // SAFETY: as documented.
    unsafe { out.write_unaligned(TextMetricW::of(&r)) };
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
        height: r.logical_y(r.height),
        ascent: r.logical_y(r.ascent),
        descent: r.logical_y(r.descent),
        int_lead: r.logical_y(r.int_lead),
        ext_lead: r.logical_y(r.ext_lead),
        ave: r.logical_x(r.ave),
        max: r.logical_x(r.max),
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
