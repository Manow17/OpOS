//! Fonts: the faces gdi32 knows (OpOS's own, built in, and those programs
//! add), mapping a LOGFONT to a face, realizing it at a size, and the
//! glyph cache.
//!
//! The metrics follow what Windows reports for these same font files
//! (measured by loading them privately on Windows): sizes are 16.16
//! fixed-point scales from font units to pixels — the character height
//! over the em for negative heights, the cell height over winAscent +
//! winDescent for positive ones, and |lfWidth| over xAvgCharWidth across —
//! with at least 2 pixels per em; every metric is its font-unit value
//! scaled and rounded; outlines are drawn at the whole number of pixels
//! per em. Weights up to 550 take the regular face, 551 to 611 the regular
//! face emboldened (every advance one pixel wider), 612 and over the bold
//! face when there is one. Synthetic italics slant by 0.338.

use crate::xform::{floor, round};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;
use opos_font::{Bitmap, Data, Face, Style};

static OP_SANS: &[u8] = include_bytes!("../../../desktop/fonts/OpSans-Regular.ttf");
static OP_SANS_BOLD: &[u8] = include_bytes!("../../../desktop/fonts/OpSans-Bold.ttf");
static OP_MONO: &[u8] = include_bytes!("../../../desktop/fonts/OpMono-Regular.ttf");

/// How far a synthetic italic leans: x moves right by this much per pixel
/// of height (measured from Windows's black boxes).
pub const SLANT: f64 = 0.338;
/// The most glyph pixels the cache keeps before it starts over.
const CACHE_BYTES: usize = 4 << 20;
/// The most realized fonts kept.
const MAX_REALIZED: usize = 48;

const NONANTIALIASED_QUALITY: u8 = 3;
const ANTIALIASED_QUALITY: u8 = 4;
const FIXED_PITCH: u8 = 1;
const FF_ROMAN: u8 = 0x10;
const FF_SWISS: u8 = 0x20;
const FF_MODERN: u8 = 0x30;
const TMPF_FIXED_PITCH: u8 = 1;
const TMPF_VECTOR: u8 = 2;
const TMPF_TRUETYPE: u8 = 4;

/// Windows font names and the face that stands in for them.
const SUBSTITUTES: &[(&str, &str)] = &[
    ("MS Shell Dlg", "Op Sans"),
    ("MS Shell Dlg 2", "Op Sans"),
    ("MS Sans Serif", "Op Sans"),
    ("Microsoft Sans Serif", "Op Sans"),
    ("Tahoma", "Op Sans"),
    ("Segoe UI", "Op Sans"),
    ("Segoe UI Variable", "Op Sans"),
    ("Arial", "Op Sans"),
    ("Helvetica", "Op Sans"),
    ("Verdana", "Op Sans"),
    ("Calibri", "Op Sans"),
    ("Trebuchet MS", "Op Sans"),
    ("Lucida Sans Unicode", "Op Sans"),
    ("System", "Op Sans"),
    ("Small Fonts", "Op Sans"),
    ("Times New Roman", "Op Sans"),
    ("Times", "Op Sans"),
    ("MS Serif", "Op Sans"),
    ("Georgia", "Op Sans"),
    ("Cambria", "Op Sans"),
    ("Courier New", "Op Mono"),
    ("Courier", "Op Mono"),
    ("Consolas", "Op Mono"),
    ("Lucida Console", "Op Mono"),
    ("Cascadia Mono", "Op Mono"),
    ("Cascadia Code", "Op Mono"),
    ("Fixedsys", "Op Mono"),
    ("Terminal", "Op Mono"),
];

/// A face gdi32 can draw with.
pub struct FaceRec {
    /// The family name (UTF-16), as GetTextFace gives it.
    pub family: Vec<u16>,
    pub weight: u16,
    pub italic: bool,
    pub face: Face,
    /// The files it was added from (upper case), once per AddFontResource.
    pub files: Vec<Vec<u16>>,
    /// Handles from AddFontMemResourceEx.
    pub mems: Vec<u32>,
    pub builtin: bool,
}

/// The fields of a LOGFONTW that choose and size a font.
pub struct Log {
    pub height: i32,
    pub width: i32,
    pub weight: i32,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub quality: u8,
    pub pitch: u8,
    pub face: Vec<u16>,
}

impl Log {
    pub fn of(b: &[u8; 92]) -> Log {
        let i = |o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let mut face = Vec::new();
        for k in 0..32 {
            let c = u16::from_le_bytes([b[28 + 2 * k], b[29 + 2 * k]]);
            if c == 0 {
                break;
            }
            face.push(c);
        }
        Log {
            height: i(0),
            width: i(4),
            weight: i(16),
            italic: b[20] != 0,
            underline: b[21] != 0,
            strikeout: b[22] != 0,
            quality: b[26],
            pitch: b[27],
            face,
        }
    }
}

/// Pixels per logical unit, as a DC's transform makes them.
#[derive(Clone, Copy, PartialEq)]
pub struct Zoom {
    pub x: f64,
    pub y: f64,
    /// Whether a font without an lfWidth is stretched with `x`: by a world
    /// transform. Under map modes it keeps its shape (measured).
    pub stretch: bool,
}

impl Zoom {
    pub const NONE: Zoom = Zoom { x: 1.0, y: 1.0, stretch: false };
}

/// A font realized at a size: what GetTextMetrics reports and how its
/// glyphs are drawn.
pub struct Real {
    pub id: u32,
    pub key: [u8; 92],
    pub generation: u32,
    pub zoom: Zoom,
    pub face: usize,
    /// Synthetic bold: one pixel more on every advance.
    pub emb: bool,
    /// Synthetic italic slant (0 for none).
    pub slant: f64,
    /// Font units to pixels, 16.16 fixed point, down and across.
    pub sy: i64,
    pub sx: i64,
    pub ppem: i32,
    pub ppem_x: i32,
    pub ascent: i32,
    pub descent: i32,
    pub height: i32,
    pub int_lead: i32,
    pub ext_lead: i32,
    pub ave: i32,
    pub max: i32,
    pub weight: i32,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// Underline and strikeout: top row relative to the baseline (y down)
    /// and thickness.
    pub ul: (i32, i32),
    pub so: (i32, i32),
    pub first: u16,
    pub last: u16,
    pub default: u16,
    pub brk: u16,
    pub pitch_family: u8,
    pub bilevel: bool,
    /// The samples across and down that a pixel's shade is made of, which
    /// GetCharABCWidths and GetGlyphOutline's metrics go by.
    pub samples: (i64, i64),
}

/// The pixels (first, one after the last) that a range in 1/64 pixel
/// touches with `n` samples each; at least one.
pub fn pixels((lo, hi): (i64, i64), n: i64) -> (i64, i64) {
    let first = ((lo * n + 31) >> 6).div_euclid(n);
    let last = -(-((hi * n + 32) >> 6)).div_euclid(n);
    (first, last.max(first + 1))
}

/// v / 65536 rounded half up (v a 16.16 product).
pub fn rnd16(v: i64) -> i32 {
    ((v + 0x8000) >> 16) as i32
}

fn div_round(a: i64, b: i64) -> i64 {
    if b <= 0 {
        return 0;
    }
    (2 * a + b).div_euclid(2 * b)
}

impl Real {
    pub fn scale_x(&self, v: i32) -> i32 {
        rnd16(i64::from(v) * self.sx)
    }

    pub fn scale_y(&self, v: i32) -> i32 {
        rnd16(i64::from(v) * self.sy)
    }

    /// A width in pixels in logical units.
    pub fn logical_x(&self, px: i32) -> i32 {
        round(f64::from(px) / self.zoom.x)
    }

    /// A height in pixels in logical units.
    pub fn logical_y(&self, px: i32) -> i32 {
        round(f64::from(px) / self.zoom.y)
    }

    pub fn style(&self) -> Style {
        Style {
            ppem: f64::from(self.ppem),
            ppem_x: f64::from(self.ppem_x),
            hint: true,
            embolden: if self.emb { 1.0 } else { 0.0 },
            slant: self.slant,
            bilevel: self.bilevel,
        }
    }
}

pub struct Fonts {
    pub faces: Vec<Option<FaceRec>>,
    /// Bumped whenever faces come or go (realizations go stale).
    pub generation: u32,
    real: Vec<Rc<Real>>,
    next_id: u32,
    cache: BTreeMap<(u32, u16), Rc<Bitmap>>,
    cache_bytes: usize,
    next_mem: u32,
}

fn upper(c: u16) -> u16 {
    if (u16::from(b'a')..=u16::from(b'z')).contains(&c) { c - 32 } else { c }
}

/// Case-insensitive (ASCII) equality of two UTF-16 names.
pub fn same_name(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| upper(*x) == upper(*y))
}

fn same_str(a: &[u16], b: &str) -> bool {
    a.len() == b.len() && a.iter().zip(b.bytes()).all(|(x, y)| upper(*x) == upper(u16::from(y)))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn record(face: Face, builtin: bool) -> FaceRec {
    let m = &face.font.metrics;
    let weight = if m.has_os2 && m.weight > 0 { m.weight } else if m.mac_style & 1 != 0 { 700 } else { 400 };
    let italic = if m.has_os2 { m.fs_selection & 1 != 0 } else { m.mac_style & 2 != 0 };
    FaceRec { family: wide(&face.font.family), weight, italic, face, files: Vec::new(), mems: Vec::new(), builtin }
}

impl Fonts {
    pub fn new() -> Fonts {
        let mut faces = Vec::new();
        for data in [OP_SANS, OP_SANS_BOLD, OP_MONO] {
            if let Ok(f) = Face::new(Data::Static(data)) {
                faces.push(Some(record(f, true)));
            }
        }
        Fonts { faces, generation: 1, real: Vec::new(), next_id: 1, cache: BTreeMap::new(), cache_bytes: 0, next_mem: 1 }
    }

    pub fn face(&self, i: usize) -> &Face {
        &self.faces[i].as_ref().expect("a realized font's face").face
    }

    pub fn rec(&self, i: usize) -> &FaceRec {
        self.faces[i].as_ref().expect("a realized font's face")
    }

    fn changed(&mut self) {
        self.generation += 1;
        self.real.clear();
        self.cache.clear();
        self.cache_bytes = 0;
    }

    /// Adds a font file's face (AddFontResource): 1, or 0 if it is not a
    /// font. A file that holds a face gdi32 already has (OpOS's own fonts)
    /// is only counted, for RemoveFontResource.
    pub fn add(&mut self, data: Vec<u8>, file: Option<Vec<u16>>) -> Option<u32> {
        let index = match self.faces.iter().position(|f| f.as_ref().is_some_and(|f| f.face.font.bytes() == data.as_slice())) {
            Some(i) => i,
            None => {
                let face = Face::new(Data::Owned(data)).ok()?;
                self.faces.push(Some(record(face, false)));
                self.changed();
                self.faces.len() - 1
            }
        };
        let rec = self.faces[index].as_mut()?;
        match file {
            Some(f) => {
                rec.files.push(f.iter().map(|&c| upper(c)).collect());
                Some(1)
            }
            None => {
                let h = self.next_mem;
                self.next_mem += 1;
                rec.mems.push(h);
                Some(h)
            }
        }
    }

    /// Takes back one AddFontResource of `file`; false if it was not added.
    pub fn remove_file(&mut self, file: &[u16]) -> bool {
        let f: Vec<u16> = file.iter().map(|&c| upper(c)).collect();
        for i in 0..self.faces.len() {
            let Some(rec) = self.faces[i].as_mut() else { continue };
            if let Some(k) = rec.files.iter().position(|x| *x == f) {
                rec.files.remove(k);
                self.drop_if_unused(i);
                return true;
            }
        }
        false
    }

    /// Takes back an AddFontMemResourceEx.
    pub fn remove_mem(&mut self, h: u32) -> bool {
        for i in 0..self.faces.len() {
            let Some(rec) = self.faces[i].as_mut() else { continue };
            if let Some(k) = rec.mems.iter().position(|&x| x == h) {
                rec.mems.remove(k);
                self.drop_if_unused(i);
                return true;
            }
        }
        false
    }

    fn drop_if_unused(&mut self, i: usize) {
        if let Some(rec) = &self.faces[i] {
            if !rec.builtin && rec.files.is_empty() && rec.mems.is_empty() {
                self.faces[i] = None;
                self.changed();
            }
        }
    }

    /// The family a LOGFONT's face name stands for: a face gdi32 has, a
    /// Windows font's substitute, or by pitch and family.
    fn family_for(&self, log: &Log) -> Vec<u16> {
        if !log.face.is_empty() {
            if self.faces.iter().flatten().any(|f| same_name(&f.family, &log.face)) {
                return log.face.clone();
            }
            if let Some((_, to)) = SUBSTITUTES.iter().find(|(from, _)| same_str(&log.face, from)) {
                return wide(to);
            }
        }
        if log.pitch & 3 == FIXED_PITCH || log.pitch & 0xF0 == FF_MODERN { wide("Op Mono") } else { wide("Op Sans") }
    }

    /// Which face draws a LOGFONT, and whether it is emboldened.
    fn choose(&self, log: &Log) -> Option<(usize, bool)> {
        let fam = self.family_for(log);
        let mut list: Vec<usize> =
            (0..self.faces.len()).filter(|&i| self.faces[i].as_ref().is_some_and(|f| same_name(&f.family, &fam))).collect();
        if list.is_empty() {
            let sans = wide("Op Sans");
            list = (0..self.faces.len()).filter(|&i| self.faces[i].as_ref().is_some_and(|f| same_name(&f.family, &sans))).collect();
        }
        if list.is_empty() {
            list = (0..self.faces.len()).filter(|&i| self.faces[i].is_some()).collect();
        }
        // Italic faces for italic requests, upright ones otherwise, if the
        // family has them.
        if list.iter().any(|&i| self.rec(i).italic == log.italic) {
            list.retain(|&i| self.rec(i).italic == log.italic);
        }
        let want = if log.weight <= 0 { 400 } else { log.weight.min(1000) };
        // The closest face no more than 88 heavier than asked for, else
        // the lightest.
        let pick = list
            .iter()
            .copied()
            .filter(|&i| i32::from(self.rec(i).weight) <= want + 88)
            .min_by_key(|&i| (want - i32::from(self.rec(i).weight)).abs())
            .or_else(|| list.iter().copied().min_by_key(|&i| self.rec(i).weight))?;
        let w = i32::from(self.rec(pick).weight);
        Some((pick, w <= 500 && want - w > 150))
    }

    /// The realization of LOGFONT `key`, shown `zoom` times as large
    /// (cached).
    pub fn realize(&mut self, key: &[u8; 92], zoom: Zoom) -> Option<Rc<Real>> {
        if let Some(i) = self.real.iter().position(|r| r.key == *key && r.zoom == zoom && r.generation == self.generation) {
            let r = self.real.remove(i);
            self.real.push(r.clone());
            return Some(r);
        }
        let log = Log::of(key);
        let (fi, emb) = self.choose(&log)?;
        let rec = self.rec(fi);
        let m = &rec.face.font.metrics;
        let upem = i64::from(m.units_per_em.max(16));
        let (wa, wd) = if m.has_os2 && i32::from(m.win_ascent) + i32::from(m.win_descent) > 0 {
            (i64::from(m.win_ascent), i64::from(m.win_descent))
        } else {
            (i64::from(m.ascender), -i64::from(m.descender))
        };
        // Logical units in 1/65536 pixel (never more than an unscaled size
        // can be).
        let fixed16 = |v: i64, zoom: f64| floor((v * 65536) as f64 * zoom + 0.5).min(1 << 47);
        let h = i64::from(log.height);
        let size = |zoom: f64| {
            if h < 0 {
                div_round(fixed16(-h, zoom), upem)
            } else if h == 0 {
                div_round(fixed16(16, zoom), upem)
            } else {
                div_round(fixed16(h, zoom), (wa + wd).max(1))
            }
        };
        let mut sy = size(zoom.y);
        let mut ppem = rnd16(sy * upem);
        if ppem < 2 {
            ppem = 2;
            sy = div_round(2 * 65536, upem);
        }
        let avg_units = if m.has_os2 && m.avg_char_width > 0 {
            i64::from(m.avg_char_width)
        } else {
            let f = &rec.face.font;
            let (mut sum, mut n) = (0i64, 0i64);
            for g in 0..f.num_glyphs {
                let a = i64::from(f.advance(g));
                if a > 0 {
                    sum += a;
                    n += 1;
                }
            }
            if n > 0 { sum / n } else { upem / 2 }
        };
        let sx = if log.width != 0 {
            div_round(fixed16(i64::from(log.width).abs(), zoom.x), avg_units.max(1))
        } else if zoom.stretch && zoom.x != zoom.y {
            size(zoom.x)
        } else {
            sy
        };
        let ppem_x = rnd16(sx * upem).max(1);
        let sc = |v: i64, s: i64| rnd16(v * s);
        let ascent = sc(wa, sy);
        let descent = sc(wd, sy);
        let height = ascent + descent;
        let gap = i64::from(m.line_gap) - ((wa + wd) - (i64::from(m.ascender) - i64::from(m.descender)));
        let e = i32::from(emb);
        let bw = i64::from(m.bbox[2]) - i64::from(m.bbox[0]);
        let fixed = m.fixed_pitch || (m.has_os2 && m.panose[0] == 2 && m.panose[3] == 9);
        let family = if fixed {
            FF_MODERN
        } else if m.has_os2 && m.panose[0] == 2 {
            if (11..=13).contains(&m.panose[1]) { FF_SWISS } else { FF_ROMAN }
        } else {
            FF_SWISS
        };
        let (ul_pos, ul_th) = (i64::from(m.underline_pos), i64::from(m.underline_thickness));
        let (so_pos, so_th) = if m.has_os2 && m.strikeout_size > 0 {
            (i64::from(m.strikeout_pos), i64::from(m.strikeout_size))
        } else {
            (i64::from(m.x_height.max(0)) / 2, ul_th)
        };
        let first = if m.has_os2 { m.first_char } else { 32 };
        let r = Real {
            id: self.next_id,
            key: *key,
            generation: self.generation,
            zoom,
            face: fi,
            emb,
            slant: if log.italic && !rec.italic { SLANT } else { 0.0 },
            sy,
            sx,
            ppem,
            ppem_x,
            ascent,
            descent,
            height,
            int_lead: height - ppem,
            ext_lead: sc(gap.max(0), sy),
            ave: sc(avg_units, sx) + e,
            max: sc(bw, sx) + e,
            weight: if emb { 700 } else { i32::from(rec.weight) },
            italic: log.italic || rec.italic,
            underline: log.underline,
            strikeout: log.strikeout,
            ul: (-sc(ul_pos, sy), sc(ul_th, sy).max(1)),
            so: (-sc(so_pos, sy), sc(so_th, sy).max(1)),
            first,
            last: if m.has_os2 { m.last_char } else { 0xFF },
            default: if m.has_os2 && m.default_char != 0 { m.default_char } else { first.saturating_sub(1) },
            brk: if m.has_os2 && m.break_char != 0 { m.break_char } else { 32 },
            pitch_family: family | TMPF_TRUETYPE | TMPF_VECTOR | if fixed { 0 } else { TMPF_FIXED_PITCH },
            bilevel: log.quality == NONANTIALIASED_QUALITY,
            samples: match log.quality {
                NONANTIALIASED_QUALITY => (1, 1),
                ANTIALIASED_QUALITY => (4, 4),
                // ClearType's (measured: right for 9 of 10 glyphs and more).
                _ => (6, 5),
            },
        };
        self.next_id += 1;
        let r = Rc::new(r);
        if self.real.len() >= MAX_REALIZED {
            let old = self.real.remove(0);
            self.cache.retain(|k, _| k.0 != old.id);
        }
        self.real.push(r.clone());
        Some(r)
    }

    /// Glyph `gid` of a realized font, rasterized (cached).
    pub fn glyph(&mut self, r: &Real, gid: u16) -> Rc<Bitmap> {
        if let Some(b) = self.cache.get(&(r.id, gid)) {
            return b.clone();
        }
        let b = Rc::new(self.face(r.face).render(gid, &r.style()));
        let size = b.data.len() + 64;
        if self.cache_bytes + size > CACHE_BYTES {
            self.cache.clear();
            self.cache_bytes = 0;
        }
        self.cache_bytes += size;
        self.cache.insert((r.id, gid), b.clone());
        b
    }

    /// The glyph a character is drawn with (0, the missing glyph, if the
    /// font has none).
    pub fn gid(&self, r: &Real, ch: u16) -> u16 {
        self.face(r.face).font.glyph_index(u32::from(ch))
    }

    /// A glyph's advance in pixels.
    pub fn advance(&self, r: &Real, gid: u16) -> i32 {
        r.scale_x(i32::from(self.face(r.face).font.advance(gid))) + i32::from(r.emb)
    }

    /// GetCharABCWidths for a glyph: from the control box of its outline
    /// at the whole pixel size (slanted for synthetic italics), each side
    /// on the pixel one of whose samples it reaches; at least one pixel wide.
    pub fn abc(&self, r: &Real, gid: u16) -> (i32, u32, i32) {
        let face = self.face(r.face);
        let upem = face.upem();
        let (sx, sy) = (f64::from(r.ppem_x) / upem, f64::from(r.ppem) / upem);
        let o = face.font.outline(gid, Some(sy));
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        for p in o.points() {
            let x = p.x * sx + r.slant * p.y * sy;
            let v = floor(x * 64.0 + 0.5);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let (left, right) = if lo > hi { (0, 1) } else { pixels((lo, hi), r.samples.0) };
        let adv = self.advance(r, gid);
        let mut b = (right - left) as i32;
        let a = left as i32;
        let c = adv - a - b;
        if r.emb {
            b += 1;
            return (a, b as u32, c - 1);
        }
        (a, b as u32, c)
    }
}
