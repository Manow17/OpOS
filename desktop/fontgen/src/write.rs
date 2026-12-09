//! Writing a TrueType file (the OpenType specification's `glyf` flavour):
//! head, hhea, maxp, OS/2 (version 4), hmtx, cmap (format 4 for Windows
//! and Unicode), loca, glyf, name, post (version 3) and gasp, with their
//! checksums. Nothing in the file depends on when or where it was made, so
//! the same generator always writes the same bytes.

use crate::shape::Contour;

/// The font-wide facts written into the tables.
pub struct Info {
    pub family: &'static str,
    pub subfamily: &'static str,
    pub ps_name: &'static str,
    pub weight: u16,
    pub bold: bool,
    pub mono: bool,
    pub upem: u16,
    pub win_ascent: u16,
    pub win_descent: u16,
    pub typo_ascender: i16,
    pub typo_descender: i16,
    pub typo_line_gap: i16,
    pub hhea_ascender: i16,
    pub hhea_descender: i16,
    pub hhea_line_gap: i16,
    pub x_height: i16,
    pub cap_height: i16,
    pub underline_pos: i16,
    pub underline_thickness: i16,
    pub strikeout_pos: i16,
    pub strikeout_size: i16,
    pub panose: [u8; 10],
    pub family_class: i16,
}

/// A component of a composite glyph: another glyph moved (and scaled).
#[derive(Clone, Debug)]
pub struct Comp {
    pub glyph: usize,
    pub dx: i16,
    pub dy: i16,
    pub scale: Option<f64>,
}

#[derive(Clone, Debug)]
pub enum Body {
    Simple(Vec<Contour>),
    Composite(Vec<Comp>),
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub name: String,
    pub chars: Vec<u32>,
    pub adv: u16,
    pub body: Body,
}

struct Buf(Vec<u8>);

impl Buf {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
}

fn checksum(d: &[u8]) -> u32 {
    let mut s = 0u32;
    for c in d.chunks(4) {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        s = s.wrapping_add(u32::from_be_bytes(w));
    }
    s
}

/// A simple glyph's integer points: contours with consecutive duplicates
/// removed.
fn integer_contours(cs: &[Contour]) -> Vec<Vec<(i32, i32, bool)>> {
    let mut out = Vec::new();
    for c in cs {
        let mut v: Vec<(i32, i32, bool)> = Vec::new();
        for p in c {
            let q = (p.x.round() as i32, p.y.round() as i32, p.on);
            if v.last() != Some(&q) {
                v.push(q);
            }
        }
        while v.len() > 1 && v.first() == v.last() {
            v.pop();
        }
        if v.len() >= 3 {
            out.push(v);
        }
    }
    out
}

/// What a glyph comes to: its record in glyf, its box and point counts.
struct Encoded {
    data: Vec<u8>,
    bbox: Option<[i32; 4]>,
    points: usize,
    contours: usize,
}

fn bbox_of(pts: impl Iterator<Item = (f64, f64)>) -> Option<[i32; 4]> {
    let mut b: Option<[f64; 4]> = None;
    for (x, y) in pts {
        b = Some(match b {
            None => [x, y, x, y],
            Some(b) => [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
        });
    }
    b.map(|b| [b[0].floor() as i32, b[1].floor() as i32, b[2].ceil() as i32, b[3].ceil() as i32])
}

fn encode_simple(cs: &[Contour]) -> (Encoded, Vec<(f64, f64)>) {
    let ic = integer_contours(cs);
    let pts: Vec<(i32, i32, bool)> = ic.iter().flatten().copied().collect();
    let Some(bbox) = bbox_of(pts.iter().map(|p| (f64::from(p.0), f64::from(p.1)))) else {
        return (Encoded { data: Vec::new(), bbox: None, points: 0, contours: 0 }, Vec::new());
    };
    let mut b = Buf(Vec::new());
    b.i16(ic.len() as i16);
    for v in bbox {
        b.i16(v as i16);
    }
    let mut end = 0usize;
    for c in &ic {
        end += c.len();
        b.u16((end - 1) as u16);
    }
    b.u16(0); // no instructions
    // Flags, then x and y deltas, short where they fit.
    let (mut px, mut py) = (0i32, 0i32);
    let mut flags = Vec::new();
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for &(x, y, o) in &pts {
        let (dx, dy) = (x - px, y - py);
        (px, py) = (x, y);
        let mut f = if o { 1u8 } else { 0 };
        if dx == 0 {
            f |= 0x10;
        } else if dx.abs() < 256 {
            f |= 0x02 | if dx > 0 { 0x10 } else { 0 };
            xs.push(dx.unsigned_abs() as u8);
        } else {
            xs.extend_from_slice(&(dx as i16).to_be_bytes());
        }
        if dy == 0 {
            f |= 0x20;
        } else if dy.abs() < 256 {
            f |= 0x04 | if dy > 0 { 0x20 } else { 0 };
            ys.push(dy.unsigned_abs() as u8);
        } else {
            ys.extend_from_slice(&(dy as i16).to_be_bytes());
        }
        flags.push(f);
    }
    // Runs of equal flags use the repeat bit.
    let mut i = 0;
    while i < flags.len() {
        let f = flags[i];
        let mut n = 1;
        while i + n < flags.len() && flags[i + n] == f && n < 256 {
            n += 1;
        }
        if n > 2 {
            b.u8(f | 0x08);
            b.u8((n - 1) as u8);
        } else {
            for _ in 0..n {
                b.u8(f);
            }
        }
        i += n;
    }
    b.0.extend(xs);
    b.0.extend(ys);
    let all: Vec<(f64, f64)> = pts.iter().map(|p| (f64::from(p.0), f64::from(p.1))).collect();
    (Encoded { data: b.0, bbox: Some(bbox), points: pts.len(), contours: ic.len() }, all)
}

/// Writes the font: the glyphs in order (glyph 0 is .notdef).
pub fn font(info: &Info, glyphs: &[Glyph]) -> Vec<u8> {
    // Encode the glyphs, simple ones first, so composites know their
    // components' points.
    let n = glyphs.len();
    let mut enc: Vec<Option<Encoded>> = (0..n).map(|_| None).collect();
    let mut points: Vec<Vec<(f64, f64)>> = vec![Vec::new(); n];
    let (mut max_pts, mut max_cont, mut max_cpts, mut max_ccont, mut max_elems) = (0, 0, 0, 0, 0);
    for (i, g) in glyphs.iter().enumerate() {
        if let Body::Simple(cs) = &g.body {
            let (e, p) = encode_simple(cs);
            max_pts = max_pts.max(e.points);
            max_cont = max_cont.max(e.contours);
            enc[i] = Some(e);
            points[i] = p;
        }
    }
    for (i, g) in glyphs.iter().enumerate() {
        let Body::Composite(comps) = &g.body else { continue };
        let mut all = Vec::new();
        let mut contours = 0;
        for c in comps {
            assert!(matches!(glyphs[c.glyph].body, Body::Simple(_)), "{}: components must be simple glyphs", g.name);
            let s = c.scale.unwrap_or(1.0);
            all.extend(points[c.glyph].iter().map(|&(x, y)| (x * s + f64::from(c.dx), y * s + f64::from(c.dy))));
            contours += enc[c.glyph].as_ref().map_or(0, |e| e.contours);
        }
        let bbox = bbox_of(all.iter().copied());
        let mut b = Buf(Vec::new());
        b.i16(-1);
        for v in bbox.unwrap_or([0; 4]) {
            b.i16(v as i16);
        }
        for (k, c) in comps.iter().enumerate() {
            // ARG_1_AND_2_ARE_WORDS | ARGS_ARE_XY_VALUES | ROUND_XY_TO_GRID,
            // USE_MY_METRICS on the first, MORE_COMPONENTS but on the last.
            let mut f: u16 = 0x0001 | 0x0002 | 0x0004;
            if k == 0 {
                f |= 0x0200;
            }
            if k + 1 < comps.len() {
                f |= 0x0020;
            }
            if c.scale.is_some() {
                f |= 0x0008;
            }
            b.u16(f);
            b.u16(c.glyph as u16);
            b.i16(c.dx);
            b.i16(c.dy);
            if let Some(s) = c.scale {
                b.i16((s * 16384.0).round() as i16);
            }
        }
        max_cpts = max_cpts.max(all.len());
        max_ccont = max_ccont.max(contours);
        max_elems = max_elems.max(comps.len());
        enc[i] = Some(Encoded { data: b.0, bbox, points: all.len(), contours });
        points[i] = all;
    }
    let enc: Vec<Encoded> = enc.into_iter().map(|e| e.unwrap()).collect();

    // glyf and loca (long offsets; records padded to 4 bytes).
    let mut glyf = Vec::new();
    let mut loca = Buf(Vec::new());
    for e in &enc {
        loca.u32(glyf.len() as u32);
        glyf.extend_from_slice(&e.data);
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
    }
    loca.u32(glyf.len() as u32);

    // hmtx: every glyph's advance and left side bearing (its xMin).
    let mut hmtx = Buf(Vec::new());
    let (mut min_lsb, mut min_rsb, mut max_extent, mut adv_max) = (i32::MAX, i32::MAX, i32::MIN, 0u16);
    for (g, e) in glyphs.iter().zip(&enc) {
        let lsb = e.bbox.map_or(0, |b| b[0]);
        hmtx.u16(g.adv);
        hmtx.i16(lsb as i16);
        adv_max = adv_max.max(g.adv);
        if let Some(b) = e.bbox {
            min_lsb = min_lsb.min(b[0]);
            min_rsb = min_rsb.min(i32::from(g.adv) - b[2]);
            max_extent = max_extent.max(b[2]);
        }
    }
    let gbox = bbox_of(enc.iter().filter_map(|e| e.bbox).flat_map(|b| [(f64::from(b[0]), f64::from(b[1])), (f64::from(b[2]), f64::from(b[3]))]))
        .unwrap_or([0; 4]);

    // head
    let mut head = Buf(Vec::new());
    head.u32(0x0001_0000);
    head.u32(0x0001_0000);
    head.u32(0); // checkSumAdjustment, filled in at the end
    head.u32(0x5F0F_3CF5);
    head.u16(0x000B); // baseline at 0, lsb at xMin, integer ppem
    head.u16(info.upem);
    // Created and modified: 2026-12-09 00:00:00 (seconds since 1904).
    let stamp: i64 = 3_879_619_200;
    head.i64(stamp);
    head.i64(stamp);
    for v in gbox {
        head.i16(v as i16);
    }
    head.u16(if info.bold { 1 } else { 0 });
    head.u16(8); // lowestRecPPEM
    head.i16(2);
    head.i16(1); // long loca
    head.i16(0);

    // hhea
    let mut hhea = Buf(Vec::new());
    hhea.u32(0x0001_0000);
    hhea.i16(info.hhea_ascender);
    hhea.i16(info.hhea_descender);
    hhea.i16(info.hhea_line_gap);
    hhea.u16(adv_max);
    hhea.i16(min_lsb as i16);
    hhea.i16(min_rsb as i16);
    hhea.i16(max_extent as i16);
    hhea.i16(1);
    hhea.i16(0);
    hhea.i16(0);
    for _ in 0..4 {
        hhea.i16(0);
    }
    hhea.i16(0);
    hhea.u16(n as u16);

    // maxp 1.0
    let mut maxp = Buf(Vec::new());
    maxp.u32(0x0001_0000);
    maxp.u16(n as u16);
    maxp.u16(max_pts as u16);
    maxp.u16(max_cont as u16);
    maxp.u16(max_cpts as u16);
    maxp.u16(max_ccont as u16);
    maxp.u16(2);
    for _ in 0..6 {
        maxp.u16(0);
    }
    maxp.u16(max_elems as u16);
    maxp.u16(if max_elems > 0 { 1 } else { 0 });

    // cmap: one format 4 subtable for (0,3) and (3,1).
    let mut map: Vec<(u32, u16)> = Vec::new();
    for (i, g) in glyphs.iter().enumerate() {
        for &c in &g.chars {
            map.push((c, i as u16));
        }
    }
    map.sort();
    map.dedup_by_key(|m| m.0);
    let mut segs: Vec<(u16, u16, u16)> = Vec::new(); // start, end, delta
    for &(c, gid) in &map {
        let delta = (gid as u32).wrapping_sub(c) as u16;
        match segs.last_mut() {
            Some(s) if u32::from(s.1) + 1 == c && s.2 == delta => s.1 = c as u16,
            _ => segs.push((c as u16, c as u16, delta)),
        }
    }
    segs.push((0xFFFF, 0xFFFF, 1));
    let sc = segs.len() as u16;
    let mut pow = 1u16;
    let mut sel = 0u16;
    while pow * 2 <= sc {
        pow *= 2;
        sel += 1;
    }
    let mut f4 = Buf(Vec::new());
    f4.u16(4);
    f4.u16(16 + 8 * sc);
    f4.u16(0);
    f4.u16(2 * sc);
    f4.u16(2 * pow);
    f4.u16(sel);
    f4.u16(2 * sc - 2 * pow);
    for s in &segs {
        f4.u16(s.1);
    }
    f4.u16(0);
    for s in &segs {
        f4.u16(s.0);
    }
    for s in &segs {
        f4.u16(s.2);
    }
    for _ in &segs {
        f4.u16(0);
    }
    let mut cmap = Buf(Vec::new());
    cmap.u16(0);
    cmap.u16(2);
    for (pid, eid) in [(0u16, 3u16), (3, 1)] {
        cmap.u16(pid);
        cmap.u16(eid);
        cmap.u32(4 + 16);
    }
    cmap.0.extend(f4.0);

    // OS/2 version 4.
    let nonzero: Vec<u32> = glyphs.iter().filter(|g| g.adv > 0).map(|g| u32::from(g.adv)).collect();
    let avg = (nonzero.iter().sum::<u32>() as f64 / nonzero.len().max(1) as f64).round() as i16;
    let first = map.first().map_or(0, |m| m.0.min(0xFFFF)) as u16;
    let last = map.last().map_or(0, |m| m.0.min(0xFFFF)) as u16;
    let mut os2 = Buf(Vec::new());
    os2.u16(4);
    os2.i16(avg);
    os2.u16(info.weight);
    os2.u16(5);
    os2.u16(0); // fsType: installable
    let up = i32::from(info.upem);
    let (sub_x, sub_y) = ((up * 650 / 1000) as i16, (up * 600 / 1000) as i16);
    for v in [sub_x, sub_y, 0, (up * 75 / 1000) as i16, sub_x, sub_y, 0, (up * 350 / 1000) as i16] {
        os2.i16(v);
    }
    os2.i16(info.strikeout_size);
    os2.i16(info.strikeout_pos);
    os2.i16(info.family_class);
    os2.0.extend_from_slice(&info.panose);
    // Unicode ranges: Basic Latin, Latin-1 Supplement, Latin Extended-A,
    // General Punctuation; Currency Symbols, Letterlike Symbols.
    os2.u32((1 << 0) | (1 << 1) | (1 << 2) | (1 << 31));
    os2.u32((1 << (33 - 32)) | (1 << (37 - 32)));
    os2.u32(0);
    os2.u32(0);
    os2.0.extend_from_slice(b"OPOS");
    let fs = if info.bold { 0x20 } else { 0x40 };
    os2.u16(fs);
    os2.u16(first);
    os2.u16(last);
    os2.i16(info.typo_ascender);
    os2.i16(info.typo_descender);
    os2.i16(info.typo_line_gap);
    os2.u16(info.win_ascent);
    os2.u16(info.win_descent);
    os2.u32(1); // code page 1252
    os2.u32(0);
    os2.i16(info.x_height);
    os2.i16(info.cap_height);
    os2.u16(0);
    os2.u16(0x20);
    os2.u16(0);

    // name: Windows (3, 1, 0x409) records.
    let full = format!("{} {}", info.family, info.subfamily);
    let unique = format!("OpOS: {} {}: 1.000", info.family, info.subfamily);
    let strings: Vec<(u16, String)> = vec![
        (0, "Copyright (c) 2026 The OpOS authors. Designed for OpOS.".into()),
        (1, info.family.into()),
        (2, info.subfamily.into()),
        (3, unique),
        (4, full),
        (5, "Version 1.000".into()),
        (6, info.ps_name.into()),
        (13, "MIT License".into()),
    ];
    let mut name = Buf(Vec::new());
    name.u16(0);
    name.u16(strings.len() as u16);
    name.u16(6 + 12 * strings.len() as u16);
    let mut store = Vec::new();
    for (id, s) in &strings {
        let bytes: Vec<u8> = s.encode_utf16().flat_map(|c| c.to_be_bytes()).collect();
        name.u16(3);
        name.u16(1);
        name.u16(0x409);
        name.u16(*id);
        name.u16(bytes.len() as u16);
        name.u16(store.len() as u16);
        store.extend(bytes);
    }
    name.0.extend(store);

    // post 3.0
    let mut post = Buf(Vec::new());
    post.u32(0x0003_0000);
    post.u32(0);
    post.i16(info.underline_pos);
    post.i16(info.underline_thickness);
    post.u32(u32::from(info.mono));
    for _ in 0..4 {
        post.u32(0);
    }

    // gasp: grid-fit and grey at every size.
    let mut gasp = Buf(Vec::new());
    gasp.u16(1);
    gasp.u16(1);
    gasp.u16(0xFFFF);
    gasp.u16(0x000F);

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2.0),
        (*b"cmap", cmap.0),
        (*b"gasp", gasp.0),
        (*b"glyf", glyf),
        (*b"head", head.0),
        (*b"hhea", hhea.0),
        (*b"hmtx", hmtx.0),
        (*b"loca", loca.0),
        (*b"maxp", maxp.0),
        (*b"name", name.0),
        (*b"post", post.0),
    ];
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let nt = tables.len() as u16;
    let mut out = Buf(Vec::new());
    out.u32(0x0001_0000);
    out.u16(nt);
    let mut pow = 1u16;
    let mut sel = 0u16;
    while pow * 2 <= nt {
        pow *= 2;
        sel += 1;
    }
    out.u16(pow * 16);
    out.u16(sel);
    out.u16(nt * 16 - pow * 16);
    let mut off = 12 + 16 * tables.len();
    let mut head_at = 0;
    for (tag, data) in &tables {
        out.0.extend_from_slice(tag);
        out.u32(checksum(data));
        out.u32(off as u32);
        out.u32(data.len() as u32);
        if tag == b"head" {
            head_at = off;
        }
        off += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.0.extend_from_slice(data);
        while out.0.len() % 4 != 0 {
            out.0.push(0);
        }
    }
    let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out.0));
    out.0[head_at + 8..head_at + 12].copy_from_slice(&adj.to_be_bytes());
    out.0
}
