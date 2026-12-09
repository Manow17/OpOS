//! A font at a size: glyph outlines scaled, fitted to the grid and
//! rasterized.

use crate::hint::{self, Zones};
use crate::math::round;
use crate::raster::{self, Bitmap, Lines};
use crate::ttf::{Data, Error, Font, Outline};

/// A font ready to draw: the parsed file and its zones.
pub struct Face {
    pub font: Font,
    pub zones: Zones,
}

/// How to draw a font: its size and what to do to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Pixels per em, vertically.
    pub ppem: f64,
    /// Horizontal pixels per em (`ppem` unless the font is stretched).
    pub ppem_x: f64,
    /// Fit the outlines to the pixel grid.
    pub hint: bool,
    /// Synthetic bold: the outline's union with itself moved this many
    /// pixels to the right (0 for none).
    pub embolden: f64,
    /// Synthetic italic: x moves right by this much per pixel of height.
    pub slant: f64,
    /// Each pixel fully on or off.
    pub bilevel: bool,
}

impl Style {
    pub fn new(ppem: f64) -> Style {
        Style { ppem, ppem_x: ppem, hint: true, embolden: 0.0, slant: 0.0, bilevel: false }
    }
}

impl Face {
    pub fn new(data: Data) -> Result<Face, Error> {
        let font = Font::parse(data)?;
        let zones = Zones::measure(&font);
        Ok(Face { font, zones })
    }

    pub fn upem(&self) -> f64 {
        f64::from(self.font.metrics.units_per_em)
    }

    /// The outline of glyph `gid` in pixels, y up, fitted if the style
    /// says so.
    pub fn scaled(&self, gid: u16, st: &Style) -> Outline {
        let (sx, sy) = (st.ppem_x / self.upem(), st.ppem / self.upem());
        let o = self.font.outline(gid, Some(sy));
        if st.hint {
            hint::fit(&o, &self.zones, sx, sy, self.upem())
        } else {
            let mut o = o;
            for p in o.contours.iter_mut().flatten() {
                p.x *= sx;
                p.y *= sy;
            }
            o
        }
    }

    /// The glyph's outline as lines in pixel space (y down, origin on the
    /// baseline), with the synthetic styles applied.
    pub fn lines(&self, gid: u16, st: &Style) -> Lines {
        let o = self.scaled(gid, st);
        let mut l = Lines::new();
        let slant = st.slant;
        let tr = |p: (f64, f64)| (p.0 + p.1 * slant, -p.1);
        o.walk(|a, c, b| match c {
            None => l.line(tr(a), tr(b)),
            Some(c) => l.quad(tr(a), tr(c), tr(b)),
        });
        if st.embolden > 0.0 {
            let mut copy = l.clone();
            copy.translate(st.embolden, 0.0);
            l.segs.extend(copy.segs);
        }
        l
    }

    /// Glyph `gid` rasterized.
    pub fn render(&self, gid: u16, st: &Style) -> Bitmap {
        raster::render(&self.lines(gid, st), st.bilevel)
    }

    /// A glyph's advance in whole pixels: its advance width scaled and
    /// rounded (what GDI does for a TrueType font without hinting
    /// instructions).
    pub fn advance_px(&self, gid: u16, st: &Style) -> i32 {
        round(f64::from(self.font.advance(gid)) * st.ppem_x / self.upem()) as i32
    }
}
