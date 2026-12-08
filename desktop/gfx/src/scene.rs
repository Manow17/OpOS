//! Layers, damage and the composition of a frame.
//!
//! A [`Scene`] is a background colour and a stack of [`Layer`]s, bottom
//! first. Every change to a layer adds the screen area it covered and
//! covers to the scene's damage; [`Scene::compose`] redraws only the
//! damage. For each damaged rectangle it starts at the topmost layer that
//! hides the whole rectangle (opaque content at full opacity, away from
//! rounded corners), so what lies below is never drawn.
//!
//! A pixel of a layer is `over(scale(content, k), below)` where `k` is the
//! layer's opacity, multiplied (with [`div255`]) by the corner coverage
//! near rounded corners. Drawing in spans or pixel by pixel, all at once
//! or by damage, gives the same bits.

use crate::corner::{CornerMask, clamp_radius};
use crate::image::{Image, Target};
use crate::pixel::{self, div255, over, scale};
use crate::rect::Rect;
use crate::region::Region;
use alloc::vec::Vec;

pub enum Content {
    /// One premultiplied colour everywhere.
    Solid(u32),
    /// Pixels drawn from the layer's top-left corner; beyond the image the
    /// layer is transparent.
    Image(Image),
}

pub struct Layer {
    pub id: u32,
    /// Where the layer is on the screen.
    pub rect: Rect,
    /// 0 (invisible) to 255 (as the content is).
    pub opacity: u8,
    /// Corner radius in pixels (at most half the shorter side is used).
    pub radius: u32,
    pub visible: bool,
    pub content: Content,
}

impl Layer {
    fn shows(&self) -> bool {
        self.visible && self.opacity > 0 && !self.rect.is_empty()
    }

    /// The part of the screen the layer can change.
    fn extent(&self) -> Rect {
        match &self.content {
            Content::Solid(_) => self.rect,
            Content::Image(img) => self.rect.intersect(&Rect::new(self.rect.x0, self.rect.y0, img.width as i32, img.height as i32)),
        }
    }

    fn radius_used(&self) -> u32 {
        clamp_radius(self.radius, self.rect.width() as u32, self.rect.height() as u32)
    }

    /// True if the layer hides everything below it in `r`.
    fn covers_opaquely(&self, r: &Rect) -> bool {
        if !self.shows() || self.opacity != 255 {
            return false;
        }
        let opaque = match &self.content {
            Content::Solid(c) => c >> 24 == 255,
            Content::Image(img) => img.opaque,
        };
        if !opaque {
            return false;
        }
        let e = self.extent();
        let k = self.radius_used() as i32;
        let wide = Rect::from_edges(e.x0 + k, e.y0, e.x1 - k, e.y1);
        let tall = Rect::from_edges(e.x0, e.y0 + k, e.x1, e.y1 - k);
        wide.contains(r) || tall.contains(r)
    }
}

/// What the last composition did.
#[derive(Clone, Copy, Default, Debug)]
pub struct ComposeStats {
    /// Damaged rectangles drawn.
    pub rects: u32,
    /// Pixels of the damage.
    pub damage_pixels: u64,
    /// Pixels written, all layers counted (overdraw included).
    pub pixels_drawn: u64,
    /// Layer spans skipped because an opaque layer above hid them.
    pub layers_hidden: u32,
}

pub struct Scene {
    pub width: u32,
    pub height: u32,
    background: u32,
    layers: Vec<Layer>,
    masks: Vec<CornerMask>,
    damage: Region,
    next_id: u32,
    pub stats: ComposeStats,
}

impl Scene {
    /// A scene of `width x height` pixels over an opaque `background`
    /// colour; all of it is damaged.
    pub fn new(width: u32, height: u32, background: u32) -> Scene {
        let mut s = Scene {
            width,
            height,
            background: background | 0xFF00_0000,
            layers: Vec::new(),
            masks: Vec::new(),
            damage: Region::new(),
            next_id: 1,
            stats: ComposeStats::default(),
        };
        s.damage_all();
        s
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn damage_all(&mut self) {
        self.damage.clear();
        self.damage.add(self.bounds());
    }

    /// Adds `r` (screen coordinates) to the damage.
    pub fn damage(&mut self, r: Rect) {
        self.damage.add(r.intersect(&self.bounds()));
    }

    pub fn pending_damage(&self) -> &Region {
        &self.damage
    }

    pub fn set_background(&mut self, color: u32) {
        self.background = color | 0xFF00_0000;
        self.damage_all();
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    pub fn layer(&self, id: u32) -> Option<&Layer> {
        self.index(id).map(|i| &self.layers[i])
    }

    fn ensure_mask(&mut self, i: usize) {
        let r = self.layers[i].radius_used();
        if r > 0 && !self.masks.iter().any(|m| m.radius == r) {
            self.masks.push(CornerMask::new(r));
        }
    }

    fn damage_layer_extent(&mut self, i: usize) {
        if self.layers[i].shows() {
            let e = self.layers[i].extent();
            self.damage(e);
        }
    }

    /// Adds a layer on top; returns its id.
    pub fn add(&mut self, rect: Rect, content: Content, opacity: u8, radius: u32) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.layers.push(Layer { id, rect, opacity, radius, visible: true, content });
        let i = self.layers.len() - 1;
        self.ensure_mask(i);
        self.damage_layer_extent(i);
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.damage_layer_extent(i);
        self.layers.remove(i);
        true
    }

    /// Changes something of a layer that alters what it covers or how.
    fn change(&mut self, id: u32, f: impl FnOnce(&mut Layer)) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.damage_layer_extent(i);
        f(&mut self.layers[i]);
        self.ensure_mask(i);
        self.damage_layer_extent(i);
        true
    }

    pub fn set_rect(&mut self, id: u32, rect: Rect) -> bool {
        self.change(id, |l| l.rect = rect)
    }

    pub fn move_to(&mut self, id: u32, x: i32, y: i32) -> bool {
        self.change(id, |l| l.rect = Rect::new(x, y, l.rect.width(), l.rect.height()))
    }

    pub fn set_opacity(&mut self, id: u32, opacity: u8) -> bool {
        self.change(id, |l| l.opacity = opacity)
    }

    pub fn set_radius(&mut self, id: u32, radius: u32) -> bool {
        self.change(id, |l| l.radius = radius)
    }

    pub fn set_visible(&mut self, id: u32, visible: bool) -> bool {
        self.change(id, |l| l.visible = visible)
    }

    pub fn set_content(&mut self, id: u32, content: Content) -> bool {
        self.change(id, |l| l.content = content)
    }

    /// Moves a layer to the top of the stack.
    pub fn raise(&mut self, id: u32) -> bool {
        let Some(i) = self.index(id) else { return false };
        let l = self.layers.remove(i);
        self.layers.push(l);
        self.damage_layer_extent(self.layers.len() - 1);
        true
    }

    /// Moves a layer to the bottom of the stack.
    pub fn lower(&mut self, id: u32) -> bool {
        let Some(i) = self.index(id) else { return false };
        let l = self.layers.remove(i);
        self.layers.insert(0, l);
        self.damage_layer_extent(0);
        true
    }

    /// The image of an image layer, to draw into; report what changed with
    /// [`damage_content`](Self::damage_content).
    pub fn image_mut(&mut self, id: u32) -> Option<&mut Image> {
        let i = self.index(id)?;
        match &mut self.layers[i].content {
            Content::Image(img) => Some(img),
            Content::Solid(_) => None,
        }
    }

    /// Marks `r` (in the layer's own coordinates) as changed.
    pub fn damage_content(&mut self, id: u32, r: Rect) {
        let Some(i) = self.index(id) else { return };
        let l = &self.layers[i];
        if l.shows() {
            let s = r.offset(l.rect.x0, l.rect.y0).intersect(&l.extent());
            self.damage(s);
        }
    }

    /// Draws the damage into `t` and returns it (the damage is cleared).
    pub fn compose(&mut self, t: &mut Target) -> Region {
        let mut damage = core::mem::take(&mut self.damage);
        damage.clip(t.bounds());
        let mut stats = ComposeStats::default();
        for r in damage.rects() {
            stats.rects += 1;
            stats.damage_pixels += r.area();
            let base = self.layers.iter().rposition(|l| l.covers_opaquely(r));
            let first = match base {
                Some(i) => {
                    stats.layers_hidden += self.layers[..i].iter().filter(|l| l.shows() && l.extent().overlaps(r)).count() as u32;
                    i
                }
                None => {
                    for y in r.y0..r.y1 {
                        pixel::fill(t.span(y, r.x0, r.x1), self.background);
                    }
                    stats.pixels_drawn += r.area();
                    0
                }
            };
            for l in &self.layers[first..] {
                if !l.shows() {
                    continue;
                }
                let c = l.extent().intersect(r);
                if c.is_empty() {
                    continue;
                }
                let radius = l.radius_used();
                let mask = if radius > 0 { self.masks.iter().find(|m| m.radius == radius) } else { None };
                draw_layer(l, c, mask, t);
                stats.pixels_drawn += c.area();
            }
        }
        self.stats = stats;
        damage
    }

    /// Damages the whole screen and draws it.
    pub fn compose_full(&mut self, t: &mut Target) -> Region {
        self.damage_all();
        self.compose(t)
    }
}

/// Content pixel `(lx, ly)` of a layer (inside its extent).
#[inline]
fn content_at(l: &Layer, lx: u32, ly: u32) -> u32 {
    match &l.content {
        Content::Solid(c) => *c,
        Content::Image(img) => img.get(lx, ly),
    }
}

/// Draws the part `c` (screen coordinates, inside the layer's extent) of
/// layer `l`.
fn draw_layer(l: &Layer, c: Rect, mask: Option<&CornerMask>, t: &mut Target) {
    let (w, h) = (l.rect.width() as u32, l.rect.height() as u32);
    let k = u32::from(l.opacity);
    let r = mask.map_or(0, |m| m.radius as i32);
    for y in c.y0..c.y1 {
        let ly = (y - l.rect.y0) as u32;
        if r > 0 && (ly < r as u32 || ly >= h - r as u32) {
            let m = mask.unwrap();
            let left = Rect::from_edges(l.rect.x0, y, l.rect.x0 + r, y + 1).intersect(&c);
            let right = Rect::from_edges(l.rect.x1 - r, y, l.rect.x1, y + 1).intersect(&c);
            let mid = Rect::from_edges(l.rect.x0 + r, y, l.rect.x1 - r, y + 1).intersect(&c);
            for part in [left, right] {
                for x in part.x0..part.x1 {
                    let lx = (x - l.rect.x0) as u32;
                    let kk = div255(k * u32::from(m.at(lx, ly, w, h)));
                    let d = &mut t.span(y, x, x + 1)[0];
                    *d = over(scale(content_at(l, lx, ly), kk), *d);
                }
            }
            if !mid.is_empty() {
                span(l, y, ly, mid.x0, mid.x1, k, t);
            }
        } else {
            span(l, y, ly, c.x0, c.x1, k, t);
        }
    }
}

/// Pixels `[x0, x1)` of screen row `y` (layer row `ly`), away from corners.
#[inline]
fn span(l: &Layer, y: i32, ly: u32, x0: i32, x1: i32, k: u32, t: &mut Target) {
    let dst = t.span(y, x0, x1);
    match &l.content {
        Content::Solid(c) => pixel::blend_solid(dst, if k == 255 { *c } else { scale(*c, k) }),
        Content::Image(img) => {
            let row = img.row(ly);
            let src = &row[(x0 - l.rect.x0) as usize..(x1 - l.rect.x0) as usize];
            if img.opaque && k == 255 {
                pixel::copy(dst, src);
            } else {
                pixel::blend_scaled(dst, src, k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::tests::Rng;
    use std::vec;
    use std::vec::Vec;

    const W: u32 = 96;
    const H: u32 = 72;

    /// The definition, pixel by pixel, bottom to top, no shortcuts.
    fn reference(s: &Scene) -> Vec<u32> {
        let mut out = vec![s.background; (W * H) as usize];
        for l in &s.layers {
            if !l.shows() {
                continue;
            }
            let e = l.extent();
            let r = l.radius_used();
            let mask = (r > 0).then(|| CornerMask::new(r));
            for y in e.y0.max(0)..e.y1.min(H as i32) {
                for x in e.x0.max(0)..e.x1.min(W as i32) {
                    let (lx, ly) = ((x - l.rect.x0) as u32, (y - l.rect.y0) as u32);
                    let cov = mask.as_ref().map_or(255, |m| m.at(lx, ly, l.rect.width() as u32, l.rect.height() as u32));
                    let k = div255(u32::from(l.opacity) * u32::from(cov));
                    let p = &mut out[(y as u32 * W + x as u32) as usize];
                    *p = pixel::reference::over(pixel::reference::scale(content_at(l, lx, ly), k), *p);
                }
            }
        }
        out
    }

    fn rand_color(g: &mut Rng) -> u32 {
        match g.below(3) {
            0 => 0xFF00_0000 | g.next() as u32,
            _ => pixel::premultiply(g.next() as u32),
        }
    }

    fn rand_content(g: &mut Rng, w: u32, h: u32) -> Content {
        if g.below(2) == 0 {
            return Content::Solid(rand_color(g));
        }
        let opaque = g.below(2) == 0;
        let iw = (w as i64 + g.below(9) as i64 - 4).max(1) as u32;
        let ih = (h as i64 + g.below(9) as i64 - 4).max(1) as u32;
        let mut img = Image::new(iw, ih, 0);
        let (a, b) = (rand_color(g), rand_color(g));
        for y in 0..ih {
            for x in 0..iw {
                let mut p = if (x / 3 + y / 5) % 2 == 0 { a } else { pixel::premultiply(((x * 255 / iw) << 24) | (b & 0xFF_FFFF)) };
                if opaque {
                    p |= 0xFF00_0000;
                    p = (p & 0xFF00_0000) | (p & 0xFF_FFFF);
                }
                img.put(x, y, p);
            }
        }
        img.opaque = opaque;
        Content::Image(img)
    }

    fn rand_rect(g: &mut Rng) -> Rect {
        Rect::new(g.below(W as u64 + 20) as i32 - 10, g.below(H as u64 + 20) as i32 - 10, g.below(60) as i32 + 1, g.below(50) as i32 + 1)
    }

    #[test]
    fn damage_updates_match_full_redraws_and_the_reference() {
        for seed in 1..=12u64 {
            let mut g = Rng::new(seed * 7919);
            let mut scene = Scene::new(W, H, 0x203040);
            let mut inc = vec![0u32; (W * H) as usize];
            let mut full = vec![0u32; (W * H) as usize];
            scene.compose(&mut Target::new(W, H, W as usize, &mut inc));
            let mut ids: Vec<u32> = Vec::new();
            for step in 0..150 {
                let pick = |g: &mut Rng, ids: &[u32]| ids[g.below(ids.len() as u64) as usize];
                match g.below(11) {
                    _ if ids.is_empty() => {}
                    0 => {
                        let id = pick(&mut g, &ids);
                        let r = rand_rect(&mut g);
                        scene.move_to(id, r.x0, r.y0);
                    }
                    1 => {
                        let id = pick(&mut g, &ids);
                        let o = [0u8, 40, 128, 200, 255][g.below(5) as usize];
                        scene.set_opacity(id, o);
                    }
                    2 => {
                        let id = pick(&mut g, &ids);
                        scene.set_radius(id, g.below(20) as u32);
                    }
                    3 => {
                        let id = pick(&mut g, &ids);
                        if g.below(2) == 0 { scene.raise(id) } else { scene.lower(id) };
                    }
                    4 => {
                        let id = pick(&mut g, &ids);
                        let v = g.below(3) != 0;
                        scene.set_visible(id, v);
                    }
                    5 => {
                        let id = pick(&mut g, &ids);
                        scene.remove(id);
                        ids.retain(|&x| x != id);
                    }
                    6 | 7 => {
                        let id = pick(&mut g, &ids);
                        let r = rand_rect(&mut g).offset(10, 10);
                        let c = rand_color(&mut g);
                        if let Some(img) = scene.image_mut(id) {
                            let local = Rect::new(r.x0 % 40, r.y0 % 30, r.width() / 2, r.height() / 2);
                            img.fill_rect(local, if img.opaque { c | 0xFF00_0000 } else { c });
                            scene.damage_content(id, local);
                        }
                    }
                    8 => {
                        let id = pick(&mut g, &ids);
                        let r = rand_rect(&mut g);
                        let c = rand_content(&mut g, r.width() as u32, r.height() as u32);
                        scene.set_rect(id, r);
                        scene.set_content(id, c);
                    }
                    _ => {}
                }
                if g.below(3) == 0 || ids.len() < 2 {
                    let r = rand_rect(&mut g);
                    let c = rand_content(&mut g, r.width() as u32, r.height() as u32);
                    let o = [255u8, 255, 180, 90][g.below(4) as usize];
                    ids.push(scene.add(r, c, o, g.below(16) as u32));
                }
                if g.below(2) == 0 {
                    scene.compose(&mut Target::new(W, H, W as usize, &mut inc));
                    let want = reference(&scene);
                    scene.damage_all();
                    scene.compose(&mut Target::new(W, H, W as usize, &mut full));
                    assert!(inc == full, "seed {seed} step {step}: damage-limited frame differs from a full redraw");
                    assert!(full == want, "seed {seed} step {step}: frame differs from the reference");
                }
            }
        }
    }

    #[test]
    fn opaque_layers_hide_what_is_below() {
        let mut s = Scene::new(W, H, 0);
        let below = s.add(Rect::new(10, 10, 40, 40), Content::Solid(0xFF11_2233), 255, 0);
        s.add(Rect::new(0, 0, W as i32, H as i32), Content::Solid(0xFF44_5566), 255, 0);
        let mut buf = vec![0u32; (W * H) as usize];
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert_eq!(s.stats.pixels_drawn, u64::from(W * H), "only the top layer is drawn");
        assert_eq!(s.stats.layers_hidden, 1);
        s.set_opacity(below, 100);
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert_eq!(s.stats.damage_pixels, 1600);
        assert_eq!(s.stats.pixels_drawn, 1600);
        assert!(buf.iter().all(|&p| p == 0xFF44_5566));
    }

    #[test]
    fn rounded_corners_let_the_background_through() {
        let mut s = Scene::new(64, 64, 0x000000);
        s.add(Rect::new(0, 0, 64, 64), Content::Solid(0xFFFF_FFFF), 255, 16);
        let mut buf = vec![0u32; 64 * 64];
        s.compose(&mut Target::new(64, 64, 64, &mut buf));
        assert_eq!(buf[0], 0xFF00_0000, "outer corner pixel shows the background");
        assert_eq!(buf[63], 0xFF00_0000);
        assert_eq!(buf[64 * 63], 0xFF00_0000);
        assert_eq!(buf[64 * 64 - 1], 0xFF00_0000);
        assert_eq!(buf[32 * 64 + 32], 0xFFFF_FFFF);
        assert_eq!(buf[32], 0xFFFF_FFFF, "edge away from the corners is covered");
        let edge = buf[4 * 64 + 4]; // on the arc: partly covered, grey
        assert!(edge & 0xFF > 0 && edge & 0xFF < 255, "{edge:08x}");
    }
}
