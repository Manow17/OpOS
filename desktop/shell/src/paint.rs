//! Drawing the shell's windows: text in Op Sans (opos-font), rounded
//! tiles and rims (opos_gfx::paint), the shell's own glyphs, and copying
//! a finished image to a window.
//!
//! Every window is drawn whole into an image of premultiplied BGRA pixels
//! and copied to its surface with SetDIBitsToDevice, which keeps the
//! alpha byte; the compositor shows those windows with their own alpha
//! (`user::CA_ALPHA`), over glass. Nothing depends on time, so a window
//! in a given state always looks the same (the GUI tests compare
//! screenshots exactly).

use crate::sys;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_font::{Bitmap, Data, Face, Style};
use opos_gfx::paint::{self, Mask};
use opos_gfx::{Image, Rect};

static OP_SANS: &[u8] = include_bytes!("../../fonts/OpSans-Regular.ttf");
static OP_SANS_BOLD: &[u8] = include_bytes!("../../fonts/OpSans-Bold.ttf");

/// A glyph: its bitmap and advance.
type Glyph = (Bitmap, i32);

/// What the shell draws with, and what it keeps between draws (glyphs,
/// masks of rounded shapes).
pub struct Painter {
    regular: Option<Face>,
    bold: Option<Face>,
    glyphs: BTreeMap<(bool, u32, u16), Glyph>,
    /// Rounded rectangles (width, height, radius) and their rims.
    rounds: BTreeMap<(u32, u32, u32), Mask>,
    rims: BTreeMap<(u32, u32, u32), Mask>,
    /// Coverage made a little heavier for light text on dark glass.
    boost: [u8; 256],
}

impl Painter {
    pub fn new() -> Painter {
        let mut boost = [0u8; 256];
        for (c, b) in boost.iter_mut().enumerate() {
            let c = c as u32;
            *b = (c + c * (255 - c) / 510) as u8;
        }
        Painter {
            regular: Face::new(Data::Static(OP_SANS)).ok(),
            bold: Face::new(Data::Static(OP_SANS_BOLD)).ok(),
            glyphs: BTreeMap::new(),
            rounds: BTreeMap::new(),
            rims: BTreeMap::new(),
            boost,
        }
    }

    fn glyph(&mut self, bold: bool, ppem: u32, ch: char) -> Option<&Glyph> {
        let face = if bold { self.bold.as_ref().or(self.regular.as_ref()) } else { self.regular.as_ref() }?;
        let gid = face.font.glyph_index(ch as u32);
        let key = (bold, ppem, gid);
        if !self.glyphs.contains_key(&key) {
            let style = Style::new(f64::from(ppem));
            let mut b = face.render(gid, &style);
            for v in &mut b.data {
                *v = self.boost[*v as usize];
            }
            let adv = face.advance_px(gid, &style);
            self.glyphs.insert(key, (b, adv));
        }
        self.glyphs.get(&key)
    }

    /// The width of `text` in pixels.
    pub fn width(&mut self, text: &str, ppem: u32, bold: bool) -> i32 {
        text.chars().map(|c| self.glyph(bold, ppem, c).map_or(0, |g| g.1)).sum()
    }

    /// Draws `text` with its baseline at `y`, from `x`, in `color`
    /// (straight 0xAARRGGBB), clipped to `clip`; what does not fit ends
    /// in an ellipsis. Returns where the pen stopped.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, img: &mut Image, text: &str, x: i32, y: i32, ppem: u32, bold: bool, color: u32, clip: Rect) -> i32 {
        let room = clip.x1 - x;
        // One pass, which stops at the first character past the room: the
        // longest start that fits with an ellipsis after it is kept (a
        // toast's text may be megabytes long; measuring it again for each
        // character taken off took time quadratic in its length).
        let dots = self.glyph(bold, ppem, '\u{2026}').map_or(0, |g| g.1);
        let mut chars: Vec<char> = Vec::new();
        let (mut width, mut fits, mut over) = (0i32, 0usize, false);
        for c in text.chars() {
            if width.saturating_add(dots) <= room {
                fits = chars.len();
            }
            width = width.saturating_add(self.glyph(bold, ppem, c).map_or(0, |g| g.1));
            chars.push(c);
            if width > room {
                over = true;
                break;
            }
        }
        if over {
            chars.truncate(fits);
            while chars.last() == Some(&' ') {
                chars.pop();
            }
            chars.push('\u{2026}');
        }
        let c = paint::tint(color, 255);
        let mut pen = x;
        for ch in chars {
            let Some((b, adv)) = self.glyph(bold, ppem, ch).map(|(b, a)| (b.clone(), *a)) else { continue };
            if b.width > 0 {
                paint::blend_cover(img, pen + b.left, y + b.top, b.width, b.height, &b.data, c, Some(clip));
            }
            pen += adv;
        }
        pen
    }

    /// Blends `color` (straight) over a rounded rectangle.
    pub fn round(&mut self, img: &mut Image, r: Rect, radius: u32, color: u32) {
        if r.is_empty() {
            return;
        }
        let key = (r.width() as u32, r.height() as u32, radius);
        let m = self.rounds.entry(key).or_insert_with(|| paint::round_rect(key.0, key.1, key.2));
        paint::blend_mask(img, r.x0, r.y0, m, paint::tint(color, 255));
    }

    /// Blends `color` (straight) over the 1-pixel rim of a rounded
    /// rectangle.
    pub fn rim(&mut self, img: &mut Image, r: Rect, radius: u32, color: u32) {
        if r.is_empty() {
            return;
        }
        let key = (r.width() as u32, r.height() as u32, radius);
        let m = self.rims.entry(key).or_insert_with(|| paint::rim(key.0, key.1, key.2));
        paint::blend_mask(img, r.x0, r.y0, m, paint::tint(color, 255));
    }
}

/// Fills the whole image with `color` (straight), replacing what it held.
pub fn clear(img: &mut Image, color: u32) {
    let p = paint::tint(color, 255);
    for v in img.pixels.iter_mut() {
        *v = p;
    }
}

/// Blends `color` (straight) over `r`.
pub fn fill(img: &mut Image, r: Rect, color: u32) {
    paint::fill(img, r, paint::tint(color, 255));
}

/// A shape given by `inside` (a point in pixels, with fractions) drawn
/// in `color` over `size x size` pixels at (x, y): the shell's glyphs
/// (the launcher's grid, the bell, the magnifier).
fn shape(img: &mut Image, x: i32, y: i32, size: u32, color: u32, inside: impl Fn(f64, f64) -> bool) {
    let u = paint::UNIT as f64;
    let m = Mask::of(size, size, |px, py| inside(px as f64 / u, py as f64 / u));
    paint::blend_mask(img, x, y, &m, paint::tint(color, 255));
}

/// The launcher's glyph: four rounded squares in a 2 x 2 grid.
pub fn grid_glyph(img: &mut Image, x: i32, y: i32, size: u32, color: u32) {
    let s = f64::from(size);
    let cell = s * 0.42;
    let gap = s - 2.0 * cell;
    let r = cell * 0.28;
    shape(img, x, y, size, color, |px, py| {
        let (cx, cy) = (if px < s / 2.0 { 0.0 } else { cell + gap }, if py < s / 2.0 { 0.0 } else { cell + gap });
        let (lx, ly) = (px - cx, py - cy);
        if lx < 0.0 || ly < 0.0 || lx >= cell || ly >= cell {
            return false;
        }
        let dx = if lx < r { r - lx } else if lx > cell - r { lx - (cell - r) } else { 0.0 };
        let dy = if ly < r { r - ly } else if ly > cell - r { ly - (cell - r) } else { 0.0 };
        dx * dx + dy * dy <= r * r
    });
}

/// The notifications' glyph: a bell.
pub fn bell_glyph(img: &mut Image, x: i32, y: i32, size: u32, color: u32) {
    let s = f64::from(size);
    shape(img, x, y, size, color, |px, py| {
        let (u, v) = (px / s, py / s);
        // The clapper below, the body above (a dome on a flaring skirt),
        // the knob on top.
        let clapper = {
            let (dx, dy) = (u - 0.5, v - 0.86);
            dx * dx + dy * dy <= 0.09 * 0.09 && v >= 0.8
        };
        let knob = {
            let (dx, dy) = (u - 0.5, v - 0.12);
            dx * dx + dy * dy <= 0.07 * 0.07
        };
        let body = if (0.16..0.76).contains(&v) {
            let half = if v < 0.42 {
                let dy = 0.42 - v;
                let rr = 0.26f64;
                if dy > rr { 0.0 } else { libm_sqrt(rr * rr - dy * dy) }
            } else {
                0.26 + (v - 0.42) * 0.35
            };
            (u - 0.5).abs() <= half
        } else {
            false
        };
        let lip = (0.70..0.76).contains(&v) && (u - 0.5).abs() <= 0.40;
        clapper || knob || body || lip
    });
}

/// The search field's glyph: a magnifier.
pub fn magnifier_glyph(img: &mut Image, x: i32, y: i32, size: u32, color: u32) {
    let s = f64::from(size);
    shape(img, x, y, size, color, |px, py| {
        let (u, v) = (px / s, py / s);
        let (dx, dy) = (u - 0.42, v - 0.42);
        let d2 = dx * dx + dy * dy;
        let ring = d2 <= 0.33 * 0.33 && d2 >= 0.22 * 0.22;
        // The handle: a thick line from the ring to the corner.
        let t = (u + v) / 2.0;
        let off = (u - v).abs() / core::f64::consts::SQRT_2;
        let handle = (0.66..0.95).contains(&t) && off <= 0.075;
        ring || handle
    });
}

/// The mark of an output list: a chevron pointing down, or up when the
/// list is open.
pub fn chevron_glyph(img: &mut Image, x: i32, y: i32, size: u32, open: bool, color: u32) {
    let s = f64::from(size);
    shape(img, x, y, size, color, |px, py| {
        let (u, v) = (px / s - 0.5, if open { 0.5 - py / s } else { py / s - 0.5 });
        let off = v - (0.17 - u.abs());
        u.abs() <= 0.36 && off.abs() <= 0.085
    });
}

/// A check mark.
pub fn check_glyph(img: &mut Image, x: i32, y: i32, size: u32, color: u32) {
    let s = f64::from(size);
    shape(img, x, y, size, color, |px, py| {
        let (u, v) = (px / s, py / s);
        // Two strokes that meet at (0.4, 0.78).
        let short = (0.08..=0.4).contains(&u) && (v - (0.78 - (0.4 - u))).abs() <= 0.1;
        let long = (0.4..=0.94).contains(&u) && (v - (0.78 - (u - 0.4))).abs() <= 0.1;
        short || long
    });
}

/// A square root (Newton's method: no libm in no_std).
fn libm_sqrt(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut r = if x > 1.0 { x } else { 1.0 };
    for _ in 0..30 {
        r = 0.5 * (r + x / r);
    }
    r
}

/// The colour of a program's tile: one of eight, by its name.
pub fn tile_color(name: &str) -> u32 {
    const COLORS: [u32; 8] = [0xFF4C_8DFF, 0xFF3F_A796, 0xFFE0_8A3C, 0xFFD9_5D7A, 0xFF8E_6BE8, 0xFF2F_9FC4, 0xFF6C_A845, 0xFFC0_7C4E];
    let mut h = 2_166_136_261u32;
    for b in name.bytes() {
        h = (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(16_777_619);
    }
    COLORS[(h % 8) as usize]
}

/// A program's tile: a rounded square in its colour, a lighter rim, and
/// the first letter of its name (of its first two words if it has more
/// than one: "Task Manager" is TM, beside the Terminal's T).
pub fn tile(p: &mut Painter, img: &mut Image, r: Rect, name: &str) {
    let radius = (r.width() as u32) / 4;
    p.round(img, r, radius, tile_color(name));
    p.rim(img, r, radius, 0x40FF_FFFF);
    let initial = |w: &str| -> alloc::string::String { w.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default() };
    let words: alloc::vec::Vec<&str> = name.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).take(2).collect();
    let letter: alloc::string::String = if words.len() == 2 { words.iter().map(|w| initial(w)).collect() } else { initial(name) };
    let ppem = (r.height() as u32) * if letter.chars().count() > 1 { 7 } else { 9 } / 20;
    let w = p.width(&letter, ppem, true);
    let base = r.y0 + (r.height() + ppem as i32 * 7 / 10) / 2;
    p.text(img, &letter, r.x0 + (r.width() - w) / 2, base, ppem, true, 0xFFFF_FFFF, r);
}

/// Copies `img` to the window's DC at (0, 0), its alpha kept.
pub fn blit(hdc: usize, img: &Image) {
    // BITMAPINFOHEADER: 32 bits per pixel, top-down.
    let mut bmi = [0u8; 40];
    bmi[0..4].copy_from_slice(&40u32.to_le_bytes());
    bmi[4..8].copy_from_slice(&(img.width as i32).to_le_bytes());
    bmi[8..12].copy_from_slice(&(-(img.height as i32)).to_le_bytes());
    bmi[12..14].copy_from_slice(&1u16.to_le_bytes());
    bmi[14..16].copy_from_slice(&32u16.to_le_bytes());
    // SAFETY: the image's pixels (width x height u32s) and the header.
    unsafe { sys::SetDIBitsToDevice(hdc, 0, 0, img.width, img.height, 0, 0, 0, img.height, img.pixels.as_ptr().cast(), bmi.as_ptr(), 0) };
}
