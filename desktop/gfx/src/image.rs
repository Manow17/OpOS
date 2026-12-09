//! Pixel buffers.

use crate::rect::Rect;
use alloc::vec;
use alloc::vec::Vec;

/// An image of premultiplied BGRA pixels that the compositor owns.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
    /// Every pixel is fully opaque (alpha 255): what lies below is hidden.
    pub opaque: bool,
}

impl Image {
    pub fn new(width: u32, height: u32, fill: u32) -> Image {
        Image { width, height, pixels: vec![fill; width as usize * height as usize], opaque: fill >> 24 == 255 }
    }

    pub fn row(&self, y: u32) -> &[u32] {
        let w = self.width as usize;
        &self.pixels[y as usize * w..(y as usize + 1) * w]
    }

    pub fn row_mut(&mut self, y: u32) -> &mut [u32] {
        let w = self.width as usize;
        &mut self.pixels[y as usize * w..(y as usize + 1) * w]
    }

    pub fn put(&mut self, x: u32, y: u32, p: u32) {
        if x < self.width && y < self.height {
            self.pixels[(y * self.width + x) as usize] = p;
        }
    }

    pub fn get(&self, x: u32, y: u32) -> u32 {
        self.pixels[(y * self.width + x) as usize]
    }

    /// Fills `r` (clipped to the image) with `p`.
    pub fn fill_rect(&mut self, r: Rect, p: u32) {
        let r = r.intersect(&Rect::new(0, 0, self.width as i32, self.height as i32));
        for y in r.y0..r.y1 {
            self.row_mut(y as u32)[r.x0 as usize..r.x1 as usize].fill(p);
        }
    }
}

/// The surface a frame is composed into: `height` rows of `stride` pixels
/// starting at `base`, of which the first `width` are shown. Its top-left
/// pixel is screen pixel `(x0, y0)` (0, 0 for the screen itself; another
/// place for a scratch buffer holding part of the screen).
pub struct Target<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub pixels: &'a mut [u32],
    pub x0: i32,
    pub y0: i32,
}

impl<'a> Target<'a> {
    pub fn new(width: u32, height: u32, stride: usize, pixels: &'a mut [u32]) -> Target<'a> {
        assert!(stride >= width as usize && pixels.len() >= stride * height as usize, "target buffer too small");
        Target { width, height, stride, pixels, x0: 0, y0: 0 }
    }

    /// A buffer holding screen rectangle `r` (`r.width()` pixels a row).
    pub fn at(r: Rect, pixels: &'a mut [u32]) -> Target<'a> {
        let mut t = Target::new(r.width() as u32, r.height() as u32, r.width() as usize, pixels);
        t.x0 = r.x0;
        t.y0 = r.y0;
        t
    }

    /// The screen rectangle the target holds.
    pub fn bounds(&self) -> Rect {
        Rect::new(self.x0, self.y0, self.width as i32, self.height as i32)
    }

    /// Pixels `[x0, x1)` of row `y` (screen coordinates).
    #[inline]
    pub fn span(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let at = (y - self.y0) as usize * self.stride;
        &mut self.pixels[at + (x0 - self.x0) as usize..at + (x1 - self.x0) as usize]
    }

    /// Pixel `(x, y)` (screen coordinates).
    pub fn get(&self, x: u32, y: u32) -> u32 {
        self.pixels[(y as i32 - self.y0) as usize * self.stride + (x as i32 - self.x0) as usize]
    }
}
