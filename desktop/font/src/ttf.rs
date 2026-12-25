//! Reading TrueType fonts, from the OpenType specification: the table
//! directory, `head`, `hhea`, `maxp`, `hmtx`, `cmap` (formats 0, 4, 6 and
//! 12), `loca` and `glyf` (simple and composite glyphs), `name`, `OS/2` and
//! `post`.
//!
//! Every read is bounds-checked: a damaged or hostile file (fonts come from
//! programs too, through AddFontResource) gives an error or an empty
//! glyph, never a panic. Fonts with CFF outlines (`OTTO`) and collections
//! are refused.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a TrueType font (or cut short where the header should be).
    NotTrueType,
    /// A table the reader needs is missing or too short.
    MissingTable([u8; 4]),
    /// A table's contents make no sense.
    Damaged,
}

/// Where a font's bytes live.
pub enum Data {
    Static(&'static [u8]),
    Owned(Vec<u8>),
}

impl Data {
    #[inline]
    pub fn bytes(&self) -> &[u8] {
        match self {
            Data::Static(b) => b,
            Data::Owned(v) => v,
        }
    }
}

#[inline]
fn u8_at(d: &[u8], at: usize) -> Option<u8> {
    d.get(at).copied()
}

#[inline]
fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    let b = d.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

#[inline]
fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    u16_at(d, at).map(|v| v as i16)
}

#[inline]
fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// A table's place in the file.
#[derive(Clone, Copy, Default, Debug)]
pub struct Span {
    pub off: usize,
    pub len: usize,
}

/// The font-wide numbers, in font units.
#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub units_per_em: u16,
    pub bbox: [i16; 4],
    pub mac_style: u16,
    /// hhea
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub advance_max: u16,
    /// OS/2 (zero when the font has none)
    pub has_os2: bool,
    pub avg_char_width: i16,
    pub weight: u16,
    pub width_class: u16,
    pub fs_type: u16,
    pub family_class: i16,
    pub panose: [u8; 10],
    pub vendor: [u8; 4],
    pub fs_selection: u16,
    pub first_char: u16,
    pub last_char: u16,
    pub typo_ascender: i16,
    pub typo_descender: i16,
    pub typo_line_gap: i16,
    pub win_ascent: u16,
    pub win_descent: u16,
    pub code_pages: [u32; 2],
    pub x_height: i16,
    pub cap_height: i16,
    pub default_char: u16,
    pub break_char: u16,
    pub strikeout_size: i16,
    pub strikeout_pos: i16,
    pub sub_size: [i16; 2],
    pub sub_offset: [i16; 2],
    pub sup_size: [i16; 2],
    pub sup_offset: [i16; 2],
    /// post
    pub italic_angle: i32,
    pub underline_pos: i16,
    pub underline_thickness: i16,
    pub fixed_pitch: bool,
}

/// A point of an outline in font units (composites may make it fractional).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub on: bool,
}

/// A glyph's outline: closed contours of on- and off-curve points
/// (quadratic B-splines), y up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub contours: Vec<Vec<Point>>,
}

impl Outline {
    pub fn points(&self) -> impl Iterator<Item = &Point> {
        self.contours.iter().flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.contours.iter().all(|c| c.is_empty())
    }

    /// The bounds `(x0, y0, x1, y1)` of all points.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut it = self.points();
        let p = it.next()?;
        let mut b = (p.x, p.y, p.x, p.y);
        for p in it {
            b = (b.0.min(p.x), b.1.min(p.y), b.2.max(p.x), b.3.max(p.y));
        }
        Some(b)
    }

    /// Calls `seg` with each piece of each contour: `(a, None, b)` for a
    /// line, `(a, Some(c), b)` for a quadratic curve with control point c
    /// (the implied on-curve points between two off-curve points made).
    pub fn walk(&self, mut seg: impl FnMut((f64, f64), Option<(f64, f64)>, (f64, f64))) {
        for c in &self.contours {
            let n = c.len();
            if n < 2 {
                continue;
            }
            let mid = |a: &Point, b: &Point| ((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
            // Start at an on-curve point, or between the first two
            // off-curve points if there is none.
            let (start, first, count) = match c.iter().position(|p| p.on) {
                Some(i) => ((c[i].x, c[i].y), i, n - 1),
                None => (mid(&c[0], &c[1]), 0, n),
            };
            let mut cur = start;
            let mut ctrl: Option<(f64, f64)> = None;
            for k in 0..count {
                let p = c[(first + 1 + k) % n];
                if p.on {
                    match ctrl.take() {
                        Some(q) => seg(cur, Some(q), (p.x, p.y)),
                        None => seg(cur, None, (p.x, p.y)),
                    }
                    cur = (p.x, p.y);
                } else {
                    if let Some(q) = ctrl {
                        let m = ((q.0 + p.x) * 0.5, (q.1 + p.y) * 0.5);
                        seg(cur, Some(q), m);
                        cur = m;
                    }
                    ctrl = Some((p.x, p.y));
                }
            }
            match ctrl {
                Some(q) => seg(cur, Some(q), start),
                None => seg(cur, None, start),
            }
        }
    }
}

/// A parsed TrueType font.
pub struct Font {
    data: Data,
    pub tables: Vec<([u8; 4], Span)>,
    pub metrics: Metrics,
    pub num_glyphs: u16,
    num_hmetrics: u16,
    loca_long: bool,
    loca: Span,
    glyf: Span,
    hmtx: Span,
    /// The cmap subtable used: offset of the subtable and its format.
    cmap: Option<(usize, u16)>,
    /// A symbol font (cmap 3,0): characters 0x20-0xFF are looked up at
    /// 0xF020-0xF0FF.
    pub symbol: bool,
    pub family: String,
    pub subfamily: String,
    pub full_name: String,
    /// The name that tells it from every other font.
    pub unique_name: String,
}

const MAX_DEPTH: u32 = 8;
const MAX_POINTS: usize = 0x10000;
/// The most components (at every level together) one glyph's outline
/// takes: composites of composites can otherwise multiply into billions
/// of empty components (a hostile font hung whoever measured it).
const MAX_COMPONENTS: u32 = 4096;

impl Font {
    pub fn parse(data: Data) -> Result<Font, Error> {
        let d = data.bytes();
        let version = u32_at(d, 0).ok_or(Error::NotTrueType)?;
        if version != 0x0001_0000 && version != u32::from_be_bytes(*b"true") {
            return Err(Error::NotTrueType);
        }
        let n = usize::from(u16_at(d, 4).ok_or(Error::NotTrueType)?);
        let mut tables = Vec::with_capacity(n);
        for i in 0..n {
            let r = 12 + 16 * i;
            let tag = d.get(r..r + 4).ok_or(Error::NotTrueType)?;
            let off = u32_at(d, r + 8).ok_or(Error::NotTrueType)? as usize;
            let len = u32_at(d, r + 12).ok_or(Error::NotTrueType)? as usize;
            if off.checked_add(len).is_none_or(|e| e > d.len()) {
                return Err(Error::Damaged);
            }
            tables.push(([tag[0], tag[1], tag[2], tag[3]], Span { off, len }));
        }
        let find = |t: &[u8; 4], min: usize| -> Result<Span, Error> {
            tables.iter().find(|(tag, _)| tag == t).map(|x| x.1).filter(|s| s.len >= min).ok_or(Error::MissingTable(*t))
        };
        let head = find(b"head", 54)?;
        let hhea = find(b"hhea", 36)?;
        let maxp = find(b"maxp", 6)?;
        let hmtx = find(b"hmtx", 0)?;
        let loca = find(b"loca", 0)?;
        let glyf = find(b"glyf", 0)?;
        let h = |s: Span, at: usize| i16_at(d, s.off + at).unwrap_or(0);
        let hu = |s: Span, at: usize| u16_at(d, s.off + at).unwrap_or(0);
        let mut m = Metrics {
            units_per_em: hu(head, 18),
            bbox: [h(head, 36), h(head, 38), h(head, 40), h(head, 42)],
            mac_style: hu(head, 44),
            ascender: h(hhea, 4),
            descender: h(hhea, 6),
            line_gap: h(hhea, 8),
            advance_max: hu(hhea, 10),
            ..Metrics::default()
        };
        if !(16..=16384).contains(&m.units_per_em) {
            return Err(Error::Damaged);
        }
        let loca_long = h(head, 50) != 0;
        let num_glyphs = hu(maxp, 4);
        let num_hmetrics = hu(hhea, 34);
        if num_glyphs == 0 || num_hmetrics == 0 || num_hmetrics > num_glyphs {
            return Err(Error::Damaged);
        }
        if hmtx.len < 4 * usize::from(num_hmetrics) {
            return Err(Error::MissingTable(*b"hmtx"));
        }
        let entries = usize::from(num_glyphs) + 1;
        if loca.len < entries * if loca_long { 4 } else { 2 } {
            return Err(Error::MissingTable(*b"loca"));
        }
        if let Ok(os2) = find(b"OS/2", 78) {
            let v = hu(os2, 0);
            m.has_os2 = true;
            m.avg_char_width = h(os2, 2);
            m.weight = hu(os2, 4);
            m.width_class = hu(os2, 6);
            m.fs_type = hu(os2, 8);
            m.sub_size = [h(os2, 10), h(os2, 12)];
            m.sub_offset = [h(os2, 14), h(os2, 16)];
            m.sup_size = [h(os2, 18), h(os2, 20)];
            m.sup_offset = [h(os2, 22), h(os2, 24)];
            m.strikeout_size = h(os2, 26);
            m.strikeout_pos = h(os2, 28);
            m.family_class = h(os2, 30);
            for i in 0..10 {
                m.panose[i] = u8_at(d, os2.off + 32 + i).unwrap_or(0);
            }
            for i in 0..4 {
                m.vendor[i] = u8_at(d, os2.off + 58 + i).unwrap_or(0);
            }
            m.fs_selection = hu(os2, 62);
            m.first_char = hu(os2, 64);
            m.last_char = hu(os2, 66);
            m.typo_ascender = h(os2, 68);
            m.typo_descender = h(os2, 70);
            m.typo_line_gap = h(os2, 72);
            m.win_ascent = hu(os2, 74);
            m.win_descent = hu(os2, 76);
            if v >= 1 && os2.len >= 86 {
                m.code_pages = [u32_at(d, os2.off + 78).unwrap_or(0), u32_at(d, os2.off + 82).unwrap_or(0)];
            }
            if v >= 2 && os2.len >= 96 {
                m.x_height = h(os2, 86);
                m.cap_height = h(os2, 88);
                m.default_char = hu(os2, 90);
                m.break_char = hu(os2, 92);
            }
        } else {
            // No OS/2: what Windows falls back to (hhea's extents).
            m.win_ascent = m.ascender.max(0) as u16;
            m.win_descent = (-i32::from(m.descender)).max(0) as u16;
            m.weight = if m.mac_style & 1 != 0 { 700 } else { 400 };
            m.break_char = 0x20;
        }
        if let Ok(post) = find(b"post", 32) {
            m.italic_angle = u32_at(d, post.off + 4).unwrap_or(0) as i32;
            m.underline_pos = h(post, 8);
            m.underline_thickness = h(post, 10);
            m.fixed_pitch = u32_at(d, post.off + 12).unwrap_or(0) != 0;
        }
        let mut f = Font {
            data: Data::Static(&[]),
            tables,
            metrics: m,
            num_glyphs,
            num_hmetrics,
            loca_long,
            loca,
            glyf,
            hmtx,
            cmap: None,
            symbol: false,
            family: String::new(),
            subfamily: String::new(),
            full_name: String::new(),
            unique_name: String::new(),
        };
        f.data = data;
        f.pick_cmap();
        f.read_names();
        Ok(f)
    }

    pub fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }

    /// A table's bytes.
    pub fn table(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        let s = self.tables.iter().find(|(t, _)| t == tag)?.1;
        self.bytes().get(s.off..s.off + s.len)
    }

    fn pick_cmap(&mut self) {
        let Some(t) = self.tables.iter().find(|(t, _)| t == b"cmap").map(|x| x.1) else { return };
        let d = self.data.bytes();
        let n = usize::from(u16_at(d, t.off + 2).unwrap_or(0));
        // Preference: full Unicode (3,10 or 0,4/0,6 format 12), the BMP
        // (3,1 or 0,x), symbol (3,0), Mac Roman (1,0).
        let mut best: Option<(u32, usize, u16, bool)> = None;
        for i in 0..n {
            let r = t.off + 4 + 8 * i;
            let (Some(pid), Some(eid), Some(off)) = (u16_at(d, r), u16_at(d, r + 2), u32_at(d, r + 4)) else { break };
            let sub = t.off + off as usize;
            let Some(format) = u16_at(d, sub) else { continue };
            if !matches!(format, 0 | 4 | 6 | 12) {
                continue;
            }
            let rank = match (pid, eid, format) {
                (3, 10, 12) | (0, 4, 12) | (0, 6, 12) => 6,
                (3, 1, _) => 5,
                (0, _, _) => 4,
                (3, 0, _) => 3,
                (1, 0, _) => 1,
                _ => 0,
            };
            if rank > 0 && best.is_none_or(|b| rank > b.0) {
                best = Some((rank, sub, format, pid == 3 && eid == 0));
            }
        }
        if let Some((_, sub, format, symbol)) = best {
            self.cmap = Some((sub, format));
            self.symbol = symbol;
        }
    }

    fn read_names(&mut self) {
        let Some(t) = self.tables.iter().find(|(t, _)| t == b"name").map(|x| x.1) else { return };
        let d = self.data.bytes();
        let count = usize::from(u16_at(d, t.off + 2).unwrap_or(0));
        let strings = t.off + usize::from(u16_at(d, t.off + 4).unwrap_or(0));
        let mut found: [(u32, String); 4] = [const { (0, String::new()) }; 4];
        for i in 0..count {
            let r = t.off + 6 + 12 * i;
            let (Some(pid), Some(eid), Some(lang), Some(id), Some(len), Some(off)) =
                (u16_at(d, r), u16_at(d, r + 2), u16_at(d, r + 4), u16_at(d, r + 6), u16_at(d, r + 8), u16_at(d, r + 10))
            else {
                break;
            };
            let slot = match id {
                1 => 0,
                2 => 1,
                4 => 2,
                3 => 3,
                _ => continue,
            };
            let rank = match (pid, eid, lang) {
                (3, 1 | 0 | 10, 0x409) => 4,
                (3, 1 | 0 | 10, _) => 3,
                (0, _, _) => 2,
                (1, 0, _) => 1,
                _ => 0,
            };
            if rank <= found[slot].0 {
                continue;
            }
            let start = strings + usize::from(off);
            let Some(b) = d.get(start..start + usize::from(len)) else { continue };
            let s: String = if pid == 1 {
                b.iter().map(|&c| if c < 0x80 { c as char } else { '?' }).collect()
            } else {
                char::decode_utf16(b.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]]))).map(|c| c.unwrap_or('?')).collect()
            };
            found[slot] = (rank, s);
        }
        let [a, b, c, d] = found;
        self.family = a.1;
        self.subfamily = b.1;
        self.full_name = c.1;
        self.unique_name = d.1;
    }

    /// The glyph for a character (0, the missing glyph, if none).
    pub fn glyph_index(&self, ch: u32) -> u16 {
        let g = self.lookup(ch);
        if g == 0 && self.symbol && ch < 0x100 {
            return self.lookup(0xF000 + ch);
        }
        g
    }

    fn lookup(&self, ch: u32) -> u16 {
        let Some((sub, format)) = self.cmap else { return 0 };
        let d = self.data.bytes();
        let g = match format {
            0 => {
                if ch < 256 {
                    u8_at(d, sub + 6 + ch as usize).map(u16::from)
                } else {
                    None
                }
            }
            4 => cmap4(d, sub, ch),
            6 => {
                let first = u32::from(u16_at(d, sub + 6).unwrap_or(0));
                let count = u32::from(u16_at(d, sub + 8).unwrap_or(0));
                if ch >= first && ch - first < count { u16_at(d, sub + 10 + 2 * (ch - first) as usize) } else { None }
            }
            12 => cmap12(d, sub, ch),
            _ => None,
        };
        g.filter(|&g| g < self.num_glyphs).unwrap_or(0)
    }

    /// A glyph's advance width and left side bearing (font units).
    pub fn h_metrics(&self, gid: u16) -> (u16, i16) {
        let d = self.data.bytes();
        let nh = usize::from(self.num_hmetrics);
        let g = usize::from(gid.min(self.num_glyphs.saturating_sub(1)));
        if g < nh {
            let r = self.hmtx.off + 4 * g;
            (u16_at(d, r).unwrap_or(0), i16_at(d, r + 2).unwrap_or(0))
        } else {
            let adv = u16_at(d, self.hmtx.off + 4 * (nh - 1)).unwrap_or(0);
            let lsb_at = self.hmtx.off + 4 * nh + 2 * (g - nh);
            let lsb = if lsb_at + 2 <= self.hmtx.off + self.hmtx.len { i16_at(d, lsb_at).unwrap_or(0) } else { 0 };
            (adv, lsb)
        }
    }

    pub fn advance(&self, gid: u16) -> u16 {
        self.h_metrics(gid).0
    }

    /// The bytes of glyph `gid` in `glyf` (empty for a glyph with no
    /// outline).
    fn glyph_data(&self, gid: u16) -> Option<&[u8]> {
        if gid >= self.num_glyphs {
            return None;
        }
        let d = self.data.bytes();
        let i = usize::from(gid);
        let (a, b) = if self.loca_long {
            (u32_at(d, self.loca.off + 4 * i)? as usize, u32_at(d, self.loca.off + 4 * i + 4)? as usize)
        } else {
            (usize::from(u16_at(d, self.loca.off + 2 * i)?) * 2, usize::from(u16_at(d, self.loca.off + 2 * i + 2)?) * 2)
        };
        if b < a || b > self.glyf.len {
            return None;
        }
        d.get(self.glyf.off + a..self.glyf.off + b)
    }

    /// The glyph's outline in font units. `round`: the scale (pixels per
    /// font unit) at which components with ROUND_XY_TO_GRID put their
    /// offsets on whole pixels.
    pub fn outline(&self, gid: u16, round: Option<f64>) -> Outline {
        let mut o = Outline::default();
        let mut budget = MAX_COMPONENTS;
        if self.add_glyph(gid, &mut o, 0, round, &mut budget).is_none() {
            return Outline::default();
        }
        o
    }

    /// The bounding box a glyph's header gives (font units).
    pub fn glyph_box(&self, gid: u16) -> Option<[i16; 4]> {
        let g = self.glyph_data(gid)?;
        if g.len() < 10 {
            return None;
        }
        Some([i16_at(g, 2)?, i16_at(g, 4)?, i16_at(g, 6)?, i16_at(g, 8)?])
    }

    fn add_glyph(&self, gid: u16, o: &mut Outline, depth: u32, round: Option<f64>, budget: &mut u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        *budget = budget.checked_sub(1)?;
        let g = self.glyph_data(gid)?;
        if g.is_empty() {
            return Some(());
        }
        let n = i16_at(g, 0)?;
        if n >= 0 {
            return simple(g, n as usize, o);
        }
        // A composite: components one after the other.
        let mut at = 10;
        loop {
            let flags = u16_at(g, at)?;
            let comp = u16_at(g, at + 2)?;
            at += 4;
            let (a1, a2): (i32, i32);
            let xy = flags & 2 != 0;
            if flags & 1 != 0 {
                if xy {
                    (a1, a2) = (i32::from(i16_at(g, at)?), i32::from(i16_at(g, at + 2)?));
                } else {
                    (a1, a2) = (i32::from(u16_at(g, at)?), i32::from(u16_at(g, at + 2)?));
                }
                at += 4;
            } else {
                if xy {
                    (a1, a2) = (i32::from(u8_at(g, at)? as i8), i32::from(u8_at(g, at + 1)? as i8));
                } else {
                    (a1, a2) = (i32::from(u8_at(g, at)?), i32::from(u8_at(g, at + 1)?));
                }
                at += 2;
            }
            let f2 = |v: i16| f64::from(v) / 16384.0;
            let (mut a, mut b, mut c, mut dd) = (1.0, 0.0, 0.0, 1.0);
            if flags & 8 != 0 {
                a = f2(i16_at(g, at)?);
                dd = a;
                at += 2;
            } else if flags & 0x40 != 0 {
                a = f2(i16_at(g, at)?);
                dd = f2(i16_at(g, at + 2)?);
                at += 4;
            } else if flags & 0x80 != 0 {
                a = f2(i16_at(g, at)?);
                b = f2(i16_at(g, at + 2)?);
                c = f2(i16_at(g, at + 4)?);
                dd = f2(i16_at(g, at + 6)?);
                at += 8;
            }
            let mut part = Outline::default();
            self.add_glyph(comp, &mut part, depth + 1, round, budget)?;
            for p in part.contours.iter_mut().flatten() {
                let (x, y) = (p.x, p.y);
                p.x = a * x + c * y;
                p.y = b * x + dd * y;
            }
            let (dx, dy) = if xy {
                let (mut dx, mut dy) = (f64::from(a1), f64::from(a2));
                if flags & 0x800 != 0 && flags & 0x1000 == 0 {
                    (dx, dy) = (a * dx + c * dy, b * dx + dd * dy);
                }
                if let (Some(s), true) = (round, flags & 4 != 0) {
                    dx = crate::math::round(dx * s) / s;
                    dy = crate::math::round(dy * s) / s;
                }
                (dx, dy)
            } else {
                // Point matching: the component's point a2 goes onto the
                // composite's point a1.
                let parent = o.points().nth(a1 as usize)?;
                let child = part.points().nth(a2 as usize)?;
                (parent.x - child.x, parent.y - child.y)
            };
            for p in part.contours.iter_mut().flatten() {
                p.x += dx;
                p.y += dy;
            }
            if o.points().count() + part.points().count() > MAX_POINTS {
                return None;
            }
            o.contours.extend(part.contours);
            if flags & 0x20 == 0 {
                break;
            }
        }
        Some(())
    }
}

/// Reads a simple glyph's contours.
fn simple(g: &[u8], n: usize, o: &mut Outline) -> Option<()> {
    let mut ends = Vec::with_capacity(n);
    for i in 0..n {
        ends.push(usize::from(u16_at(g, 10 + 2 * i)?));
    }
    if ends.windows(2).any(|w| w[1] < w[0]) {
        return None;
    }
    let count = match ends.last() {
        Some(&e) => e + 1,
        None => return Some(()),
    };
    if count > MAX_POINTS {
        return None;
    }
    let ilen = usize::from(u16_at(g, 10 + 2 * n)?);
    let mut at = 12 + 2 * n + ilen;
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let f = u8_at(g, at)?;
        at += 1;
        flags.push(f);
        if f & 8 != 0 {
            let r = u8_at(g, at)?;
            at += 1;
            for _ in 0..r {
                if flags.len() < count {
                    flags.push(f);
                }
            }
        }
    }
    let mut coord = |short: u8, same: u8| -> Option<Vec<i32>> {
        let mut v = Vec::with_capacity(count);
        let mut cur = 0i32;
        for &f in &flags {
            if f & short != 0 {
                let b = i32::from(u8_at(g, at)?);
                at += 1;
                cur += if f & same != 0 { b } else { -b };
            } else if f & same == 0 {
                cur += i32::from(i16_at(g, at)?);
                at += 2;
            }
            v.push(cur);
        }
        Some(v)
    };
    let xs = coord(2, 16)?;
    let ys = coord(4, 32)?;
    let mut start = 0;
    for &e in &ends {
        let c: Vec<Point> = (start..=e).map(|i| Point { x: f64::from(xs[i]), y: f64::from(ys[i]), on: flags[i] & 1 != 0 }).collect();
        o.contours.push(c);
        start = e + 1;
    }
    Some(())
}

fn cmap4(d: &[u8], sub: usize, ch: u32) -> Option<u16> {
    if ch > 0xFFFF {
        return None;
    }
    let seg2 = usize::from(u16_at(d, sub + 6)?);
    let segs = seg2 / 2;
    let ends = sub + 14;
    let starts = ends + seg2 + 2;
    let deltas = starts + seg2;
    let ranges = deltas + seg2;
    // The first segment whose end is at or above ch.
    let (mut lo, mut hi) = (0, segs);
    while lo < hi {
        let m = (lo + hi) / 2;
        if u32::from(u16_at(d, ends + 2 * m)?) < ch {
            lo = m + 1;
        } else {
            hi = m;
        }
    }
    if lo >= segs {
        return None;
    }
    let s = lo;
    let start = u32::from(u16_at(d, starts + 2 * s)?);
    if ch < start {
        return None;
    }
    let delta = u16_at(d, deltas + 2 * s)?;
    let ro = usize::from(u16_at(d, ranges + 2 * s)?);
    if ro == 0 {
        return Some((ch as u16).wrapping_add(delta));
    }
    let at = ranges + 2 * s + ro + 2 * (ch - start) as usize;
    let g = u16_at(d, at)?;
    if g == 0 { None } else { Some(g.wrapping_add(delta)) }
}

fn cmap12(d: &[u8], sub: usize, ch: u32) -> Option<u16> {
    let n = u32_at(d, sub + 12)? as usize;
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let m = (lo + hi) / 2;
        let r = sub + 16 + 12 * m;
        let (s, e) = (u32_at(d, r)?, u32_at(d, r + 4)?);
        if ch < s {
            hi = m;
        } else if ch > e {
            lo = m + 1;
        } else {
            let g = u32_at(d, r + 8)?.checked_add(ch - s)?;
            return u16::try_from(g).ok();
        }
    }
    None
}
