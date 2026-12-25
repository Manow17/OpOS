//! What drawing puts down and where: a DC's pixels, the ink of its brush, and
//! the painter that takes both through the clip region and the binary
//! raster operation.

use crate::state::*;
use alloc::vec::Vec;
use opos_gdi::pixel::{self, Bits, Kind};
use opos_gdi::region::Op;
use opos_gdi::rop;
use opos_gdi::{Rect, Rgn};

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

    /// Counts the pixels of `r` as touched.
    pub fn grow(&mut self, r: Rect) {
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
