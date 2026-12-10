//! Drawing with gdi32 and user32 in plain colours (0xRRGGBB, as the
//! theme writes them; GDI's COLORREF is 0x00BBGGRR).

use crate::sys::*;
use alloc::vec::Vec;

/// COLORREF of 0xRRGGBB.
pub fn cref(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

/// `a` mixed with `b`, `k`/256 of the way to `b` (0xRRGGBB).
pub fn mix(a: u32, b: u32, k: u32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xFF, (b >> s) & 0xFF);
        ((x * (256 - k) + y * k) / 256) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// A device context to draw on (the caller's; nothing is restored but
/// what the helpers select themselves).
#[derive(Clone, Copy)]
pub struct Dc(pub usize);

impl Dc {
    /// Fills `r` with `rgb`.
    pub fn fill(&self, r: [i32; 4], rgb: u32) {
        // SAFETY: plain calls; the brush is deleted after use.
        unsafe {
            let b = CreateSolidBrush(cref(rgb));
            FillRect(self.0, &r, b);
            DeleteObject(b);
        }
    }

    /// A one-pixel frame around the inside of `r`.
    pub fn frame(&self, r: [i32; 4], rgb: u32) {
        // SAFETY: plain calls; the brush is deleted after use.
        unsafe {
            let b = CreateSolidBrush(cref(rgb));
            FrameRect(self.0, &r, b);
            DeleteObject(b);
        }
    }

    /// A horizontal line from x0 up to x1 at y.
    pub fn hline(&self, x0: i32, x1: i32, y: i32, rgb: u32) {
        self.fill([x0, y, x1, y + 1], rgb);
    }

    /// A filled shape: `f` draws it with a pen and a brush of `rgb` (no
    /// pen if `outline` is None, else that colour).
    fn shape(&self, fill: Option<u32>, outline: Option<(u32, i32)>, f: impl FnOnce()) {
        // SAFETY: plain calls; what was selected is put back and what was
        // made is deleted.
        unsafe {
            let pen = outline.map(|(c, w)| CreatePen(0, w, cref(c)));
            let brush = fill.map(|c| CreateSolidBrush(cref(c)));
            let old_pen = SelectObject(self.0, pen.unwrap_or(GetStockObject(NULL_PEN)));
            let old_brush = SelectObject(self.0, brush.unwrap_or(GetStockObject(NULL_BRUSH)));
            f();
            SelectObject(self.0, old_pen);
            SelectObject(self.0, old_brush);
            for o in pen.into_iter().chain(brush) {
                DeleteObject(o);
            }
        }
    }

    /// A polygon filled with `rgb`, without an outline.
    pub fn polygon(&self, pts: &[[i32; 2]], rgb: u32) {
        // SAFETY: the points live through the call.
        self.shape(Some(rgb), None, || unsafe {
            Polygon(self.0, pts.as_ptr(), pts.len() as i32);
        });
    }

    /// A polyline `width` pixels wide.
    pub fn polyline(&self, pts: &[[i32; 2]], rgb: u32, width: i32) {
        // SAFETY: the points live through the call.
        self.shape(None, Some((rgb, width)), || unsafe {
            Polyline(self.0, pts.as_ptr(), pts.len() as i32);
        });
    }

    /// A rounded rectangle: filled with `fill` (if any), outlined with
    /// `outline` `width` pixels wide (if any); corners `radius` round.
    pub fn round(&self, r: [i32; 4], radius: i32, fill: Option<u32>, outline: Option<(u32, i32)>) {
        // SAFETY: plain calls.
        self.shape(fill, outline, || unsafe {
            RoundRect(self.0, r[0], r[1], r[2], r[3], 2 * radius, 2 * radius);
        });
    }

    /// A filled circle in `r`.
    pub fn disc(&self, r: [i32; 4], rgb: u32) {
        // SAFETY: plain calls.
        self.shape(Some(rgb), None, || unsafe {
            Ellipse(self.0, r[0], r[1], r[2], r[3]);
        });
    }

    /// `text` in `r` in `rgb`, with DT_* `format` (single line,
    /// vertically centred and cut with an ellipsis are added).
    pub fn text(&self, text: &str, r: [i32; 4], rgb: u32, format: u32) {
        let t: Vec<u16> = text.encode_utf16().collect();
        let mut r = r;
        // SAFETY: the text and the rectangle live through the call.
        unsafe {
            SetBkMode(self.0, TRANSPARENT);
            SetTextColor(self.0, cref(rgb));
            DrawTextW(self.0, t.as_ptr(), t.len() as i32, &mut r, format | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
    }

    /// Selects font `f`; returns the one it replaces.
    pub fn font(&self, f: usize) -> usize {
        // SAFETY: a plain call.
        unsafe { SelectObject(self.0, f) }
    }
}

/// A picture drawn off the screen and copied to the window's device
/// context at once, so that nothing half drawn is ever seen.
pub struct Offscreen {
    target: usize,
    pub dc: Dc,
    bitmap: usize,
    old: usize,
    r: [i32; 4],
}

impl Offscreen {
    /// For `r` of the window device context `target` (the off-screen
    /// picture's origin is r's top-left corner).
    pub fn new(target: usize, r: [i32; 4]) -> Option<Offscreen> {
        let (w, h) = ((r[2] - r[0]).max(1), (r[3] - r[1]).max(1));
        // SAFETY: plain calls; everything made is released in drop.
        unsafe {
            let dc = CreateCompatibleDC(target);
            if dc == 0 {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(target, w, h);
            if bitmap == 0 {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            Some(Offscreen { target, dc: Dc(dc), bitmap, old, r })
        }
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        let r = self.r;
        // SAFETY: the objects `new` made.
        unsafe {
            BitBlt(self.target, r[0], r[1], r[2] - r[0], r[3] - r[1], self.dc.0, 0, 0, SRCCOPY);
            SelectObject(self.dc.0, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc.0);
        }
    }
}

/// The GUI font every control and text of these programs uses.
pub fn gui_font() -> usize {
    // SAFETY: a plain call.
    unsafe { GetStockObject(DEFAULT_GUI_FONT) }
}

/// A bold font of `pixels` (character height) in the family of the GUI
/// font.
pub fn bold_font(pixels: i32) -> usize {
    let face = wide("Segoe UI");
    // SAFETY: a terminated face name.
    let f = unsafe { CreateFontW(-pixels, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr()) };
    if f == 0 { gui_font() } else { f }
}

/// A font of the GUI font's family, `pixels` high (character height),
/// of `weight` (400 regular, 700 bold).
pub fn font(pixels: i32, weight: i32) -> usize {
    let face = wide("Segoe UI");
    // SAFETY: a terminated face name.
    let f = unsafe { CreateFontW(-pixels, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr()) };
    if f == 0 { gui_font() } else { f }
}

impl Dc {
    /// How wide `text` is in the selected font.
    pub fn text_width(&self, text: &str) -> i32 {
        let t: Vec<u16> = text.encode_utf16().collect();
        let mut size = [0i32; 2];
        // SAFETY: the text and the out size live through the call.
        unsafe { GetTextExtentPoint32W(self.0, t.as_ptr(), t.len() as i32, &mut size) };
        size[0]
    }
}

impl Dc {
    /// A polygon filled with `fill` and outlined one pixel wide in
    /// `outline`.
    pub fn polygon_framed(&self, pts: &[[i32; 2]], fill: u32, outline: u32) {
        // SAFETY: the points live through the call.
        self.shape(Some(fill), Some((outline, 1)), || unsafe {
            Polygon(self.0, pts.as_ptr(), pts.len() as i32);
        });
    }
}
