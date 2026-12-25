//! Font enumeration: EnumFontFamiliesEx and EnumFontFamilies (W and A).
//!
//! Measured on Windows 11 with OpOS's fonts loaded privately
//! (win/tests/c/fontenum.c):
//!
//! * A face name enumerates each face of that family (each style), once
//!   for every character set its OS/2 code page bits cover (DEFAULT_CHARSET)
//!   or for the one asked for, if it covers it. No face name enumerates each
//!   family once (its first face and character set).
//! * The callback gets ENUMLOGFONTEX (the full name, the style and the
//!   character set's script name; EnumFontFamilies leaves the script
//!   empty) and NEWTEXTMETRICEX of the face realized at the cell height of
//!   a 32-pixel em (a positive height): the LOGFONT has that height and the
//!   OS/2 average width at 32 pixels per em, OUT_STROKE_PRECIS,
//!   CLIP_STROKE_PRECIS and DRAFT_QUALITY; ntmFlags NTM_ITALIC, NTM_BOLD or
//!   NTM_REGULAR, the em, cell (winAscent + winDescent) and OS/2 average
//!   width in font units, and the font signature. The type is
//!   TRUETYPE_FONTTYPE.
//! * The answer is the last callback's (0 stops), or 1 when none was
//!   called.

use crate::font::{same_name, Real};
use crate::state::*;
use alloc::rc::Rc;
use alloc::vec::Vec;

const DEFAULT_CHARSET: u8 = 1;
const TRUETYPE_FONTTYPE: u32 = 4;
const NTM_ITALIC: u32 = 0x1;
const NTM_BOLD: u32 = 0x20;
const NTM_REGULAR: u32 = 0x40;

/// The code page bits of OS/2's ulCodePageRange1, their character sets
/// and the names Windows gives their scripts.
const CHARSETS: &[(u32, u8, &str)] = &[
    (0, 0, "Western"),
    (1, 238, "Central European"),
    (2, 204, "Cyrillic"),
    (3, 161, "Greek"),
    (4, 162, "Turkish"),
    (5, 177, "Hebrew"),
    (6, 178, "Arabic"),
    (7, 186, "Baltic"),
    (8, 163, "Vietnamese"),
    (16, 222, "Thai"),
    (17, 128, "Japanese"),
    (18, 134, "CHINESE_GB2312"),
    (19, 129, "Hangul"),
    (20, 136, "CHINESE_BIG5"),
    (21, 130, "Hangul(Johab)"),
    (31, 2, "Symbol"),
];

/// One callback's worth: the face's names, metrics and character set.
struct Entry {
    face: Vec<u16>,
    full: Vec<u16>,
    style: Vec<u16>,
    script: &'static str,
    charset: u8,
    real: Rc<Real>,
    flags: u32,
    em: u32,
    cell: u32,
    avg: u32,
    usb: [u32; 4],
    csb: [u32; 2],
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn be32(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The character sets a face covers, in Windows's order.
fn charsets(csb: u32) -> Vec<(u8, &'static str)> {
    let v: Vec<(u8, &'static str)> = CHARSETS.iter().filter(|(bit, _, _)| csb & (1 << bit) != 0).map(|&(_, cs, n)| (cs, n)).collect();
    if v.is_empty() { alloc::vec![(0, "Western")] } else { v }
}

/// The enumeration of family `face` (empty: every family) in character set
/// `charset`; `per_style` lists each face of a family, `script` names the
/// character sets.
fn entries(face: &[u16], charset: u8, script: bool) -> Vec<Entry> {
    with(|g| {
        // The faces first (what each needs to be realized), then their
        // realizations.
        let mut found = Vec::new();
        {
            let fonts = g.fonts();
            let mut families: Vec<Vec<u16>> = Vec::new();
            for rec in fonts.faces.iter().flatten() {
                if !face.is_empty() && !same_name(&rec.family, face) {
                    continue;
                }
                let first_of_family = !families.iter().any(|f| same_name(f, &rec.family));
                if face.is_empty() && !first_of_family {
                    continue;
                }
                if first_of_family {
                    families.push(rec.family.clone());
                }
                let m = &rec.face.font.metrics;
                let mut sets = charsets(m.code_pages[0]);
                if charset != DEFAULT_CHARSET {
                    sets.retain(|(cs, _)| *cs == charset);
                } else if face.is_empty() {
                    sets.truncate(1);
                }
                if sets.is_empty() {
                    continue;
                }
                let bytes = rec.face.font.bytes();
                let os2 = rec.face.font.tables.iter().find(|(t, _)| t == b"OS/2").map(|x| x.1.off);
                let usb = os2.map_or([0; 4], |o| [be32(bytes, o + 42), be32(bytes, o + 46), be32(bytes, o + 50), be32(bytes, o + 54)]);
                let flags = if rec.italic {
                    NTM_ITALIC
                } else if rec.weight >= 600 {
                    NTM_BOLD
                } else {
                    NTM_REGULAR
                };
                found.push((
                    rec.family.clone(),
                    wide(&rec.face.font.full_name),
                    wide(&rec.face.font.subfamily),
                    sets,
                    flags,
                    (u32::from(m.units_per_em), u32::from(m.win_ascent) + u32::from(m.win_descent), m.avg_char_width.max(0) as u32),
                    usb,
                    m.code_pages,
                    (rec.weight, rec.italic),
                ));
            }
        }
        let mut out = Vec::new();
        for (family, full, style, sets, flags, (em, cell, avg), usb, csb, (weight, italic)) in found {
            // The face at the cell height of a 32-pixel em.
            let cell_px = ((cell * 32 + em / 2) / em.max(1)) as i32;
            let mut key = [0u8; 92];
            key[0..4].copy_from_slice(&cell_px.to_le_bytes());
            key[16..20].copy_from_slice(&i32::from(weight).to_le_bytes());
            key[20] = u8::from(italic);
            key[26] = 3; // NONANTIALIASED_QUALITY
            for (k, &c) in family.iter().take(31).enumerate() {
                key[28 + 2 * k..30 + 2 * k].copy_from_slice(&c.to_le_bytes());
            }
            let Some(real) = g.fonts().realize(&key, crate::font::Zoom::NONE) else { continue };
            for (cs, name) in sets {
                out.push(Entry {
                    face: family.clone(),
                    full: full.clone(),
                    style: style.clone(),
                    script: if script { name } else { "" },
                    charset: cs,
                    real: real.clone(),
                    flags,
                    em,
                    cell,
                    avg,
                    usb,
                    csb,
                });
            }
        }
        out
    })
}

fn put32(b: &mut [u8], o: usize, v: i32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_wide(b: &mut [u8], o: usize, max: usize, s: &[u16]) {
    for (k, &c) in s.iter().take(max - 1).enumerate() {
        b[o + 2 * k..o + 2 * k + 2].copy_from_slice(&c.to_le_bytes());
    }
}

fn put_ansi(b: &mut [u8], o: usize, max: usize, s: &[u16]) {
    let a = crate::sys::to_ansi(s);
    for (k, &c) in a.iter().take(max - 1).enumerate() {
        b[o + k] = c;
    }
}

fn flag(on: bool) -> u8 {
    if on { 255 } else { 0 }
}

/// The LOGFONT fields both kinds share (before the face name).
fn logfont_head(b: &mut [u8], e: &Entry) {
    let r = &e.real;
    put32(b, 0, r.height);
    put32(b, 4, ((e.avg * 32 + e.em / 2) / e.em.max(1)) as i32);
    put32(b, 16, r.weight);
    b[20] = flag(r.italic);
    b[23] = e.charset;
    b[24] = 3; // OUT_STROKE_PRECIS
    b[25] = 2; // CLIP_STROKE_PRECIS
    b[26] = 1; // DRAFT_QUALITY
    let pitch = if r.pitch_family & 1 != 0 { 2 } else { 1 };
    b[27] = (r.pitch_family & 0xF0) | pitch;
}

/// The TEXTMETRIC fields both kinds share (the 44 bytes of LONGs).
fn tm_head(b: &mut [u8], r: &Real) {
    for (k, v) in [r.height, r.ascent, r.descent, r.int_lead, r.ext_lead, r.ave, r.max, r.weight, 0, 96, 96].iter().enumerate() {
        put32(b, 4 * k, *v);
    }
}

/// The tail of NEWTEXTMETRICEX at `o`: ntmFlags... and the signature.
fn ntm_tail(b: &mut [u8], o: usize, e: &Entry) {
    put_u32(b, o, e.flags);
    put_u32(b, o + 4, e.em);
    put_u32(b, o + 8, e.cell);
    put_u32(b, o + 12, e.avg);
    for k in 0..4 {
        put_u32(b, o + 16 + 4 * k, e.usb[k]);
    }
    put_u32(b, o + 32, e.csb[0]);
    put_u32(b, o + 36, e.csb[1]);
}

/// ENUMLOGFONTEXW (348 bytes) and NEWTEXTMETRICEXW (100).
fn wide_entry(e: &Entry) -> ([u8; 348], [u8; 100]) {
    let mut lf = [0u8; 348];
    logfont_head(&mut lf, e);
    put_wide(&mut lf, 28, 32, &e.face);
    put_wide(&mut lf, 92, 64, &e.full);
    put_wide(&mut lf, 220, 32, &e.style);
    put_wide(&mut lf, 284, 32, &wide(e.script));
    let mut tm = [0u8; 100];
    let r = &e.real;
    tm_head(&mut tm, r);
    for (k, v) in [r.first, r.last, r.default, r.brk].iter().enumerate() {
        tm[44 + 2 * k..46 + 2 * k].copy_from_slice(&v.to_le_bytes());
    }
    tm[52] = flag(r.italic);
    tm[53] = flag(r.underline);
    tm[54] = flag(r.strikeout);
    tm[55] = r.pitch_family;
    tm[56] = e.charset;
    ntm_tail(&mut tm, 60, e);
    (lf, tm)
}

/// ENUMLOGFONTEXA (188 bytes) and NEWTEXTMETRICEXA (96).
fn ansi_entry(e: &Entry) -> ([u8; 188], [u8; 96]) {
    let mut lf = [0u8; 188];
    logfont_head(&mut lf, e);
    put_ansi(&mut lf, 28, 32, &e.face);
    put_ansi(&mut lf, 60, 64, &e.full);
    put_ansi(&mut lf, 124, 32, &e.style);
    put_ansi(&mut lf, 156, 32, &wide(e.script));
    let mut tm = [0u8; 96];
    let r = &e.real;
    tm_head(&mut tm, r);
    // As GetTextMetricsA gives them.
    tm[44] = r.first.saturating_sub(2).min(255) as u8;
    tm[45] = r.last.min(255) as u8;
    tm[46] = r.default.min(255) as u8;
    tm[47] = r.brk.min(255) as u8;
    tm[48] = flag(r.italic);
    tm[49] = flag(r.underline);
    tm[50] = flag(r.strikeout);
    tm[51] = r.pitch_family;
    tm[52] = e.charset;
    ntm_tail(&mut tm, 56, e);
    (lf, tm)
}

type Proc = unsafe extern "system" fn(*const u8, *const u8, u32, isize) -> i32;

fn run(list: &[Entry], proc_: usize, lp: isize, ansi: bool) -> i32 {
    if proc_ == 0 {
        return 0;
    }
    // SAFETY: the caller's callback (FONTENUMPROC).
    let f: Proc = unsafe { core::mem::transmute::<usize, Proc>(proc_) };
    let mut r = 1;
    for e in list {
        r = if ansi {
            let (lf, tm) = ansi_entry(e);
            // SAFETY: valid structures for the callback.
            unsafe { f(lf.as_ptr(), tm.as_ptr(), TRUETYPE_FONTTYPE, lp) }
        } else {
            let (lf, tm) = wide_entry(e);
            // SAFETY: as above.
            unsafe { f(lf.as_ptr(), tm.as_ptr(), TRUETYPE_FONTTYPE, lp) }
        };
        if r == 0 {
            break;
        }
    }
    r
}

/// A wide string of at most `max` units (to its NUL).
///
/// # Safety
/// `p` is null or holds a terminated string or `max` units.
unsafe fn wide_z(p: *const u16, max: usize) -> Vec<u16> {
    let mut v = Vec::new();
    if p.is_null() {
        return v;
    }
    for k in 0..max {
        // SAFETY: as documented.
        let c = unsafe { p.add(k).read_unaligned() };
        if c == 0 {
            break;
        }
        v.push(c);
    }
    v
}

/// # Safety
/// As for [`wide_z`], in bytes.
unsafe fn ansi_z(p: *const u8, max: usize) -> Vec<u16> {
    let mut v: Vec<u8> = Vec::new();
    if p.is_null() {
        return Vec::new();
    }
    for k in 0..max {
        // SAFETY: as documented.
        let c = unsafe { p.add(k).read() };
        if c == 0 {
            break;
        }
        v.push(c);
    }
    crate::sys::to_wide(&v)
}

/// # Safety
/// `lf` points at a LOGFONTW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesExW(_hdc: usize, lf: *const u8, proc_: usize, lp: isize, _flags: u32) -> i32 {
    if lf.is_null() {
        return 0;
    }
    // SAFETY: the caller's LOGFONTW.
    let (charset, face) = unsafe { (lf.add(23).read(), wide_z(lf.add(28) as *const u16, 32)) };
    run(&entries(&face, charset, true), proc_, lp, false)
}

/// # Safety
/// `lf` points at a LOGFONTA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesExA(_hdc: usize, lf: *const u8, proc_: usize, lp: isize, _flags: u32) -> i32 {
    if lf.is_null() {
        return 0;
    }
    // SAFETY: the caller's LOGFONTA.
    let (charset, face) = unsafe { (lf.add(23).read(), ansi_z(lf.add(28), 32)) };
    run(&entries(&face, charset, true), proc_, lp, true)
}

/// EnumFontFamilies: every style of one family, or each family once, in
/// its first character set and without script names.
fn families(face: &[u16]) -> Vec<Entry> {
    let mut list = entries(face, DEFAULT_CHARSET, false);
    // One character set per face.
    let mut seen: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
    list.retain(|e| {
        let k = (e.face.clone(), e.style.clone());
        if seen.contains(&k) {
            return false;
        }
        seen.push(k);
        true
    });
    list
}

/// # Safety
/// `face` is null or a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesW(_hdc: usize, face: *const u16, proc_: usize, lp: isize) -> i32 {
    // SAFETY: as documented.
    let face = unsafe { wide_z(face, 32) };
    run(&families(&face), proc_, lp, false)
}

/// # Safety
/// `face` is null or a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesA(_hdc: usize, face: *const u8, proc_: usize, lp: isize) -> i32 {
    // SAFETY: as documented.
    let face = unsafe { ansi_z(face, 32) };
    run(&families(&face), proc_, lp, true)
}
