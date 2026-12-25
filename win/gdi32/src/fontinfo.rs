//! Rarer questions about fonts and characters: GetOutlineTextMetrics,
//! GetCharABCWidthsFloat, GetFontUnicodeRanges, GetCharacterPlacement,
//! TranslateCharsetInfo, PolyTextOut.
//!
//! Measured on Windows 11 with OpOS's own font: the widths
//! GetCharABCWidthsFloat gives are the whole pixels GetCharABCWidths does;
//! otmsCapEmHeight and otmsXHeight are a half and a quarter of the em,
//! whatever the font says; what a buffer is too small for is left out with
//! its offsets 0, but a buffer that holds a part of the names is refused.

use crate::state::*;
use crate::sys::{self, ERROR_INVALID_PARAMETER, set_error};
use crate::text::{TextMetricW, advances, ansi_char, bytes, per_char, real_of, realized, units};
use alloc::vec::Vec;
use opos_gdi::Rect;

/// OUTLINETEXTMETRICW up to the names.
#[repr(C)]
pub struct OutlineMetric {
    size: u32,
    text: TextMetricW,
    filler: u8,
    panose: [u8; 10],
    selection: u32,
    kind: u32,
    rise: i32,
    run: i32,
    angle: i32,
    em: u32,
    ascent: i32,
    descent: i32,
    gap: u32,
    cap_em: u32,
    x_height: u32,
    bounds: Rect,
    mac_ascent: i32,
    mac_descent: i32,
    mac_gap: u32,
    smallest: u32,
    sub: [i32; 4],
    sup: [i32; 4],
    strikeout: [i32; 2],
    underline: [i32; 2],
    /// Offsets of the family, face, style and full names.
    names: [usize; 4],
}

const _: () = assert!(size_of::<OutlineMetric>() == 232);

/// # Safety
/// `out` is null or holds `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOutlineTextMetricsW(hdc: usize, size: u32, out: *mut u8) -> u32 {
    let Some(r) = real_of(hdc) else { return 0 };
    let head = size_of::<OutlineMetric>();
    let (mut m, names) = with(|g| {
        let font = &g.fonts().face(r.face).font;
        let f = &font.metrics;
        let word = |table: &[u8; 4], at: usize| font.table(table).and_then(|t| t.get(at..at + 2)).map_or(0, |b| i16::from_be_bytes([b[0], b[1]]));
        let x = |v: i16| r.logical_x(r.scale_x(i32::from(v)));
        let y = |v: i16| r.logical_y(r.scale_y(i32::from(v)));
        let selection = match (r.slant != 0.0, r.emb) {
            (false, false) => u32::from(f.fs_selection),
            (italic, bold) => u32::from(f.fs_selection & !0x40) | u32::from(italic) | u32::from(bold) << 5,
        };
        let em = f.units_per_em as i16;
        let m = OutlineMetric {
            size: 0,
            text: TextMetricW::of(&r),
            filler: 0,
            panose: f.panose,
            selection,
            kind: u32::from(f.fs_type),
            rise: i32::from(word(b"hhea", 18)),
            run: i32::from(word(b"hhea", 20)),
            // From 1/65536 to 1/10 degree.
            angle: f.italic_angle / 6554,
            em: u32::from(f.units_per_em),
            ascent: y(f.typo_ascender),
            descent: y(f.typo_descender),
            gap: y(f.typo_line_gap) as u32,
            cap_em: y(em / 2) as u32,
            x_height: y(em / 4) as u32,
            bounds: Rect::new(x(f.bbox[0]), y(f.bbox[3]), x(f.bbox[2]), y(f.bbox[1])),
            mac_ascent: y(f.ascender),
            mac_descent: y(f.descender),
            mac_gap: y(f.line_gap) as u32,
            smallest: word(b"head", 46) as u32,
            sub: [x(f.sub_size[0]), y(f.sub_size[1]), x(f.sub_offset[0]), y(f.sub_offset[1])],
            sup: [x(f.sup_size[0]), y(f.sup_size[1]), x(f.sup_offset[0]), y(f.sup_offset[1])],
            strikeout: [y(f.strikeout_size), y(f.strikeout_pos)],
            underline: [y(f.underline_thickness), y(f.underline_pos)],
            names: [0; 4],
        };
        let names = [&font.family, &font.full_name, &font.subfamily, &font.unique_name].map(|n| n.encode_utf16().chain([0]).collect::<Vec<u16>>());
        (m, names)
    });
    let total = head + 2 * names.iter().map(Vec::len).sum::<usize>();
    let room = size as usize;
    if out.is_null() || room == 0 {
        return total as u32;
    }
    if room > head && room < total {
        return 0;
    }
    m.size = total as u32;
    if room >= total {
        let mut at = head;
        for (offset, name) in m.names.iter_mut().zip(&names) {
            *offset = at;
            // SAFETY: room for all of them.
            unsafe { core::ptr::copy_nonoverlapping(name.as_ptr() as *const u8, out.add(at), 2 * name.len()) };
            at += 2 * name.len();
        }
    }
    // SAFETY: `room` bytes at most.
    unsafe { core::ptr::copy_nonoverlapping(&raw const m as *const u8, out, room.min(head)) };
    room.min(total) as u32
}

// ---------------------------------------------------------- widths ----

/// # Safety
/// `out` is null or holds last - first + 1 ABCFLOATs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsFloatW(hdc: usize, first: u32, last: u32, out: *mut [f32; 3]) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    per_char(hdc, first, last, |f, r, i, gid| {
        let (a, b, c) = f.abc(r, gid);
        let units = [f64::from(a), f64::from(b), f64::from(c)].map(|v| (v / r.zoom.x) as f32);
        // SAFETY: as documented.
        unsafe { out.add(i).write_unaligned(units) }
    })
}

/// # Safety
/// As GetCharABCWidthsFloatW, for ANSI codes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsFloatA(hdc: usize, first: u32, last: u32, out: *mut [f32; 3]) -> i32 {
    if out.is_null() || last < first {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    i32::from((first..=last).enumerate().all(|(i, c)| {
        let w = ansi_char(c);
        // SAFETY: one ABCFLOAT of the caller's array.
        unsafe { GetCharABCWidthsFloatW(hdc, w, w, out.add(i)) != 0 }
    }))
}

/// The characters the font has, as runs (a GLYPHSET); its size in bytes.
///
/// # Safety
/// `out` is null or holds that many bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFontUnicodeRanges(hdc: usize, out: *mut u32) -> u32 {
    let Some(r) = real_of(hdc) else { return 0 };
    let mut runs: Vec<(u16, u16)> = Vec::new();
    with(|g| {
        let f = g.fonts();
        for c in (0..=0xFFFFu16).filter(|&c| f.gid(&r, c) != 0) {
            match runs.last_mut() {
                Some((low, n)) if u32::from(*low) + u32::from(*n) == u32::from(c) && *n < u16::MAX => *n += 1,
                _ => runs.push((c, 1)),
            }
        }
    });
    let size = 16 + 4 * runs.len() as u32;
    if !out.is_null() {
        let count = runs.iter().map(|&(_, n)| u32::from(n)).sum();
        // SAFETY: as documented.
        unsafe {
            for (i, v) in [size, 0, count, runs.len() as u32].into_iter().enumerate() {
                out.add(i).write_unaligned(v);
            }
            for (i, &(low, n)) in runs.iter().enumerate() {
                out.add(4 + i).write_unaligned(u32::from(low) | u32::from(n) << 16);
            }
        }
    }
    size
}

// ------------------------------------------------------- placement ----

/// GCP_RESULTSW.
#[repr(C)]
pub struct Placement {
    size: u32,
    text: *mut u16,
    order: *mut u32,
    dx: *mut i32,
    caret: *mut i32,
    class: *mut u8,
    glyphs: *mut u16,
    count: u32,
    fit: i32,
}

const GCP_MAXEXTENT: u32 = 0x10_0000;
const GCPCLASS_LATIN: u8 = 1;

/// Where each character goes: one after the other, as TextOut puts them.
/// OpOS's fonts have no ligatures, kerning or reordering, and the flags for
/// those (and GCP_JUSTIFY) change nothing.
///
/// # Safety
/// `s` holds `n` characters; `res` is null or a GCP_RESULTSW whose arrays
/// hold its nGlyphs values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharacterPlacementW(hdc: usize, s: *const u16, n: i32, max: i32, res: *mut Placement, flags: u32) -> u32 {
    if n <= 0 || s.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as documented.
    let text = unsafe { units(s, n) };
    let measured = with(|g| {
        let r = realized(g, hdc)?;
        let dc = g.dc(hdc)?;
        let f = g.fonts.as_ref()?;
        let steps: Vec<i32> = advances(f, &r, dc, text, false).into_iter().map(|a| r.logical_x(a)).collect();
        let glyphs: Vec<u16> = text.iter().map(|&c| f.gid(&r, c)).collect();
        Some((steps, glyphs, r.logical_y(r.height)))
    });
    let Some((steps, glyphs, height)) = measured else { return 0 };
    // SAFETY: the caller's structure.
    let count = if res.is_null() { steps.len() } else { steps.len().min(unsafe { (*res).count } as usize) };
    if count == 0 {
        return 0;
    }
    let steps = &steps[..count];
    let mut fit = count;
    if flags & GCP_MAXEXTENT != 0 {
        let mut width = 0;
        fit = steps
            .iter()
            .take_while(|&&a| {
                width += a;
                width <= max
            })
            .count();
    }
    if !res.is_null() {
        // SAFETY: the caller's structure and arrays, as documented.
        unsafe {
            let p = &mut *res;
            let mut x = 0;
            for i in 0..count {
                if !p.text.is_null() {
                    p.text.add(i).write(text[i]);
                }
                if !p.order.is_null() {
                    p.order.add(i).write(i as u32);
                }
                if !p.dx.is_null() {
                    p.dx.add(i).write(steps[i]);
                }
                if !p.caret.is_null() {
                    p.caret.add(i).write(x);
                }
                if !p.class.is_null() {
                    p.class.add(i).write(GCPCLASS_LATIN);
                }
                if !p.glyphs.is_null() {
                    p.glyphs.add(i).write(glyphs[i]);
                }
                x += steps[i];
            }
            p.count = if fit == 0 { 0 } else { count as u32 };
            p.fit = fit as i32;
        }
    }
    if fit == 0 {
        // Windows's answer where nothing fits.
        return 1;
    }
    let width: i32 = steps[..fit].iter().sum();
    (width as u32 & 0xFFFF) | (height as u32) << 16
}

// -------------------------------------------------- character sets ----

/// Windows's character sets: the value for lfCharSet, the code page and the
/// bit in a font signature.
const CHARSETS: [(u32, u32, u32); 17] = [
    (0, 1252, 0),
    (238, 1250, 1),
    (204, 1251, 2),
    (161, 1253, 3),
    (162, 1254, 4),
    (177, 1255, 5),
    (178, 1256, 6),
    (186, 1257, 7),
    (163, 1258, 8),
    (222, 874, 16),
    (128, 932, 17),
    (134, 936, 18),
    (129, 949, 19),
    (136, 950, 20),
    (130, 1361, 21),
    (254, 65001, 26),
    (2, 42, 31),
];

/// `src` is a character set, a code page or a locale itself, or points at the
/// code page bits of a font signature, of which one may be set.
///
/// # Safety
/// `src` as above; `out` is a CHARSETINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateCharsetInfo(src: *const u32, out: *mut [u32; 8], flags: u32) -> i32 {
    let value = src as usize as u32;
    let found = match flags {
        1 => CHARSETS.iter().find(|c| c.0 == value),
        2 => CHARSETS.iter().find(|c| c.1 == value),
        3 if !src.is_null() => {
            // SAFETY: as documented.
            let bits = unsafe { src.read_unaligned() };
            CHARSETS.iter().find(|c| 1 << c.2 == bits)
        }
        0x1000 => sys::locale_code_page(value).and_then(|page| CHARSETS.iter().find(|c| c.1 == page)),
        _ => {
            set_error(ERROR_INVALID_PARAMETER);
            return 0;
        }
    };
    let Some(&(set, page, bit)) = found.filter(|_| !out.is_null()) else { return 0 };
    // SAFETY: the caller's CHARSETINFO.
    unsafe { out.write_unaligned([set, page, 0, 0, 0, 0, 1 << bit, 0]) };
    1
}

// ------------------------------------------------- several strings ----

/// POLYTEXT, with either kind of string.
#[repr(C)]
pub struct PolyText {
    x: i32,
    y: i32,
    n: u32,
    text: *const u8,
    flags: u32,
    rect: Rect,
    dx: *const i32,
}

/// # Safety
/// `list` holds `n` POLYTEXTWs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyTextOutW(hdc: usize, list: *const PolyText, n: i32) -> i32 {
    // SAFETY: as documented.
    unsafe { poly_text(hdc, list, n, |t| units(t.text as *const u16, t.n as i32).to_vec()) }
}

/// # Safety
/// `list` holds `n` POLYTEXTAs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyTextOutA(hdc: usize, list: *const PolyText, n: i32) -> i32 {
    // SAFETY: as documented.
    unsafe { poly_text(hdc, list, n, |t| sys::to_wide(bytes(t.text, t.n as i32))) }
}

/// # Safety
/// `list` holds `n` POLYTEXTs, whose string `text` reads.
unsafe fn poly_text(hdc: usize, list: *const PolyText, n: i32, text: impl Fn(&PolyText) -> Vec<u16>) -> i32 {
    if list.is_null() {
        return i32::from(n == 0);
    }
    i32::from((0..usize::try_from(n).unwrap_or(0)).all(|i| {
        // SAFETY: as documented.
        let t = unsafe { &*list.add(i) };
        let s = text(t);
        // SAFETY: with ExtTextOut's flags the rectangle and the widths are
        // set as they are for it.
        unsafe { crate::textout::ExtTextOutW(hdc, t.x, t.y, t.flags, &t.rect, s.as_ptr(), s.len() as u32, t.dx) != 0 }
    }))
}
