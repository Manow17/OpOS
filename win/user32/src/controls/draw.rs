//! How the controls draw: into a canvas (a 32-bit DIB section the size
//! of what is drawn, in a memory DC), the theme's shapes with anti-aliased
//! edges (rounded rectangles, rims, circles, strokes: measured on 8 x 8
//! samples a pixel, in integers, the corners the theme's own shape,
//! `opos_gfx::paint::in_round_rect`), text with gdi32 on the same DC, and
//! then one BitBlt to the window's DC, so a control never flickers.
//!
//! Colours here are 0xRRGGBB (a DIB pixel's layout); gdi32 takes COLORREF
//! (0x00BBGGRR): [`cref`] and [`rgb`] convert.

use opos_gfx::paint::{UNIT, in_round_rect};

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    xppm: i32,
    yppm: i32,
    used: u32,
    important: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct TextMetric {
    pub height: i32,
    pub ascent: i32,
    pub descent: i32,
    pub internal_leading: i32,
    pub external_leading: i32,
    pub ave_char_width: i32,
    pub max_char_width: i32,
    pub weight: i32,
    pub overhang: i32,
    pub digitized_aspect_x: i32,
    pub digitized_aspect_y: i32,
    pub first_char: u16,
    pub last_char: u16,
    pub default_char: u16,
    pub break_char: u16,
    pub italic: u8,
    pub underlined: u8,
    pub struck_out: u8,
    pub pitch_and_family: u8,
    pub char_set: u8,
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateCompatibleDC(hdc: usize) -> usize;
    fn CreateDIBSection(hdc: usize, bi: *const u8, usage: u32, bits: *mut *mut u8, section: usize, offset: u32) -> usize;
    pub fn SelectObject(hdc: usize, h: usize) -> usize;
    pub fn DeleteDC(hdc: usize) -> i32;
    pub fn DeleteObject(h: usize) -> i32;
    pub fn BitBlt(dst: usize, x: i32, y: i32, cx: i32, cy: i32, src: usize, sx: i32, sy: i32, rop: u32) -> i32;
    pub fn SetTextColor(hdc: usize, c: u32) -> u32;
    pub fn GetTextColor(hdc: usize) -> u32;
    pub fn SetBkColor(hdc: usize, c: u32) -> u32;
    pub fn GetBkColor(hdc: usize) -> u32;
    pub fn SetBkMode(hdc: usize, mode: i32) -> i32;
    pub fn GetTextMetricsW(hdc: usize, tm: *mut TextMetric) -> i32;
    pub fn GetTextExtentPoint32W(hdc: usize, s: *const u16, n: i32, size: *mut [i32; 2]) -> i32;
    pub fn GetTextExtentExPointW(hdc: usize, s: *const u16, n: i32, max: i32, fit: *mut i32, dx: *mut i32, size: *mut [i32; 2]) -> i32;
    pub fn GetStockObject(i: i32) -> usize;
    fn GdiFlush() -> i32;
    pub fn ExtTextOutW(hdc: usize, x: i32, y: i32, opts: u32, rc: *const crate::text::Rect, s: *const u16, n: u32, dx: *const i32) -> i32;
    pub fn CreateSolidBrush(c: u32) -> usize;
    pub fn PatBlt(hdc: usize, x: i32, y: i32, cx: i32, cy: i32, rop: u32) -> i32;
    pub fn IntersectClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32;
    pub fn ExcludeClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32;
    pub fn SaveDC(hdc: usize) -> i32;
    pub fn RestoreDC(hdc: usize, n: i32) -> i32;
    pub fn SetTextAlign(hdc: usize, a: u32) -> u32;
    pub fn GetObjectW(h: usize, n: i32, out: *mut u8) -> i32;
    pub fn GetCurrentObject(hdc: usize, ty: u32) -> usize;
    pub fn SetViewportOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    pub fn GetClipBox(hdc: usize, r: *mut [i32; 4]) -> i32;
}

pub const SRCCOPY: u32 = 0x00CC_0020;
pub const DT_LEFT: u32 = 0;
pub const DT_CENTER: u32 = 0x1;
pub const DT_RIGHT: u32 = 0x2;
pub const DT_VCENTER: u32 = 0x4;
pub const DT_BOTTOM: u32 = 0x8;
pub const DT_WORDBREAK: u32 = 0x10;
pub const DT_SINGLELINE: u32 = 0x20;
pub const DT_EXPANDTABS: u32 = 0x40;
pub const DT_NOCLIP: u32 = 0x100;
pub const DT_CALCRECT: u32 = 0x400;
pub const DT_NOPREFIX: u32 = 0x800;
pub const DT_EDITCONTROL: u32 = 0x2000;
pub const DT_END_ELLIPSIS: u32 = 0x8000;
pub const DT_PATH_ELLIPSIS: u32 = 0x4000;
pub const DT_WORD_ELLIPSIS: u32 = 0x40000;
pub const DT_HIDEPREFIX: u32 = 0x10_0000;
pub const DSTINVERT: u32 = 0x0055_0009;
pub const TRANSPARENT: i32 = 1;
pub const OPAQUE: i32 = 2;
pub const SYSTEM_FONT: i32 = 13;
pub const DEFAULT_GUI_FONT: i32 = 17;

// The theme's colours for the controls (0xRRGGBB). Controls sit on the
// light client areas programs paint with the system colours, so they are
// light, with the accent for what is on, chosen or focused.

/// The accent: the theme's, unless the desktop's settings choose another
/// (Settings).
pub fn accent() -> u32 {
    crate::shell::accent()
}

/// The accent of a pushed button: the theme's own for its accent, else
/// the accent a sixth darker.
pub fn accent_pressed() -> u32 {
    let a = accent();
    if a == opos_winabi::theme::ACCENT & 0xFF_FFFF {
        return 0x3A74DB;
    }
    let ch = |s: u32| (((a >> s) & 0xFF) * 5 / 6) << s;
    ch(16) | ch(8) | ch(0)
}

/// The background of selected items and text (the accent).
pub fn selection() -> u32 {
    accent()
}
pub const ACCENT_TEXT: u32 = 0xFFFFFF;
pub const FACE: u32 = 0xFBFBFC;
pub const FACE_PRESSED: u32 = 0xE3E6EB;
pub const BORDER: u32 = 0xC3C8D0;
pub const BORDER_STRONG: u32 = 0x7E8794;
pub const DISABLED_FACE: u32 = 0xF2F3F5;
pub const DISABLED_BORDER: u32 = 0xD8DBE0;
pub const DISABLED_TEXT: u32 = 0x9EA3AC;
pub const TEXT: u32 = 0x1B1F26;
pub const TRACK: u32 = 0xEEF0F3;
pub const THUMB: u32 = 0xBFC4CC;
pub const THUMB_PRESSED: u32 = 0x8F97A4;
pub const ARROW: u32 = 0x6B7380;
pub const SELECTION_TEXT: u32 = 0xFFFFFF;
pub const SELECTION_INACTIVE: u32 = 0xD5DCE8;

/// COLORREF of 0xRRGGBB.
pub fn cref(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

/// 0xRRGGBB of a COLORREF.
pub fn rgb(c: u32) -> u32 {
    cref(c & 0xFF_FFFF)
}

/// `a` mixed with `b` by `k`/255.
pub fn mix(a: u32, b: u32, k: u32) -> u32 {
    let f = |s: u32| {
        let x = (a >> s) & 0xFF;
        let y = (b >> s) & 0xFF;
        ((x * (255 - k) + y * k + 127) / 255) << s
    };
    f(0) | f(8) | f(16)
}

/// Samples a pixel along each axis.
const S: i64 = 8;

/// The coverage (0-255) of pixel `(i, j)` by a shape (positions in
/// 1/32 pixel).
fn cover(i: i32, j: i32, inside: &impl Fn(i64, i64) -> bool) -> u32 {
    let mut n = 0;
    for sy in 0..S {
        let y = UNIT * i64::from(j) + (2 * sy + 1) * UNIT / (2 * S);
        for sx in 0..S {
            let x = UNIT * i64::from(i) + (2 * sx + 1) * UNIT / (2 * S);
            if inside(x, y) {
                n += 1;
            }
        }
    }
    ((n * 255 + S * S / 2) / (S * S)) as u32
}

pub struct Canvas {
    pub dc: usize,
    bmp: usize,
    old: usize,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Canvas {
    /// A canvas of `w x h` pixels (at least one).
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        let (w, h) = (w.max(1), h.max(1));
        let bi = BitmapInfoHeader { size: 40, width: w, height: -h, planes: 1, bits: 32, compression: 0, image_size: 0, xppm: 0, yppm: 0, used: 0, important: 0 };
        let mut raw: *mut u8 = core::ptr::null_mut();
        // SAFETY: plain calls with valid structures.
        unsafe {
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                return None;
            }
            let bmp = CreateDIBSection(dc, &bi as *const BitmapInfoHeader as *const u8, 0, &mut raw, 0, 0);
            let bits = raw as *mut u32;
            if bmp == 0 || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bmp);
            Some(Canvas { dc, bmp, old, bits, w, h })
        }
    }

    /// The pixels (after what gdi32 drew is done).
    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: a plain call; the section holds w * h pixels.
        unsafe {
            GdiFlush();
            core::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }

    /// Fills `r` with a brush (any kind, through user32's FillRect).
    pub fn brush(&mut self, r: [i32; 4], brush: usize) {
        // SAFETY: our DC and a valid rectangle.
        unsafe { crate::paint::FillRect(self.dc, &r, brush) };
    }

    /// Replaces `r` (clipped) with `c`.
    pub fn fill(&mut self, r: [i32; 4], c: u32) {
        let (w, h) = (self.w, self.h);
        let (x0, y0, x1, y1) = (r[0].max(0), r[1].max(0), r[2].min(w), r[3].min(h));
        let px = self.pixels();
        for y in y0..y1 {
            for x in x0..x1 {
                px[(y * w + x) as usize] = c;
            }
        }
    }

    /// A 1-pixel outline of `r`.
    pub fn frame(&mut self, r: [i32; 4], c: u32) {
        self.fill([r[0], r[1], r[2], r[1] + 1], c);
        self.fill([r[0], r[3] - 1, r[2], r[3]], c);
        self.fill([r[0], r[1], r[0] + 1, r[3]], c);
        self.fill([r[2] - 1, r[1], r[2], r[3]], c);
    }

    fn blend(&mut self, x: i32, y: i32, c: u32, k: u32) {
        if k == 0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let w = self.w;
        let px = self.pixels();
        let d = &mut px[(y * w + x) as usize];
        *d = if k >= 255 { c } else { mix(*d, c, k) };
    }

    /// Blends `c` over a shape within `r` (pixels): `inside` takes 1/32
    /// pixel positions; pixels `full` says lie wholly inside are not
    /// sampled.
    fn shape(&mut self, r: [i32; 4], c: u32, inside: impl Fn(i64, i64) -> bool, full: impl Fn(i32, i32) -> bool) {
        let (x0, y0, x1, y1) = (r[0].max(0), r[1].max(0), r[2].min(self.w), r[3].min(self.h));
        for y in y0..y1 {
            for x in x0..x1 {
                let k = if full(x, y) { 255 } else { cover(x, y, &inside) };
                self.blend(x, y, c, k);
            }
        }
    }

    /// A rounded rectangle filled with `c`.
    pub fn round(&mut self, r: [i32; 4], radius: i32, c: u32) {
        let rad = i64::from(radius.max(0).min((r[2] - r[0]) / 2).min((r[3] - r[1]) / 2));
        let (x0, y0, x1, y1) = (i64::from(r[0]) * UNIT, i64::from(r[1]) * UNIT, i64::from(r[2]) * UNIT, i64::from(r[3]) * UNIT);
        let rr = rad as i32;
        self.shape(r, c, |x, y| in_round_rect(x, y, x0, y0, x1, y1, rad * UNIT), |x, y| {
            !((x < r[0] + rr || x >= r[2] - rr) && (y < r[1] + rr || y >= r[3] - rr))
        });
    }

    /// The 1-pixel rim inside a rounded rectangle, in `c`.
    pub fn rim(&mut self, r: [i32; 4], radius: i32, c: u32) {
        self.ring(r, radius, 1, c);
    }

    /// A rim `width` pixels wide inside a rounded rectangle.
    pub fn ring(&mut self, r: [i32; 4], radius: i32, width: i32, c: u32) {
        let rad = i64::from(radius.max(0).min((r[2] - r[0]) / 2).min((r[3] - r[1]) / 2));
        let wd = i64::from(width);
        let (x0, y0, x1, y1) = (i64::from(r[0]) * UNIT, i64::from(r[1]) * UNIT, i64::from(r[2]) * UNIT, i64::from(r[3]) * UNIT);
        let inner = ((rad - wd).max(0)) * UNIT;
        let rr = rad as i32;
        let wi = width;
        self.shape(
            r,
            c,
            |x, y| in_round_rect(x, y, x0, y0, x1, y1, rad * UNIT) && !in_round_rect(x, y, x0 + wd * UNIT, y0 + wd * UNIT, x1 - wd * UNIT, y1 - wd * UNIT, inner),
            |x, y| {
                let corner = (x < r[0] + rr.max(wi) || x >= r[2] - rr.max(wi)) && (y < r[1] + rr.max(wi) || y >= r[3] - rr.max(wi));
                !corner && (x < r[0] + wi || x >= r[2] - wi || y < r[1] + wi || y >= r[3] - wi)
            },
        );
        // Pixels wholly inside the inner edge are left alone: `shape`
        // sampled or filled only the band.
    }

    /// A filled circle of diameter `d` (pixels) with its box's top-left at
    /// `(x, y)`.
    pub fn disc(&mut self, x: i32, y: i32, d: i32, c: u32) {
        let (x0, y0) = (i64::from(x) * UNIT, i64::from(y) * UNIT);
        let s = i64::from(d) * UNIT;
        self.shape([x, y, x + d, y + d], c, |px, py| in_round_rect(px, py, x0, y0, x0 + s, y0 + s, s / 2), |_, _| false);
    }

    /// A circle's rim `width` pixels wide.
    pub fn circle(&mut self, x: i32, y: i32, d: i32, width: i32, c: u32) {
        let (x0, y0) = (i64::from(x) * UNIT, i64::from(y) * UNIT);
        let s = i64::from(d) * UNIT;
        let w = i64::from(width) * UNIT;
        self.shape(
            [x, y, x + d, y + d],
            c,
            |px, py| in_round_rect(px, py, x0, y0, x0 + s, y0 + s, s / 2) && !in_round_rect(px, py, x0 + w, y0 + w, x0 + s - w, y0 + s - w, (s - 2 * w) / 2),
            |_, _| false,
        );
    }

    /// Lines through `pts` (1/32 pixel), `width` (1/32 pixel) across.
    pub fn stroke(&mut self, pts: &[(i64, i64)], width: i64, c: u32) {
        if pts.is_empty() {
            return;
        }
        let half = width / 2;
        let minx = pts.iter().map(|p| p.0).min().unwrap() - half;
        let maxx = pts.iter().map(|p| p.0).max().unwrap() + half;
        let miny = pts.iter().map(|p| p.1).min().unwrap() - half;
        let maxy = pts.iter().map(|p| p.1).max().unwrap() + half;
        let r = [(minx / UNIT) as i32 - 1, (miny / UNIT) as i32 - 1, (maxx / UNIT) as i32 + 2, (maxy / UNIT) as i32 + 2];
        let near = |x: i64, y: i64| {
            pts.windows(2).any(|s| {
                let (ax, ay, bx, by) = (s[0].0, s[0].1, s[1].0, s[1].1);
                let (dx, dy) = (bx - ax, by - ay);
                let len2 = dx * dx + dy * dy;
                let t = if len2 == 0 { 0 } else { (((x - ax) * dx + (y - ay) * dy) * 1024 / len2).clamp(0, 1024) };
                let (cx, cy) = (ax + dx * t / 1024, ay + dy * t / 1024);
                (x - cx) * (x - cx) + (y - cy) * (y - cy) <= half * half
            })
        };
        self.shape(r, c, near, |_, _| false);
    }

    /// Text in `font` and COLORREF `color`, laid out by DrawText in `r`;
    /// returns the height DrawText gives.
    pub fn text(&mut self, font: usize, color: u32, r: [i32; 4], s: &[u16], flags: u32) -> i32 {
        let mut rc = r;
        // SAFETY: our DC; the string's units.
        unsafe {
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, color);
            SetBkMode(self.dc, TRANSPARENT);
            let h = crate::text::DrawTextW(self.dc, s.as_ptr(), s.len() as i32, &mut rc as *mut [i32; 4] as *mut _, flags);
            SelectObject(self.dc, old);
            h
        }
    }

    /// Copies `r` of the canvas to `(x, y)` of `hdc`.
    pub fn blit(&self, hdc: usize, x: i32, y: i32) {
        // SAFETY: two valid DCs.
        unsafe { BitBlt(hdc, x, y, self.w, self.h, self.dc, 0, 0, SRCCOPY) };
    }

    /// Copies the part `r` (left, top, right, bottom) of the canvas to the
    /// same place in `hdc`.
    pub fn blit_part(&self, hdc: usize, r: [i32; 4]) {
        if r[2] > r[0] && r[3] > r[1] {
            // SAFETY: two valid DCs.
            unsafe { BitBlt(hdc, r[0], r[1], r[2] - r[0], r[3] - r[1], self.dc, r[0], r[1], SRCCOPY) };
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: the objects `new` made.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

/// The font a control draws with when it was given none (the system
/// font, as on Windows).
pub fn font_or_system(f: usize) -> usize {
    // SAFETY: a plain call.
    if f != 0 { f } else { unsafe { GetStockObject(SYSTEM_FONT) } }
}

/// The metrics of `font`.
pub fn metrics(font: usize) -> TextMetric {
    // SAFETY: a screen DC for measuring, released below.
    unsafe {
        let mut tm: TextMetric = core::mem::zeroed();
        let dc = CreateCompatibleDC(0);
        let old = SelectObject(dc, font_or_system(font));
        GetTextMetricsW(dc, &mut tm);
        SelectObject(dc, old);
        DeleteDC(dc);
        tm
    }
}

/// The size of `s` in `font`.
pub fn extent(font: usize, s: &[u16]) -> (i32, i32) {
    // SAFETY: as for `metrics`.
    unsafe {
        let mut sz = [0i32; 2];
        let dc = CreateCompatibleDC(0);
        let old = SelectObject(dc, font_or_system(font));
        GetTextExtentPoint32W(dc, s.as_ptr(), s.len() as i32, &mut sz);
        SelectObject(dc, old);
        DeleteDC(dc);
        (sz[0], sz[1])
    }
}

/// A memory DC with `font` selected, for measuring many strings; the font
/// is put back and the DC freed when it is dropped.
pub struct Measure {
    pub dc: usize,
    old: usize,
}

impl Measure {
    pub fn new(font: usize) -> Measure {
        // SAFETY: plain calls.
        unsafe {
            let dc = CreateCompatibleDC(0);
            let old = SelectObject(dc, font_or_system(font));
            Measure { dc, old }
        }
    }

    pub fn width(&self, s: &[u16]) -> i32 {
        let mut sz = [0i32; 2];
        // SAFETY: our DC, the string's units.
        unsafe { GetTextExtentPoint32W(self.dc, s.as_ptr(), s.len() as i32, &mut sz) };
        sz[0]
    }

    /// The x of each character's end in `s`.
    pub fn ends(&self, s: &[u16]) -> alloc::vec::Vec<i32> {
        let mut dx = alloc::vec![0i32; s.len()];
        let mut fit = 0;
        let mut sz = [0i32; 2];
        if !s.is_empty() {
            // SAFETY: as above, `dx` has room for every character.
            unsafe { GetTextExtentExPointW(self.dc, s.as_ptr(), s.len() as i32, i32::MAX, &mut fit, dx.as_mut_ptr(), &mut sz) };
        }
        dx
    }
}

impl Drop for Measure {
    fn drop(&mut self) {
        // SAFETY: the objects `new` made.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteDC(self.dc);
        }
    }
}

/// The check mark of a check box `size` pixels square at `(x, y)`.
pub fn check_mark(c: &mut Canvas, x: i32, y: i32, size: i32, color: u32) {
    let u = UNIT;
    let s = i64::from(size);
    let (ox, oy) = (i64::from(x) * u, i64::from(y) * u);
    let pts = [(ox + s * u * 25 / 100, oy + s * u * 52 / 100), (ox + s * u * 43 / 100, oy + s * u * 70 / 100), (ox + s * u * 76 / 100, oy + s * u * 32 / 100)];
    c.stroke(&pts, u * 3 / 2, color);
}

/// A chevron pointing `dir` (0 up, 1 down, 2 left, 3 right) centred in
/// `r`, `size` pixels across.
pub fn chevron(c: &mut Canvas, r: [i32; 4], size: i32, dir: u32, color: u32) {
    let u = UNIT;
    let cx = i64::from(r[0] + r[2]) * u / 2;
    let cy = i64::from(r[1] + r[3]) * u / 2;
    let a = i64::from(size) * u / 2;
    let b = a / 2;
    let pts = match dir {
        0 => [(cx - a, cy + b), (cx, cy - b), (cx + a, cy + b)],
        1 => [(cx - a, cy - b), (cx, cy + b), (cx + a, cy - b)],
        2 => [(cx + b, cy - a), (cx - b, cy), (cx + b, cy + a)],
        _ => [(cx - b, cy - a), (cx + b, cy), (cx - b, cy + a)],
    };
    c.stroke(&pts, u * 5 / 4, color);
}

/// Draws the 1-pixel focus rectangle of the theme (an accent rim) around
/// `r`.
pub fn focus_rim(c: &mut Canvas, r: [i32; 4]) {
    c.rim(r, 3, accent());
}
