//! The glass theme: how a window's frame, caption and caption buttons
//! are drawn, in the dark or the light mode.
//!
//! A decorated window is two layers: its shadow, and its body, an image
//! of the window's visible part (the window rectangle less its invisible
//! sizing area). The body holds the frame and caption drawn here and,
//! inside the frame, the pixels of the window's surface (the client area,
//! and whatever the program drew between it and the frame: edges, scroll
//! bars). The caption is glass: it is translucent and the scene blurs
//! what lies behind it. The frame's sizes and the caption buttons' places
//! come from `opos_winabi::frame`, which user32's metrics and hit test use
//! too; the colours and the look are OpOS's own (`opos_winabi::theme`'s
//! palettes: the desktop settings' `DS_LIGHT_APPS` chooses one).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_font::{Bitmap, Data, Face, Style};
use opos_gfx::paint::{self, Glyph, Mask};
use opos_gfx::shadow::Shadow;
use opos_gfx::{Image, Rect};
use opos_winabi::frame::{self, Buttons, WS_CAPTION, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZE, WS_MINIMIZEBOX};
use opos_winabi::gui::{SCENE_LEGACY, SceneWindow};
use opos_winabi::theme as t;
use opos_winabi::user::{CA_SHADOW, DS_LIGHT_APPS, DS_LIGHT_SYSTEM, FRAME_ACTIVE, FRAME_BUTTON, FRAME_BUTTON_SHIFT, FRAME_PRESSED};

static OP_SANS: &[u8] = include_bytes!("../../fonts/OpSans-Regular.ttf");

/// Hit-test codes of the caption buttons.
pub const HTMINBUTTON: u8 = 8;
pub const HTMAXBUTTON: u8 = 9;
pub const HTCLOSE: u8 = 20;

pub fn rect_of(r: [i32; 4]) -> Rect {
    Rect::from_edges(r[0], r[1], r[2], r[3])
}

/// Where a window's parts are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Geometry {
    /// The window rectangle (screen).
    pub window: Rect,
    /// What is drawn (screen): the body layer's rectangle.
    pub visible: Rect,
    /// Inside the frame (body image coordinates): the surface shows here.
    pub inner: Rect,
    /// The caption bar (body image coordinates; empty without one).
    pub caption: Rect,
    /// The caption buttons (body image coordinates).
    pub buttons: Buttons,
    /// The frame is drawn: a border, maybe a caption.
    pub framed: bool,
    /// Rounded corners and a shadow.
    pub rounded: bool,
    pub maximized: bool,
    pub minimized: bool,
    pub style: u32,
}

/// How far past the screen a window's body image goes: its rounded
/// corners and frame stay out of sight while the image stays the size of
/// the screen, however large the window (a popup may be 65535 pixels a
/// side on Windows: 16 GiB as an image).
const OFF_SCREEN: i32 = 256;

impl Geometry {
    /// The geometry of `e` shown on `screen`.
    pub fn of(e: &SceneWindow, screen: Rect) -> Geometry {
        let legacy = e.flags & SCENE_LEGACY != 0;
        let (style, ex) = (e.style, e.ex_style);
        let (b, top) = frame::size(style, ex, legacy);
        let w = rect_of(e.rect);
        let maximized = style & WS_MAXIMIZE != 0;
        let minimized = style & WS_MINIMIZE != 0;
        let caption = style & WS_CAPTION == WS_CAPTION;
        let visible = if maximized && b > 0 {
            Rect::from_edges(w.x0 + b, w.y0 + b, w.x1 - b, w.y1 - b)
        } else {
            let inv = frame::invisible(style, ex, legacy);
            // (A window may lie at the end of the numbers.)
            Rect::from_edges(w.x0.saturating_add(inv), w.y0, w.x1.saturating_sub(inv), w.y1.saturating_sub(inv))
        }
        .intersect(&screen.inflate(OFF_SCREEN));
        // Inside the frame, and the client area wherever WM_NCCALCSIZE put
        // it.
        let framed_in = Rect::from_edges(w.x0 + b, w.y0 + top, w.x1 - b, w.y1 - b);
        let client = rect_of(e.client);
        let inner = framed_in.bounds(&client).intersect(&visible);
        let (ox, oy) = (visible.x0, visible.y0);
        let caption_r = if caption && inner.y0 > visible.y0 { Rect::from_edges(0, 0, visible.width(), inner.y0 - visible.y0) } else { Rect::EMPTY };
        let mut buttons = frame::buttons(w.width(), style, ex, legacy);
        for p in [&mut buttons.sysmenu, &mut buttons.minimize, &mut buttons.maximize, &mut buttons.close] {
            if let Some(r) = p.as_mut() {
                *r = [r[0] + w.x0 - ox, r[1] + w.y0 - oy, r[2] + w.x0 - ox, r[3] + w.y0 - oy];
            }
        }
        let framed = b > 0 || caption;
        let rounded = framed && !maximized && (caption || frame::sizing(style, legacy));
        Geometry {
            window: w,
            visible,
            inner: inner.offset(-ox, -oy),
            caption: caption_r,
            buttons,
            framed,
            rounded,
            maximized,
            minimized,
            style,
        }
    }

    /// The caption button at body image point (x, y).
    pub fn button_at(&self, x: i32, y: i32) -> u8 {
        let on = |p: Option<[i32; 4]>| p.is_some_and(|p| x >= p[0] && x < p[2] && y >= p[1] && y < p[3]);
        if on(self.buttons.close) {
            HTCLOSE
        } else if on(self.buttons.maximize) {
            HTMAXBUTTON
        } else if on(self.buttons.minimize) {
            HTMINBUTTON
        } else {
            0
        }
    }

    pub fn radius(&self) -> u32 {
        if self.rounded { t::WINDOW_RADIUS } else { 0 }
    }
}

/// What the frame shows besides its geometry.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Look {
    pub active: bool,
    /// The light mode's colours (else the dark mode's).
    pub light: bool,
    /// The caption button under the cursor (hit code, 0: none).
    pub hover: u8,
    /// The caption button held down and drawn pressed (0: none).
    pub pressed: u8,
}

impl Look {
    /// The look of `e` under desktop settings `ds`: the apps' mode, or
    /// for the shell's floating windows (composed with a shadow of their
    /// own, `CA_SHADOW`: they have no frame, only that shadow) the
    /// shell's.
    pub fn of(e: &SceneWindow, hover: u8, ds: u32) -> Look {
        let held = ((e.frame & FRAME_BUTTON) >> FRAME_BUTTON_SHIFT) as u8;
        let mode = if e.compose & CA_SHADOW != 0 { DS_LIGHT_SYSTEM } else { DS_LIGHT_APPS };
        Look { active: e.frame & FRAME_ACTIVE != 0, light: ds & mode != 0, hover, pressed: if e.frame & FRAME_PRESSED != 0 { held } else { 0 } }
    }

    fn colors(&self) -> &'static t::Palette {
        t::palette(self.light)
    }
}

/// The shadow a window casts (None: it casts none; else the corner
/// radius of its shape), as a layer: (rectangle, content), in the light
/// mode's or the dark mode's strength.
pub fn shadow(visible: Rect, radius: Option<u32>, active: bool, light: bool) -> Option<(Rect, Shadow)> {
    let radius = radius?;
    if visible.is_empty() {
        return None;
    }
    let p = t::palette(light);
    let (blur, dy, alpha) = if active { p.shadow_active } else { p.shadow_inactive };
    let reach = Shadow::reach(blur);
    let r = Rect::from_edges(visible.x0 - reach, visible.y0 - reach, visible.x1 + reach, visible.y1 + reach + dy);
    let local = visible.offset(-r.x0, -r.y0);
    Some((r, Shadow { shape: local.offset(0, dy), radius, blur, alpha, hole: local, hole_radius: radius }))
}

/// Caption text and the frame's drawing, with what it keeps between
/// frames (the font, rasterized glyphs, masks).
pub struct Painter {
    face: Option<Face>,
    style: Style,
    /// Rasterized glyphs and advances by glyph index.
    glyphs: BTreeMap<u16, (Bitmap, i32)>,
    /// Caption glyphs by kind.
    marks: Vec<(Glyph, Mask)>,
    /// The rim of a small square with the window's corners: its four
    /// corners are the rim's.
    corner_rim: Mask,
    icon: Mask,
    icon_rim: Mask,
    button_fill: BTreeMap<(i32, i32), Mask>,
    /// Coverage made a little heavier for light text on dark glass.
    boost: [u8; 256],
}

impl Painter {
    pub fn new() -> Painter {
        let face = Face::new(Data::Static(OP_SANS)).ok();
        let r = t::WINDOW_RADIUS;
        let mut boost = [0u8; 256];
        for (c, b) in boost.iter_mut().enumerate() {
            let c = c as u32;
            *b = (c + c * (255 - c) / 510) as u8;
        }
        Painter {
            face,
            style: Style::new(f64::from(t::CAPTION_PPEM)),
            glyphs: BTreeMap::new(),
            marks: [Glyph::Minimize, Glyph::Maximize, Glyph::Restore, Glyph::Close].iter().map(|&g| (g, paint::glyph(g, t::GLYPH_SIZE as u32))).collect(),
            corner_rim: paint::rim(2 * r + 2, 2 * r + 2, r),
            icon: paint::round_rect(14, 12, 2),
            icon_rim: {
                // The rim within the icon's own shape.
                let (shape, mut rim) = (paint::round_rect(14, 12, 2), paint::rim(14, 12, 2));
                for (r, s) in rim.cover.iter_mut().zip(&shape.cover) {
                    *r = ((u32::from(*r) * u32::from(*s) + 127) / 255) as u8;
                }
                rim
            },
            button_fill: BTreeMap::new(),
            boost,
        }
    }

    fn mark(&self, g: Glyph) -> &Mask {
        &self.marks.iter().find(|m| m.0 == g).unwrap().1
    }

    /// A glyph of the caption font: its bitmap and advance.
    fn glyph(&mut self, ch: u32) -> Option<&(Bitmap, i32)> {
        let face = self.face.as_ref()?;
        let gid = face.font.glyph_index(ch);
        if !self.glyphs.contains_key(&gid) {
            let mut b = face.render(gid, &self.style);
            for v in &mut b.data {
                *v = self.boost[*v as usize];
            }
            let adv = face.advance_px(gid, &self.style);
            self.glyphs.insert(gid, (b, adv));
        }
        self.glyphs.get(&gid)
    }

    /// The width of `text` in caption pixels.
    fn width(&mut self, text: &[u32]) -> i32 {
        text.iter().map(|&c| self.glyph(c).map_or(0, |g| g.1)).sum()
    }

    /// Draws `text` with its baseline at `y`, from `x`, clipped to `clip`;
    /// what does not fit ends in an ellipsis.
    fn text(&mut self, img: &mut Image, text: &[u32], x: i32, y: i32, clip: Rect, color: u32) {
        let room = clip.x1 - x;
        let mut chars: Vec<u32> = text.to_vec();
        if self.width(&chars) > room {
            let dots = self.width(&[0x2026]);
            while !chars.is_empty() && self.width(&chars) + dots > room {
                chars.pop();
            }
            while chars.last() == Some(&u32::from(b' ')) {
                chars.pop();
            }
            chars.push(0x2026);
        }
        let c = paint::tint(color, 255);
        let mut pen = x;
        for ch in chars {
            let Some((b, adv)) = self.glyph(ch).map(|(b, a)| (b.clone(), *a)) else { continue };
            if b.width > 0 {
                paint::blend_cover(img, pen + b.left, y + b.top, b.width, b.height, &b.data, c, Some(clip));
            }
            pen += adv;
        }
    }

    /// Draws the rim (1-pixel border) of `r` with corners of `radius`
    /// (this painter's radius or none), only on rows `[y0, y1)`: with
    /// `inside` empty, the straight parts' and the corners' pixels outside
    /// `inner`; else only the corners' pixels inside both `inner` and
    /// `inside` (see [`Painter::rim_inside`]).
    #[allow(clippy::too_many_arguments)]
    fn rim(&self, img: &mut Image, r: Rect, rounded: bool, color: u32, y0: i32, y1: i32, inner: Rect, inside: Rect) {
        let c = paint::tint(color, 255);
        let rows = Rect::from_edges(r.x0, y0.max(r.y0), r.x1, y1.min(r.y1));
        if rows.is_empty() {
            return;
        }
        let k = if rounded { t::WINDOW_RADIUS as i32 + 1 } else { 0 };
        // Never over the program's pixels: a window whose client area
        // takes in its edge (a menu popup's WM_NCCALCSIZE gives it the
        // whole window) draws its own border, and a line blended over it
        // would depend on whether the frame or the program's pixels came
        // last.
        let line = |img: &mut Image, l: Rect| l.intersect(&rows).subtract(&inner, |p| paint::fill(img, p, c));
        let outside = inside.is_empty();
        // Straight parts.
        if outside {
            line(img, Rect::from_edges(r.x0 + k, r.y0, r.x1 - k, r.y0 + 1));
            line(img, Rect::from_edges(r.x0 + k, r.y1 - 1, r.x1 - k, r.y1));
            line(img, Rect::from_edges(r.x0, r.y0 + k, r.x0 + 1, r.y1 - k));
            line(img, Rect::from_edges(r.x1 - 1, r.y0 + k, r.x1, r.y1 - k));
        }
        if k == 0 {
            return;
        }
        // The corners, from the small square's rim.
        let m = &self.corner_rim;
        let n = m.width as i32;
        for (sx, sy, dx, dy) in [(0, 0, r.x0, r.y0), (n - k, 0, r.x1 - k, r.y0), (0, n - k, r.x0, r.y1 - k), (n - k, n - k, r.x1 - k, r.y1 - k)] {
            for j in 0..k {
                let y = dy + j;
                if y < rows.y0 || y >= rows.y1 || y < 0 || y >= img.height as i32 {
                    continue;
                }
                for i in 0..k {
                    let x = dx + i;
                    if x < 0 || x >= img.width as i32 {
                        continue;
                    }
                    // Blended over what is there: the frame's own pixels
                    // (set just before) outside, the program's (copied
                    // just before) inside.
                    let program = inner.contains_point(x, y);
                    if program == outside || (program && !inside.contains_point(x, y)) {
                        continue;
                    }
                    let cov = u32::from(m.at((sx + i) as u32, (sy + j) as u32));
                    if cov > 0 {
                        let p = img.row_mut(y as u32);
                        p[x as usize] = opos_gfx::pixel::over(opos_gfx::pixel::scale(c, cov), p[x as usize]);
                    }
                }
            }
        }
    }

    /// Draws the frame (everything outside `g.inner`) into `img` (the
    /// body image, `g.visible`'s size); the inside is left alone.
    pub fn frame(&mut self, img: &mut Image, g: &Geometry, look: &Look, title: &[u16]) {
        if !g.framed {
            return;
        }
        let all = Rect::new(0, 0, img.width as i32, img.height as i32);
        let p = look.colors();
        let fill = paint::tint(if look.active { p.frame_active } else { p.frame_inactive }, 255);
        let mut pieces = Vec::new();
        all.subtract(&g.inner, |r| pieces.push(r));
        for r in pieces {
            // The caption is drawn below.
            let r2 = if g.caption.is_empty() { r } else { Rect::from_edges(r.x0, r.y0.max(g.caption.y1), r.x1, r.y1) };
            if !r2.is_empty() {
                paint::set(img, r2, fill);
            }
        }
        if !g.maximized {
            let border = if look.active { p.border_active } else { p.border_inactive };
            self.rim(img, all, g.rounded, border, g.caption.y1, all.y1, g.inner, Rect::EMPTY);
        }
        self.caption(img, g, look, title);
    }

    /// Draws the rim where a corner's curve crosses the client area, over
    /// the program's pixels in `area` (body image coordinates), which must
    /// have just been copied from its surface: the rim is blended over
    /// them, so it is drawn once after each copy and never again over the
    /// same pixels (the frame is drawn again in place when the look or
    /// caption changes, and the program paints when it likes; blending
    /// twice, or not at all, would make the corners depend on which came
    /// last).
    pub fn rim_inside(&self, img: &mut Image, g: &Geometry, look: &Look, area: Rect) {
        if !g.framed || g.maximized || !g.rounded {
            return;
        }
        let area = area.intersect(&g.inner);
        if area.is_empty() {
            return;
        }
        let all = Rect::new(0, 0, img.width as i32, img.height as i32);
        let p = look.colors();
        let border = if look.active { p.border_active } else { p.border_inactive };
        self.rim(img, all, g.rounded, border, g.caption.y1, all.y1, g.inner, area);
    }

    /// Draws the caption bar (glass tint, rim, icon, title, buttons).
    pub fn caption(&mut self, img: &mut Image, g: &Geometry, look: &Look, title: &[u16]) {
        let cap = g.caption;
        if cap.is_empty() {
            return;
        }
        let p = look.colors();
        let tint = paint::tint(if look.active { p.caption_active } else { p.caption_inactive }, 255);
        paint::set(img, cap, tint);
        if !g.maximized {
            let border = if look.active { p.border_active } else { p.border_inactive };
            self.rim(img, Rect::new(0, 0, img.width as i32, img.height as i32), g.rounded, border, cap.y0, cap.y1, g.inner, Rect::EMPTY);
        }
        let glyph = if look.active { p.glyph_active } else { p.glyph_inactive };
        // The buttons' row: the system menu button's, else the frame's.
        let row = g.buttons.close.or(g.buttons.sysmenu).map_or(cap.y1 - frame::CY_SIZE - 1, |b| b[1]);
        let mut left = g.inner.x0 + 8;
        if let Some(s) = g.buttons.sysmenu {
            // The icon: a window, its title bar in the accent colour.
            let (ix, iy) = (s[0] + (s[2] - s[0] - 14) / 2, s[1] + (s[3] - s[1] - 12) / 2);
            let accent = paint::tint(t::ACCENT, 255);
            let face = paint::tint(p.icon_face, 255);
            paint::blend_mask(img, ix, iy, &self.icon, face);
            paint::fill(img, Rect::new(ix + 1, iy + 1, 12, 3), accent);
            paint::blend_mask(img, ix, iy, &self.icon_rim, paint::tint(glyph, 200));
            left = s[0] + t::TITLE_LEFT;
        }
        // The title, up to the first button.
        let right = [g.buttons.minimize, g.buttons.maximize, g.buttons.close].iter().flatten().map(|b| b[0]).min().unwrap_or(cap.x1 - 8) - 8;
        let text: Vec<u32> = char::decode_utf16(title.iter().copied()).map(|c| u32::from(c.unwrap_or('\u{FFFD}'))).collect();
        let color = if look.active { p.text_active } else { p.text_inactive };
        let clip = Rect::from_edges(left, cap.y0, right, cap.y1);
        if clip.width() > 0 {
            self.text(img, &text, left, row + t::CAPTION_BASELINE, clip, color);
        }
        // The buttons.
        let disabled = |code: u8| match code {
            HTMINBUTTON => g.style & WS_MINIMIZEBOX == 0,
            HTMAXBUTTON => g.style & WS_MAXIMIZEBOX == 0,
            _ => false,
        };
        for (code, place) in [(HTMINBUTTON, g.buttons.minimize), (HTMAXBUTTON, g.buttons.maximize), (HTCLOSE, g.buttons.close)] {
            let Some(b) = place else { continue };
            let off = disabled(code);
            let state = if off {
                0
            } else if look.pressed == code {
                2
            } else if look.hover == code && look.pressed == 0 {
                1
            } else {
                0
            };
            let fill = match (code, state) {
                (HTCLOSE, 1) => Some(t::CLOSE_HOVER),
                (HTCLOSE, 2) => Some(t::CLOSE_PRESSED),
                (_, 1) => Some(p.button_hover),
                (_, 2) => Some(p.button_pressed),
                _ => None,
            };
            let r = Rect::from_edges(b[0] + 1, b[1] + 1, b[2] - 1, b[3] - 1);
            if let Some(f) = fill {
                let m = self.button_fill.entry((r.width(), r.height())).or_insert_with(|| paint::round_rect(r.width() as u32, r.height() as u32, t::BUTTON_RADIUS));
                paint::blend_mask(img, r.x0, r.y0, m, paint::tint(f, 255));
            }
            let kind = match code {
                HTMINBUTTON => Glyph::Minimize,
                HTMAXBUTTON if g.maximized => Glyph::Restore,
                HTMAXBUTTON => Glyph::Maximize,
                _ => Glyph::Close,
            };
            let gc = if code == HTCLOSE && state > 0 { 0xFFFF_FFFF } else { glyph };
            let k = if off { 110 } else if state == 2 { 200 } else { 255 };
            let s = t::GLYPH_SIZE;
            let (gx, gy) = (b[0] + (b[2] - b[0] - s) / 2, b[1] + (b[3] - b[1] - s) / 2);
            let mark = self.mark(kind).clone();
            paint::blend_mask(img, gx, gy, &mark, paint::tint(gc, k));
        }
    }
}

/// The squares at a body image's four corners (`g.visible`'s size) where
/// the rim's curves lie: what [`Painter::rim_inside`] must draw again after
/// the frame is drawn in place with another look.
pub fn rim_corners(g: &Geometry) -> [Rect; 4] {
    let (w, h) = (g.visible.width(), g.visible.height());
    let k = t::WINDOW_RADIUS as i32 + 1;
    [Rect::from_edges(0, 0, k, k), Rect::from_edges(w - k, 0, w, k), Rect::from_edges(0, h - k, k, h), Rect::from_edges(w - k, h - k, w, h)]
}

/// A window's body image: transparent, the size of its visible part.
pub fn body_image(g: &Geometry) -> Image {
    let mut img = Image::new(g.visible.width().max(0) as u32, g.visible.height().max(0) as u32, 0);
    img.opaque = false;
    img
}
