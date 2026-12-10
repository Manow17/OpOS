//! The Terminal's picture: a grid of character cells in Op Mono, each
//! cell its attribute's colours, drawn into an image of the window's
//! client area. Only cells that changed are drawn again; when the text
//! moved up (output scrolled), the image's rows move with it first.
//!
//! Op Mono at 16 pixels per em: cells of 9 x 19 pixels, the baseline 15
//! pixels down (what Windows gives the font at -16). Box-drawing and
//! block characters fill their cells, so neighbours join.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_font::{Bitmap, Data, Face, Style};
use opos_gfx::{Image, Rect, paint};

static OP_MONO: &[u8] = include_bytes!("../../fonts/OpMono-Regular.ttf");

/// Pixels per em, and the cell it gives.
const PPEM: f64 = 16.0;
/// Room around the cells, in pixels.
pub const PAD: i32 = 8;

/// Attribute bits (COMMON_LVB_*).
const GRID_HORIZONTAL: u16 = 0x0400;
const GRID_LVERTICAL: u16 = 0x0800;
const GRID_RVERTICAL: u16 = 0x1000;
const REVERSE: u16 = 0x4000;
const UNDERSCORE: u16 = 0x8000;

/// What a cell shows: its character and attribute.
pub type Cell = (u16, u16);
/// A cell not drawn yet (or to be drawn again).
const UNKNOWN: Cell = (0, 0xFFFF);

pub struct Grid {
    face: Option<Face>,
    style: Style,
    glyphs: BTreeMap<u16, Bitmap>,
    pub cw: i32,
    pub ch: i32,
    base: i32,
    pub cols: i32,
    pub rows: i32,
    pub img: Image,
    shown: Vec<Cell>,
    /// Where the cursor is drawn (column, row, height in pixels).
    cursor: Option<(i32, i32, i32)>,
    /// The colour table as opaque pixels.
    colors: [u32; 16],
}

/// A COLORREF (0x00BBGGRR) as an opaque pixel (0xFFRRGGBB).
fn pixel(c: u32) -> u32 {
    0xFF00_0000 | (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16) & 0xFF
}

impl Grid {
    /// A grid for a client area of `w` x `h` pixels.
    pub fn new(w: i32, h: i32) -> Grid {
        let face = Face::new(Data::Static(OP_MONO)).ok();
        let style = Style::new(PPEM);
        let (cw, ascent, descent) = match &face {
            Some(f) => {
                let m = &f.font.metrics;
                let k = PPEM / f.upem();
                let scale = |v: f64| (v * k + 0.5) as i32;
                (f.advance_px(f.font.glyph_index(u32::from(b'M')), &style), scale(f64::from(m.win_ascent)), scale(f64::from(m.win_descent)))
            }
            None => (9, 15, 4),
        };
        let mut g = Grid {
            face,
            style,
            glyphs: BTreeMap::new(),
            cw: cw.max(1),
            ch: (ascent + descent).max(1),
            base: ascent,
            cols: 1,
            rows: 1,
            img: Image::new(1, 1, 0xFF00_0000),
            shown: Vec::new(),
            cursor: None,
            colors: [0xFF00_0000; 16],
        };
        g.resize(w, h);
        g
    }

    /// A new size of the client area: everything is drawn again.
    pub fn resize(&mut self, w: i32, h: i32) {
        let (w, h) = (w.max(1), h.max(1));
        self.cols = ((w - 2 * PAD) / self.cw).max(1);
        self.rows = ((h - 2 * PAD) / self.ch).max(1);
        let bg = pixel(self.colors_raw(0));
        self.img = Image::new(w as u32, h as u32, bg);
        self.shown = vec![UNKNOWN; (self.cols * self.rows) as usize];
        self.cursor = None;
    }

    fn colors_raw(&self, i: usize) -> u32 {
        // Back to a COLORREF (for the background of what is not cells).
        let p = self.colors[i];
        (p & 0xFF) << 16 | (p & 0xFF00) | (p >> 16) & 0xFF
    }

    /// Takes the console's colour table; a change draws everything again
    /// (and gives true).
    pub fn set_colors(&mut self, table: &[u32; 16]) -> bool {
        let new = table.map(pixel);
        if new == self.colors {
            return false;
        }
        self.colors = new;
        self.forget();
        let all = self.bounds();
        paint::set(&mut self.img, all, self.colors[0]);
        true
    }

    /// The whole picture.
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.img.width as i32, self.img.height as i32)
    }

    /// Draws every cell again next time.
    pub fn forget(&mut self) {
        for c in &mut self.shown {
            *c = UNKNOWN;
        }
        self.cursor = None;
    }

    /// The cells shown in row `y`.
    fn row(&self, y: i32) -> &[Cell] {
        let i = (y * self.cols) as usize;
        &self.shown[i..i + self.cols as usize]
    }

    /// If `cells` (a whole grid, row after row) is what is shown moved up
    /// by some rows, how many.
    pub fn scrolled_by(&self, cells: &[Cell]) -> Option<i32> {
        let (cols, rows) = (self.cols as usize, self.rows as usize);
        let new_row = |y: usize| &cells[y * cols..(y + 1) * cols];
        if (0..rows).filter(|&y| new_row(y) != self.row(y as i32)).count() * 2 < rows {
            return None;
        }
        (1..rows).find(|&k| (0..rows - k).all(|y| new_row(y) == self.row((y + k) as i32))).map(|k| k as i32)
    }

    /// Moves the picture up by `k` rows (the rows that come in are drawn
    /// next time).
    pub fn scroll(&mut self, k: i32) {
        let (cols, rows) = (self.cols as usize, self.rows as usize);
        let k = (k.max(0) as usize).min(rows);
        self.shown.copy_within(k * cols.., 0);
        for c in &mut self.shown[(rows - k) * cols..] {
            *c = UNKNOWN;
        }
        // The pixel rows of the grid move up by k cells.
        let w = self.img.width as usize;
        let top = PAD as usize;
        let bottom = (top + rows * self.ch as usize).min(self.img.height as usize);
        let shift = k * self.ch as usize;
        if top + shift < bottom {
            self.img.pixels.copy_within((top + shift) * w..bottom * w, top * w);
        }
        if let Some((x, y, h)) = self.cursor {
            // Its old place moved with the text: draw that cell again.
            let y = y - k as i32;
            self.cursor = (y >= 0).then_some((x, y, h));
        }
    }

    /// Draws `cells` (the whole grid) and the cursor (column, row, size in
    /// percent of the cell, if shown); returns the rectangle drawn (empty
    /// if nothing changed).
    pub fn draw(&mut self, cells: &[Cell], cursor: Option<(i32, i32, u32)>) -> Rect {
        let mut dirty = Rect::EMPTY;
        let cursor = cursor.filter(|&(x, y, _)| x >= 0 && y >= 0 && x < self.cols && y < self.rows);
        let cursor_px = cursor.map(|(x, y, size)| (x, y, ((self.ch * size.clamp(1, 100) as i32 + 99) / 100).max(2)));
        // The cell the cursor leaves is drawn again.
        if self.cursor != cursor_px {
            if let Some((x, y, _)) = self.cursor {
                self.shown[(y * self.cols + x) as usize] = UNKNOWN;
            }
            if let Some((x, y, _)) = cursor_px {
                self.shown[(y * self.cols + x) as usize] = UNKNOWN;
            }
        }
        for y in 0..self.rows {
            for x in 0..self.cols {
                let i = (y * self.cols + x) as usize;
                let c = cells.get(i).copied().unwrap_or((0x20, 0x07));
                if self.shown[i] != c {
                    self.cell(x, y, c);
                    self.shown[i] = c;
                    dirty = dirty.bounds(&self.cell_rect(x, y));
                }
            }
        }
        if let Some((x, y, h)) = cursor_px {
            if self.cursor != cursor_px || dirty.overlaps(&self.cell_rect(x, y)) {
                let (_, attr) = self.shown[(y * self.cols + x) as usize];
                let (fg, _) = self.colours(attr);
                let r = self.cell_rect(x, y);
                paint::set(&mut self.img, Rect::from_edges(r.x0, r.y1 - h, r.x1, r.y1), fg);
                dirty = dirty.bounds(&r);
            }
        }
        self.cursor = cursor_px;
        dirty
    }

    fn cell_rect(&self, x: i32, y: i32) -> Rect {
        Rect::new(PAD + x * self.cw, PAD + y * self.ch, self.cw, self.ch)
    }

    /// An attribute's foreground and background pixels.
    fn colours(&self, attr: u16) -> (u32, u32) {
        let (fg, bg) = (self.colors[usize::from(attr & 0xF)], self.colors[usize::from((attr >> 4) & 0xF)]);
        if attr & REVERSE != 0 { (bg, fg) } else { (fg, bg) }
    }

    fn cell(&mut self, x: i32, y: i32, (ch, attr): Cell) {
        let r = self.cell_rect(x, y);
        let (fg, bg) = self.colours(attr);
        paint::set(&mut self.img, r, bg);
        if ch != 0x20 && ch != 0 {
            if !self.glyphs.contains_key(&ch) {
                let b = match &self.face {
                    Some(f) => f.render(f.font.glyph_index(u32::from(ch)), &self.style),
                    None => Bitmap::default(),
                };
                self.glyphs.insert(ch, b);
            }
            let b = &self.glyphs[&ch];
            if b.width > 0 {
                paint::blend_cover(&mut self.img, r.x0 + b.left, r.y0 + self.base + b.top, b.width, b.height, &b.data, fg, Some(r));
            }
        }
        if attr & UNDERSCORE != 0 {
            paint::set(&mut self.img, Rect::new(r.x0, r.y0 + self.base + 1, self.cw, 1), fg);
        }
        if attr & GRID_HORIZONTAL != 0 {
            paint::set(&mut self.img, Rect::new(r.x0, r.y0, self.cw, 1), fg);
        }
        if attr & GRID_LVERTICAL != 0 {
            paint::set(&mut self.img, Rect::new(r.x0, r.y0, 1, self.ch), fg);
        }
        if attr & GRID_RVERTICAL != 0 {
            paint::set(&mut self.img, Rect::new(r.x1 - 1, r.y0, 1, self.ch), fg);
        }
    }
}
