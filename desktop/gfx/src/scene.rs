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
//! near rounded corners. Four things extend that:
//!
//! * **Glass.** A layer may have a glass area: there the content is drawn
//!   over the blurred backdrop (what the layers below make, blurred as
//!   [`crate::blur`] defines it on the whole screen), and the result is
//!   the layer's pixel. A change behind glass reaches the glass's pixels
//!   up to the blur's reach, so the damage grows by that much inside glass
//!   areas before a frame is drawn. A glass layer's blurred backdrop is
//!   kept between frames while nothing below it changes (each layer has a
//!   version, bumped by every change): a frame whose damage in the glass
//!   is the layer's own (its content, or its size in an animation) takes
//!   its backdrop from there. A layer whose damage moves over an unchanged
//!   backdrop, and a scaled one with nothing kept, has its whole glass
//!   area blurred, at full size, so that the next frames find theirs in
//!   it; when the backdrop changed, only the damage is blurred.
//! * **Shadows** ([`Content::Shadow`]) are drawn from tables, not images.
//! * **Chains' pictures** ([`Content::Frame`]) are read where they lie, in
//!   memory the program shares.
//! * **Scaling.** A layer with a destination rectangle (`dest`) is drawn
//!   into it instead of its own rectangle, its image sampled bilinearly
//!   (for animations).
//!
//! Drawing in spans or pixel by pixel, all at once or by damage, gives the
//! same bits.
//!
//! A renderer that does not draw with [`Scene::compose`] takes the damage
//! ([`Scene::take_damage`]), reads what of each layer's content is new
//! ([`Layer::changed`]) and says so ([`Scene::seen`]).

use crate::blur;
use crate::corner::{CornerMask, clamp_radius};
use crate::image::Image;
use crate::pixel;
use crate::rect::Rect;
use crate::region::Region;
use crate::shadow::{self, Shadow, ShadowTables};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_gputypes::Format;

mod compose;

pub use compose::ComposeStats;
use compose::{Blurred, Scratch};

pub enum Content {
    /// One premultiplied colour everywhere.
    Solid(u32),
    /// Pixels drawn from the layer's top-left corner; beyond the image the
    /// layer is transparent.
    Image(Image),
    /// A soft shadow (layer coordinates).
    Shadow(Shadow),
    /// A picture of a chain, read where it lies; like an image otherwise.
    Frame(Frame),
}

impl Content {
    /// The size of its picture (None: it has none and fills the layer).
    fn size(&self) -> Option<(u32, u32)> {
        match self {
            Content::Image(i) => Some((i.width, i.height)),
            Content::Frame(f) => Some((f.width, f.height)),
            Content::Solid(_) | Content::Shadow(_) => None,
        }
    }
}

/// A picture of a window's chain, in a section mapped read-only: `height`
/// rows of `width` pixels, `stride` bytes apart, from `base` on.
///
/// Whoever puts one into a scene keeps those bytes mapped until another
/// content has taken its place (and until the renderer has released it).
#[derive(Clone, Copy)]
pub struct Frame {
    pub base: *const u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// DXGI's number. The CPU draws BGRA, BGRX and RGBA of 8 bits; a
    /// picture in another format shows nothing there.
    pub format: u32,
    /// The section and where the picture begins in it, for a GPU.
    pub section: u64,
    pub offset: u64,
    /// Its alpha does not count.
    pub opaque: bool,
    pub chain: u32,
    pub buffer: u32,
    pub serial: u64,
}

// SAFETY: the pixels are only read, and stay mapped while the frame is in
// a scene (see above).
unsafe impl Send for Frame {}
// SAFETY: as above.
unsafe impl Sync for Frame {}

impl Frame {
    const BGRA: u32 = Format::Bgra8Unorm as u32;
    const BGRX: u32 = Format::Bgrx8Unorm as u32;
    const RGBA: u32 = Format::Rgba8Unorm as u32;

    /// Whether the CPU can draw it.
    fn readable(&self) -> bool {
        self.width > 0 && self.height > 0 && !self.base.is_null() && self.stride as usize >= self.width as usize * 4 && matches!(self.format, Self::BGRA | Self::BGRX | Self::RGBA)
    }

    fn hides(&self) -> bool {
        self.opaque || self.format == Self::BGRX
    }

    /// Its pixels from (x, y) on, as many as `out` holds, as BGRA.
    pub fn read(&self, x: u32, y: u32, out: &mut [u32]) {
        assert!(self.readable() && y < self.height && x as usize + out.len() <= self.width as usize);
        let at = y as usize * self.stride as usize + x as usize * 4;
        let fill = if self.hides() { 0xFF00_0000 } else { 0 };
        // SAFETY: inside the picture, which is mapped (see `Frame`).
        unsafe { pixel::read(out, self.base.byte_add(at), fill) };
        if self.format == Self::RGBA {
            out.iter_mut().for_each(|p| *p = (*p & 0xFF00_FF00) | ((*p >> 16) & 0xFF) | ((*p & 0xFF) << 16));
        }
    }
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
    /// The glass area, in the layer's coordinates (empty: none).
    pub glass: Rect,
    /// A part known to be opaque (layer coordinates), for hiding what is
    /// below; None: the content says (an opaque image or colour).
    pub opaque: Option<Rect>,
    /// Drawn scaled into this screen rectangle instead of `rect`.
    pub dest: Option<Rect>,
    /// Drawn only inside this screen rectangle, whose corners are rounded
    /// with this radius, instead of the layer's own. It is where it says on
    /// the screen, also with `dest`: a layer is scaled first, then clipped,
    /// so one that moves with an animated layer needs a clip for each frame.
    pub clip: Option<(Rect, u32)>,
    /// Drawn only in these parts of the screen, besides the clip: what lies
    /// outside them belongs to others (a child window's siblings).
    pub within: Option<Region>,
    /// Bumped by every change (the scene's counter): what a kept blurred
    /// backdrop of a glass layer above depends on.
    version: u64,
    /// What of the content changed since [`Scene::seen`].
    changed: Region,
}

pub use crate::pixel::lerp;

/// Where destination pixel `i` of `dst` samples a source of `src` pixels:
/// (first, second, weight of the second in 256ths). The pixel's centre
/// maps to `(i + 0.5) * src / dst - 0.5`, clamped to the source.
#[inline]
pub fn sample_at(i: i32, src: i32, dst: i32) -> (i32, i32, u32) {
    let u = ((2 * i64::from(i) + 1) * i64::from(src) * 32768) / i64::from(dst.max(1)) - 32768;
    let u = u.clamp(0, (i64::from(src) - 1).max(0) << 16);
    let a = (u >> 16) as i32;
    (a, (a + 1).min(src - 1), ((u >> 8) & 0xFF) as u32)
}

/// How far from the screen's corner an edge of a scaled layer may be.
const FARTHEST: i32 = 1 << 20;

impl Layer {
    /// Changes with anything that can change the layer's own pixels or
    /// where they are (its place in the stack is the scene's); no two
    /// scenes give the same.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// What of its content changed since [`Scene::seen`] (the layer's own
    /// coordinates; all of it when it is new).
    pub fn changed(&self) -> &Region {
        &self.changed
    }

    /// The whole content, in the layer's own coordinates.
    fn content_rect(&self) -> Rect {
        match self.content.size() {
            Some((w, h)) => Rect::new(0, 0, w as i32, h as i32),
            None => Rect::new(0, 0, self.rect.width(), self.rect.height()),
        }
    }

    /// True if any of it is on the screen.
    ///
    /// A scaled one with an edge beyond [`FARTHEST`] shows nothing: its size
    /// cannot be counted any more. (A program may give its window any place.)
    pub fn shows(&self) -> bool {
        // (An image with no pixels shows nothing, scaled or not.)
        let empty = match &self.content {
            Content::Image(i) => i.width == 0 || i.height == 0,
            Content::Frame(f) => !f.readable(),
            Content::Solid(_) | Content::Shadow(_) => false,
        };
        let far = |v: i32| !(-FARTHEST..=FARTHEST).contains(&v);
        let lost = self.dest.is_some_and(|d| [d.x0, d.y0, d.x1, d.y1].into_iter().any(far));
        self.visible && self.opacity > 0 && !empty && !lost && !self.screen_rect().is_empty()
    }

    /// Where the layer is drawn: its rectangle, or its destination.
    pub fn screen_rect(&self) -> Rect {
        self.dest.unwrap_or(self.rect)
    }

    /// The part of the screen the layer can change.
    pub fn extent(&self) -> Rect {
        let all = match (self.content.size(), self.dest) {
            (_, Some(d)) => d,
            (Some((w, h)), None) => self.rect.intersect(&Rect::new(self.rect.x0, self.rect.y0, w as i32, h as i32)),
            _ => self.rect,
        };
        let all = self.clip.map_or(all, |(c, _)| all.intersect(&c));
        self.within.as_ref().map_or(all, |w| all.intersect(&w.bounds()))
    }

    /// The rectangles of `r`, a part of the extent, in which it is drawn.
    pub fn drawn_in(&self, r: Rect) -> impl Iterator<Item = Rect> + '_ {
        let parts = self.within.as_ref().map(|w| w.rects().iter().map(move |p| p.intersect(&r)));
        let all = self.within.is_none().then_some(r);
        parts.into_iter().flatten().chain(all).filter(|r| !r.is_empty())
    }

    /// The screen rectangle whose corners are rounded, and their radius: the
    /// clip's, or the layer's own.
    pub fn corners(&self) -> (Rect, u32) {
        let (r, radius) = self.clip.unwrap_or((self.screen_rect(), self.radius));
        (r, clamp_radius(radius, r.width().max(0) as u32, r.height().max(0) as u32))
    }

    /// A rectangle of the layer's own coordinates on the screen (through
    /// the destination when scaled).
    fn to_screen(&self, r: Rect) -> Rect {
        match self.dest {
            None => r.offset(self.rect.x0, self.rect.y0),
            Some(d) => {
                let (sw, sh) = (self.rect.width().max(1), self.rect.height().max(1));
                let (dw, dh) = (d.width(), d.height());
                let mx = |x: i32| d.x0 + ((i64::from(x) * i64::from(dw) + i64::from(sw) / 2) / i64::from(sw)) as i32;
                let my = |y: i32| d.y0 + ((i64::from(y) * i64::from(dh) + i64::from(sh) / 2) / i64::from(sh)) as i32;
                Rect::from_edges(mx(r.x0), my(r.y0), mx(r.x1), my(r.y1))
            }
        }
    }

    /// The glass area on the screen.
    pub fn glass_area(&self) -> Rect {
        if self.glass.is_empty() || !self.shows() {
            return Rect::EMPTY;
        }
        self.to_screen(self.glass).intersect(&self.extent())
    }

    /// The glass area on the screen as it is at full size (where a scaled
    /// layer is going), and as it is now.
    pub fn full_glass_area(&self) -> Rect {
        let g = self.glass_area();
        if g.is_empty() || self.dest.is_none() {
            return g;
        }
        g.bounds(&self.glass.offset(self.rect.x0, self.rect.y0).intersect(&self.rect))
    }

    /// True if the layer hides everything below it in `r`.
    pub fn covers_opaquely(&self, r: &Rect) -> bool {
        if !self.shows() || self.opacity != 255 || self.dest.is_some() {
            return false;
        }
        let e = match self.opaque {
            Some(o) => o.offset(self.rect.x0, self.rect.y0).intersect(&self.extent()),
            None => {
                let opaque = match &self.content {
                    Content::Solid(c) => c >> 24 == 255,
                    Content::Image(img) => img.opaque,
                    Content::Frame(f) => f.hides(),
                    Content::Shadow(_) => false,
                };
                if !opaque {
                    return false;
                }
                self.extent()
            }
        };
        let g = self.glass_area();
        if g.overlaps(r) || self.within.as_ref().is_some_and(|w| !w.rects().iter().any(|p| p.contains(r))) {
            return false;
        }
        let (sr, k) = self.corners();
        let k = k as i32;
        let wide = Rect::from_edges(sr.x0 + k, sr.y0, sr.x1 - k, sr.y1).intersect(&e);
        let tall = Rect::from_edges(sr.x0, sr.y0 + k, sr.x1, sr.y1 - k).intersect(&e);
        wide.contains(r) || tall.contains(r)
    }
}

pub struct Scene {
    pub width: u32,
    pub height: u32,
    background: u32,
    layers: Vec<Layer>,
    masks: Vec<CornerMask>,
    shadows: Vec<ShadowTables>,
    /// The box radius of the backdrop blur (half pixels, three passes).
    blur_radius: u32,
    damage: Region,
    next_id: u32,
    /// The last version given to a changed layer.
    version: u64,
    /// Glass layers' blurred backdrops, kept between frames.
    kept: Vec<Blurred>,
    pub stats: ComposeStats,
    scratch: Scratch,
}

/// Scenes made so far: each numbers its versions from a place of its own.
static SCENES: AtomicU64 = AtomicU64::new(0);

/// The default box radius of the backdrop blur: a Gaussian of about 11
/// pixels (see [`crate::blur`]).
pub const BLUR_RADIUS: u32 = 5;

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
            shadows: Vec::new(),
            blur_radius: BLUR_RADIUS,
            damage: Region::new(),
            next_id: 1,
            version: SCENES.fetch_add(1, Ordering::Relaxed) << 40,
            kept: Vec::new(),
            stats: ComposeStats::default(),
            scratch: Scratch::default(),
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

    /// The damage a frame must draw, for a renderer of its own: with what
    /// it reaches behind glass; the scene's is cleared.
    pub fn take_damage(&mut self) -> Region {
        self.take_damage_in(self.bounds())
    }

    fn take_damage_in(&mut self, screen: Rect) -> Region {
        let mut damage = core::mem::take(&mut self.damage);
        damage.clip(screen);
        // Behind glass, a change reaches the blur's reach further.
        let reach = blur::reach(self.blur_radius);
        for l in &self.layers {
            let a = l.glass_area().intersect(&screen);
            if a.is_empty() {
                continue;
            }
            let mut add = Region::new();
            for d in damage.rects() {
                let e = d.inflate(reach).intersect(&a);
                if !e.is_empty() {
                    add.add(e);
                }
            }
            damage.add_region(&add);
        }
        damage
    }

    /// A renderer has read every layer's changes ([`Layer::changed`]).
    pub fn seen(&mut self) {
        for l in &mut self.layers {
            l.changed.clear();
        }
    }

    pub fn background(&self) -> u32 {
        self.background
    }

    /// Gives the scene another size; all of it is damaged.
    pub fn resize(&mut self, width: u32, height: u32) {
        (self.width, self.height) = (width, height);
        // (A blurred backdrop depends on where the screen ends.)
        self.kept.clear();
        self.damage_all();
    }

    pub fn set_background(&mut self, color: u32) {
        self.background = color | 0xFF00_0000;
        self.damage_all();
    }

    pub fn blur_radius(&self) -> u32 {
        self.blur_radius
    }

    /// Sets the blur's box radius (at most [`blur::MAX_RADIUS`]).
    pub fn set_blur_radius(&mut self, r: u32) {
        self.blur_radius = r.min(blur::MAX_RADIUS);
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

    fn ensure_mask(&mut self, r: u32) {
        if r > 0 && !self.masks.iter().any(|m| m.radius == r) {
            self.masks.push(CornerMask::new(r));
        }
    }

    fn ensure_tables(&mut self, i: usize) {
        let r = self.layers[i].corners().1;
        self.ensure_mask(r);
        if let Content::Shadow(sh) = self.layers[i].content {
            let (sr, hr) = (shadow::shape_radius(&sh), shadow::hole_radius(&sh));
            self.ensure_mask(hr);
            if !self.shadows.iter().any(|t| t.radius == sr && t.blur == sh.blur) {
                self.shadows.push(ShadowTables::new(sr, sh.blur));
            }
        }
    }

    /// Marks layer `i` changed.
    fn bump(&mut self, i: usize) {
        self.version += 1;
        self.layers[i].version = self.version;
    }

    /// What glass layer `i`'s backdrop depends on: the background, the
    /// blur and the layers below, each with its version (FNV-1a).
    fn below_stamp(&self, i: usize) -> u64 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut mix = |v: u64| {
            for b in v.to_le_bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
            }
        };
        mix(u64::from(self.background));
        mix(u64::from(self.blur_radius));
        for l in &self.layers[..i] {
            mix(u64::from(l.id));
            mix(l.version);
        }
        h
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
        self.layers.push(Layer { id, rect, opacity, radius, visible: true, content, glass: Rect::EMPTY, opaque: None, dest: None, clip: None, within: None, version: 0, changed: Region::new() });
        let i = self.layers.len() - 1;
        self.changed_whole(i);
        self.bump(i);
        self.ensure_tables(i);
        self.damage_layer_extent(i);
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.damage_layer_extent(i);
        self.layers.remove(i);
        true
    }

    /// Marks all of layer `i`'s content changed.
    fn changed_whole(&mut self, i: usize) {
        let l = &mut self.layers[i];
        l.changed = Region::from_rect(l.content_rect());
    }

    /// Changes something of a layer that alters what it covers or how.
    fn change(&mut self, id: u32, f: impl FnOnce(&mut Layer)) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.damage_layer_extent(i);
        f(&mut self.layers[i]);
        self.bump(i);
        self.ensure_tables(i);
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
        let Some(i) = self.index(id) else { return false };
        self.change(id, |l| l.content = content);
        self.changed_whole(i);
        true
    }

    /// The next picture of a chain's layer. Where it is like the one
    /// before in size and format, only `damage` (the layer's own
    /// coordinates; empty: everything) changes.
    pub fn set_frame(&mut self, id: u32, frame: Frame, damage: &[Rect]) -> bool {
        let Some(i) = self.index(id) else { return false };
        let like = matches!(&self.layers[i].content, Content::Frame(f) if (f.width, f.height, f.format, f.opaque) == (frame.width, frame.height, frame.format, frame.opaque));
        if !like || damage.is_empty() {
            return self.set_content(id, Content::Frame(frame));
        }
        self.layers[i].content = Content::Frame(frame);
        for r in damage {
            self.damage_content(id, *r);
        }
        true
    }

    /// Makes `glass` (layer coordinates; empty for none) the layer's glass
    /// area.
    pub fn set_glass(&mut self, id: u32, glass: Rect) -> bool {
        self.change(id, |l| l.glass = glass)
    }

    /// Says which part of the layer is opaque (None: as its content says).
    /// Only what is hidden changes, not a pixel: no damage.
    pub fn set_opaque(&mut self, id: u32, opaque: Option<Rect>) -> bool {
        let Some(i) = self.index(id) else { return false };
        self.layers[i].opaque = opaque;
        true
    }

    /// Draws the layer scaled into `dest` (None: in its own rectangle).
    pub fn set_dest(&mut self, id: u32, dest: Option<Rect>) -> bool {
        self.change(id, |l| l.dest = dest)
    }

    /// Draws the layer only inside a rounded rectangle of the screen (None:
    /// all of it, with its own corners).
    pub fn set_clip(&mut self, id: u32, clip: Option<(Rect, u32)>) -> bool {
        if self.layer(id).is_some_and(|l| l.clip == clip) {
            return true;
        }
        self.change(id, |l| l.clip = clip)
    }

    /// Draws the layer only in these parts of the screen (None: all of it).
    pub fn set_within(&mut self, id: u32, within: Option<Region>) -> bool {
        if self.layer(id).is_some_and(|l| l.within == within) {
            return true;
        }
        self.change(id, |l| l.within = within)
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

    /// Moves layer `id` to just below layer `above`.
    pub fn place_below(&mut self, id: u32, above: u32) -> bool {
        let Some(i) = self.index(id) else { return false };
        if self.index(above).is_none() || id == above {
            return false;
        }
        let l = self.layers.remove(i);
        let j = self.index(above).unwrap_or(self.layers.len());
        self.layers.insert(j, l);
        self.damage_layer_extent(j);
        true
    }

    /// The image of an image layer, to draw into; report what changed with
    /// [`damage_content`](Self::damage_content).
    pub fn image_mut(&mut self, id: u32) -> Option<&mut Image> {
        let i = self.index(id)?;
        self.bump(i);
        match &mut self.layers[i].content {
            Content::Image(img) => Some(img),
            _ => None,
        }
    }

    /// Marks `r` (in the layer's own coordinates) as changed.
    pub fn damage_content(&mut self, id: u32, r: Rect) {
        let Some(i) = self.index(id) else { return };
        self.bump(i);
        let own = r.intersect(&self.layers[i].content_rect());
        self.layers[i].changed.add(own);
        let l = &self.layers[i];
        if l.shows() {
            let s = match l.dest {
                // Scaled: a sampled pixel reaches one pixel further.
                Some(_) => l.to_screen(r.inflate(1)).inflate(1),
                None => r.offset(l.rect.x0, l.rect.y0),
            }
            .intersect(&l.extent());
            self.damage(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Target;
    use crate::pixel::div255;
    use crate::region::tests::Rng;
    use crate::share::tests::Threads;
    use std::vec;
    use std::vec::Vec;

    const W: u32 = 96;
    const H: u32 = 72;

    /// Blurs a whole screen by the definition (see `blur`), using the
    /// library's function on the whole screen at once.
    fn blur_screen(img: &[u32], r: u32) -> Vec<u32> {
        let screen = Rect::new(0, 0, W as i32, H as i32);
        let mut out = vec![0u32; (W * H) as usize];
        blur::blur(img, screen, screen, r, screen, &mut out);
        out
    }

    /// The shadow's alpha at a layer pixel, by its definition.
    fn shadow_alpha(sh: &Shadow, x: i32, y: i32) -> u32 {
        let k = shadow::kernel(sh.blur);
        let reach = 3 * sh.blur as i32;
        let sr = shadow::shape_radius(sh);
        let m = (sr > 0).then(|| CornerMask::new(sr));
        let mut v = 0u64;
        for yy in y - reach..=y + reach {
            for xx in x - reach..=x + reach {
                if sh.shape.contains_point(xx, yy) {
                    let cov = m.as_ref().map_or(255, |m| m.at((xx - sh.shape.x0) as u32, (yy - sh.shape.y0) as u32, sh.shape.width() as u32, sh.shape.height() as u32));
                    v += u64::from(cov) * k[(x - xx + reach) as usize] * k[(y - yy + reach) as usize];
                }
            }
        }
        let n = (2 * sh.blur as u64 + 1).pow(3);
        let full = 255 * n * n;
        let mut a = ((v * u64::from(sh.alpha) * 2 + full) / (2 * full)) as u32;
        if sh.hole.contains_point(x, y) {
            let hr = shadow::hole_radius(sh);
            let cov = if hr > 0 {
                u32::from(CornerMask::new(hr).at((x - sh.hole.x0) as u32, (y - sh.hole.y0) as u32, sh.hole.width() as u32, sh.hole.height() as u32))
            } else {
                255
            };
            a = div255(a * (255 - cov));
        }
        a << 24
    }

    /// The definition, pixel by pixel, bottom to top, no shortcuts.
    fn reference(s: &Scene) -> Vec<u32> {
        let mut out = vec![s.background; (W * H) as usize];
        for l in &s.layers {
            if !l.shows() {
                continue;
            }
            let ga = l.glass_area();
            let blurred = (!ga.is_empty()).then(|| blur_screen(&out, s.blur_radius));
            let e = l.extent();
            let sr = l.screen_rect();
            let (round, r) = l.corners();
            let mask = (r > 0).then(|| CornerMask::new(r));
            for y in e.y0.max(0)..e.y1.min(H as i32) {
                for x in e.x0.max(0)..e.x1.min(W as i32) {
                    if l.within.as_ref().is_some_and(|w| !w.contains_point(x, y)) {
                        continue;
                    }
                    let (lx, ly) = ((x - sr.x0) as u32, (y - sr.y0) as u32);
                    let mut src = match (&l.content, l.dest) {
                        (Content::Solid(c), _) => *c,
                        (Content::Image(img), None) => img.get(lx, ly),
                        (Content::Image(img), Some(d)) => {
                            // Bilinear, channel by channel.
                            let map = |i: i32, n: i32, m: i32| {
                                let u = ((2 * i + 1) as i64 * n as i64 * 65536 - 65536 * m as i64).div_euclid(2 * m as i64);
                                let u = u.clamp(0, ((n - 1) as i64) << 16);
                                ((u >> 16) as i32, ((u >> 16) as i32 + 1).min(n - 1), ((u >> 8) & 0xFF) as u32)
                            };
                            let (xa, xb, fx) = map(x - d.x0, img.width as i32, d.width());
                            let (ya, yb, fy) = map(y - d.y0, img.height as i32, d.height());
                            let mut p = 0u32;
                            for c in 0..4 {
                                let g = |px: u32| (px >> (8 * c)) & 0xFF;
                                let li = |a: u32, b: u32, f: u32| (g(a) * (256 - f) + g(b) * f + 128) >> 8;
                                let top = li(img.get(xa as u32, ya as u32), img.get(xb as u32, ya as u32), fx);
                                let bot = li(img.get(xa as u32, yb as u32), img.get(xb as u32, yb as u32), fx);
                                p |= ((top * (256 - fy) + bot * fy + 128) >> 8) << (8 * c);
                            }
                            p
                        }
                        (Content::Shadow(sh), _) => shadow_alpha(sh, lx as i32, ly as i32),
                        (Content::Frame(_), _) => unreachable!("a chain's picture is compared with an image"),
                    };
                    let i = (y as u32 * W + x as u32) as usize;
                    if let Some(b) = &blurred
                        && ga.contains_point(x, y)
                    {
                        src = pixel::reference::over(src, b[i]);
                    }
                    let cov = mask.as_ref().map_or(255, |m| m.at((x - round.x0) as u32, (y - round.y0) as u32, round.width() as u32, round.height() as u32));
                    let k = div255(u32::from(l.opacity) * u32::from(cov));
                    out[i] = pixel::reference::over(pixel::reference::scale(src, k), out[i]);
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

    fn rand_image(g: &mut Rng, w: u32, h: u32) -> Image {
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
                }
                img.put(x, y, p);
            }
        }
        img.opaque = opaque;
        img
    }

    fn rand_content(g: &mut Rng, w: u32, h: u32) -> Content {
        match g.below(5) {
            0 | 1 => Content::Solid(rand_color(g)),
            2 => {
                let blur = 1 + g.below(4) as u32;
                let m = 3 * blur as i32;
                let shape = Rect::from_edges(m, m, w as i32 - m, h as i32 - m);
                let hole = shape.offset(0, -(g.below(3) as i32));
                Content::Shadow(Shadow { shape, radius: g.below(9) as u32, blur, alpha: 40 + g.below(200) as u8, hole, hole_radius: g.below(9) as u32 })
            }
            _ => Content::Image(rand_image(g, w, h)),
        }
    }

    fn rand_rect(g: &mut Rng) -> Rect {
        Rect::new(g.below(W as u64 + 20) as i32 - 10, g.below(H as u64 + 20) as i32 - 10, g.below(60) as i32 + 1, g.below(50) as i32 + 1)
    }

    /// Parts of the screen as a child window's siblings leave them.
    fn rand_parts(g: &mut Rng) -> Region {
        let mut parts = Region::from_rect(rand_rect(g).bounds(&rand_rect(g)));
        (0..g.below(4)).for_each(|_| parts.subtract(rand_rect(g)));
        Region::exactly(parts.rects().to_vec())
    }

    #[test]
    fn damage_updates_match_full_redraws_and_the_reference() {
        std::thread::scope(|s| {
            for first in 1..=4 {
                s.spawn(move || (first..=12).step_by(4).for_each(random_changes));
            }
        });
    }

    /// Random changes to a random scene: what a crew draws of the damage is
    /// what one thread draws of everything, and what the reference says.
    fn random_changes(seed: u64) {
        let mut g = Rng::new(seed * 7919);
        let mut scene = Scene::new(W, H, 0x203040);
        scene.set_blur_radius(1 + g.below(3) as u32);
        let mut inc = vec![0u32; (W * H) as usize];
        let mut full = vec![0u32; (W * H) as usize];
        scene.compose(&mut Target::new(W, H, W as usize, &mut inc));
        let mut ids: Vec<u32> = Vec::new();
        for step in 0..120 {
            let pick = |g: &mut Rng, ids: &[u32]| ids[g.below(ids.len() as u64) as usize];
            match g.below(16) {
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
                9 => {
                    // Glass over part of a layer.
                    let id = pick(&mut g, &ids);
                    let l = scene.layer(id).unwrap().rect;
                    let gl = if g.below(4) == 0 { Rect::EMPTY } else { Rect::new(0, 0, l.width(), 1 + g.below(l.height() as u64) as i32) };
                    scene.set_glass(id, gl);
                }
                10 => {
                    // Scaled into another rectangle, or back.
                    let id = pick(&mut g, &ids);
                    let d = if g.below(3) == 0 { None } else { Some(rand_rect(&mut g)) };
                    scene.set_dest(id, d);
                }
                11 => {
                    // An opaque part (only for images that are opaque
                    // there: the content's own claim, or a smaller
                    // rectangle of an opaque image).
                    let id = pick(&mut g, &ids);
                    let opaque_img = matches!(&scene.layer(id).unwrap().content, Content::Image(i) if i.opaque);
                    if opaque_img {
                        let l = scene.layer(id).unwrap().rect;
                        scene.set_opaque(id, Some(Rect::new(1, 1, l.width() - 2, l.height() - 2)));
                    } else {
                        scene.set_opaque(id, None);
                    }
                }
                12 => {
                    // Only inside a rounded rectangle, or all of it.
                    let id = pick(&mut g, &ids);
                    let c = if g.below(3) == 0 { None } else { Some((rand_rect(&mut g), g.below(20) as u32)) };
                    scene.set_clip(id, c);
                }
                13 => {
                    // Only in some parts of the screen, or everywhere.
                    let id = pick(&mut g, &ids);
                    let within = (g.below(3) > 0).then(|| rand_parts(&mut g));
                    scene.set_within(id, within);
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
                scene.compose_with(&mut Target::new(W, H, W as usize, &mut inc), &Threads(1 + g.below(28) as usize));
                let want = reference(&scene);
                scene.damage_all();
                scene.compose(&mut Target::new(W, H, W as usize, &mut full));
                assert!(inc == full, "seed {seed} step {step}: damage-limited frame of a crew differs from a full redraw of one thread");
                if full != want {
                    let n = full.iter().zip(&want).position(|(a, b)| a != b).unwrap();
                    panic!("seed {seed} step {step}: frame differs from the reference at ({},{}): {:08x} vs {:08x}", n as u32 % W, n as u32 / W, full[n], want[n]);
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

    #[test]
    fn glass_blurs_what_is_behind_it_and_follows_changes_below() {
        let mut s = Scene::new(W, H, 0x000000);
        // Stripes behind a glass panel of clear content.
        let mut img = Image::new(W, H, 0xFF00_0000);
        for y in 0..H {
            for x in 0..W {
                img.put(x, y, if (x / 4) % 2 == 0 { 0xFFFF_FFFF } else { 0xFF00_0000 });
            }
        }
        let back = s.add(Rect::new(0, 0, W as i32, H as i32), Content::Image(img), 255, 0);
        let glass = s.add(Rect::new(20, 20, 50, 30), Content::Solid(0), 255, 0);
        s.set_glass(glass, Rect::new(0, 0, 50, 30));
        let mut buf = vec![0u32; (W * H) as usize];
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        // Behind the glass the stripes are averaged to grey.
        let p = buf[(35 * W + 45) as usize];
        let v = p & 0xFF;
        assert!((96..=160).contains(&v), "{p:08x}");
        assert_eq!(buf[(5 * W + 1) as usize], 0xFFFF_FFFF, "outside the glass nothing changes");
        // A change below and beside the glass (within the blur's reach)
        // reaches it.
        if let Some(img) = s.image_mut(back) {
            img.fill_rect(Rect::new(10, 20, 8, 30), 0xFFFF_0000);
        }
        s.damage_content(back, Rect::new(10, 20, 8, 30));
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        let after = buf[(35 * W + 21) as usize];
        assert!((after >> 16) & 0xFF > (after & 0xFF), "red shows through the glass's edge: {after:08x}");
        let want = reference(&s);
        assert!(buf == want);
    }

    #[test]
    fn a_kept_backdrop_serves_while_nothing_below_changes() {
        let mut s = Scene::new(W, H, 0x000000);
        let mut img = Image::new(W, H, 0xFF00_0000);
        for y in 0..H {
            for x in 0..W {
                img.put(x, y, if (x / 3 + y / 5) % 2 == 0 { 0xFF30_C0F0 } else { 0xFF20_1008 });
            }
        }
        let back = s.add(Rect::new(0, 0, W as i32, H as i32), Content::Image(img), 255, 0);
        let mut panel = Image::new(60, 40, 0x6020_2020);
        panel.fill_rect(Rect::new(8, 8, 20, 6), 0xFFFF_FFFF);
        let glass = s.add(Rect::new(18, 16, 60, 40), Content::Image(panel), 230, 6);
        s.set_glass(glass, Rect::new(0, 0, 60, 40));
        let mut buf = vec![0u32; (W * H) as usize];
        // A pop: drawn scaled, growing to full size; every frame as the
        // reference says, the later ones from the kept backdrop.
        let mut kept = 0;
        for k in 0..6 {
            let (w, h) = (48 + 2 * k, 32 + 8 * k / 5);
            let (x, y) = (18 + (60 - w) / 2, 16 + (40 - h) / 2);
            s.set_dest(glass, Some(Rect::new(x, y, w, h)));
            s.compose(&mut Target::new(W, H, W as usize, &mut buf));
            assert!(buf == reference(&s), "frame {k} of the pop");
            kept += s.stats.blur_kept_pixels;
            if k > 0 {
                assert!(s.stats.blur_pixels == 0, "frame {k} blurred again");
            }
        }
        s.set_dest(glass, None);
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf == reference(&s), "at full size");
        assert!(kept > 0 && s.stats.blur_kept_pixels > 0, "the kept backdrop was used");
        // The panel's own content changes: still kept.
        if let Some(img) = s.image_mut(glass) {
            img.fill_rect(Rect::new(30, 20, 10, 10), 0xFF80_FF80);
        }
        s.damage_content(glass, Rect::new(30, 20, 10, 10));
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf == reference(&s), "after the panel's change");
        assert!(s.stats.blur_pixels == 0 && s.stats.blur_kept_pixels > 0);
        // A change below: blurred again, and it shows.
        if let Some(img) = s.image_mut(back) {
            img.fill_rect(Rect::new(30, 30, 12, 12), 0xFFFF_0000);
        }
        s.damage_content(back, Rect::new(30, 30, 12, 12));
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf == reference(&s), "after the change below");
        assert!(s.stats.blur_pixels > 0);
        // A layer added between them, then removed: blurred again each
        // time.
        let mid = s.add(Rect::new(40, 30, 10, 10), Content::Solid(0xFF00_FF00), 255, 0);
        s.place_below(mid, glass);
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf == reference(&s), "with a layer between");
        s.remove(mid);
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf == reference(&s), "with the layer between gone");
    }

    /// A chain's picture of `img`'s pixels in `format`, with room at the end
    /// of each row; the memory it lies in is `store`'s.
    fn frame_of(img: &Image, format: u32, store: &mut Vec<u32>) -> Frame {
        let stride = img.width as usize + 5;
        *store = vec![0x5A5A_5A5A; stride * img.height as usize];
        for y in 0..img.height {
            for x in 0..img.width {
                let p = img.get(x, y);
                store[y as usize * stride + x as usize] = match format {
                    // (The byte that does not count is anything.)
                    Frame::BGRX => (p & 0xFF_FFFF) | x << 24,
                    Frame::RGBA => (p & 0xFF00_FF00) | ((p >> 16) & 0xFF) | ((p & 0xFF) << 16),
                    _ => p,
                };
            }
        }
        Frame { base: store.as_ptr(), width: img.width, height: img.height, stride: stride as u32 * 4, format, section: 0, offset: 0, opaque: false, chain: 1, buffer: 0, serial: 1 }
    }

    #[test]
    fn a_chains_picture_is_drawn_as_an_image_is() {
        let mut g = Rng::new(0xC4A1);
        for i in 0..200 {
            let r = rand_rect(&mut g);
            let mut img = rand_image(&mut g, r.width() as u32, r.height() as u32);
            let format = [Frame::BGRA, Frame::BGRX, Frame::RGBA][i % 3];
            if format == Frame::BGRX {
                img.pixels.iter_mut().for_each(|p| *p |= 0xFF00_0000);
                img.opaque = true;
            }
            let mut store = Vec::new();
            let frame = frame_of(&img, format, &mut store);
            let (radius, opacity) = (g.below(16) as u32, [255u8, 255, 140][g.below(3) as usize]);
            let dest = (g.below(2) == 0).then(|| rand_rect(&mut g));
            let clip = (g.below(2) == 0).then(|| (rand_rect(&mut g), g.below(12) as u32));
            let within = (g.below(2) == 0).then(|| rand_parts(&mut g));
            let glass = if g.below(2) == 0 { Rect::new(0, 0, r.width(), r.height() / 2) } else { Rect::EMPTY };
            let below = rand_image(&mut g, W, H);
            let draw = |content: Content| {
                let mut s = Scene::new(W, H, 0x203040);
                s.add(Rect::new(0, 0, W as i32, H as i32), Content::Image(below.clone()), 255, 0);
                let id = s.add(r, content, opacity, radius);
                s.set_glass(id, glass);
                s.set_dest(id, dest);
                s.set_clip(id, clip);
                s.set_within(id, within.clone());
                let mut buf = vec![0u32; (W * H) as usize];
                s.compose(&mut Target::new(W, H, W as usize, &mut buf));
                buf
            };
            assert!(draw(Content::Image(img)) == draw(Content::Frame(frame)), "case {i}: format {format}");
        }
        // One the CPU cannot read shows nothing, and hides nothing.
        let mut store = Vec::new();
        let frame = Frame { format: Format::Rgba16Float as u32, opaque: true, ..frame_of(&Image::new(W, H, 0xFFFF_FFFF), Frame::BGRA, &mut store) };
        let mut s = Scene::new(W, H, 0x203040);
        s.add(s.bounds(), Content::Frame(frame), 255, 0);
        let mut buf = vec![0u32; (W * H) as usize];
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf.iter().all(|&p| p == 0xFF20_3040));
    }

    /// Of a picture far wider than it is drawn only the pixels used are read.
    #[test]
    fn a_wide_picture_shrunk_is_drawn_as_an_image_is() {
        let mut g = Rng::new(0x51DE);
        let img = rand_image(&mut g, 1500, 200);
        let mut store = Vec::new();
        let frame = frame_of(&img, Frame::BGRA, &mut store);
        for i in 0..200 {
            // Down to a pixel, and up to many of which few are on the screen.
            let wide = [1 + g.below(12), 1 + g.below(200), 1 + g.below(4000)][i % 3] as i32;
            let dest = Rect::new(g.below(u64::from(W)) as i32 - g.below(wide as u64) as i32, g.below(20) as i32, wide, 1 + g.below(60) as i32);
            let draw = |content: Content| {
                let mut s = Scene::new(W, H, 0x203040);
                let id = s.add(Rect::new(0, 0, 1500, 200), content, 255, 0);
                s.set_dest(id, Some(dest));
                let mut buf = vec![0u32; (W * H) as usize];
                s.compose(&mut Target::new(W, H, W as usize, &mut buf));
                (s, buf)
            };
            let (s, buf) = draw(Content::Frame(frame));
            assert!(buf == draw(Content::Image(img.clone())).1, "case {i}: {dest:?}");
            // A renderer is given the same pixels.
            let shows = dest.intersect(&s.bounds());
            let mut out = vec![0; shows.area() as usize];
            s.layers()[0].picture(shows.offset(-dest.x0, -dest.y0), &mut out);
            for (y, row) in (shows.y0..).zip(out.chunks_exact(shows.width().max(1) as usize)) {
                let at = |x: i32| buf[(y * W as i32 + x) as usize];
                assert!((shows.x0..).zip(row).all(|(x, &p)| pixel::over(p, 0xFF20_3040) == at(x)), "case {i}: {dest:?}, row {y}");
            }
        }
    }

    /// A picture stretched over a window that a program put at the end of all
    /// numbers shows nothing, and the others are drawn as ever.
    #[test]
    fn a_scaled_layer_beyond_all_bounds_shows_nothing() {
        let mut store = Vec::new();
        let frame = frame_of(&Image::new(40, 30, 0xFFFF_FFFF), Frame::BGRX, &mut store);
        let (low, high) = (i32::MIN + 50, i32::MAX - 50);
        let (w, h) = (W as i32, H as i32);
        for dest in [[low, 0, w, h], [0, low, w, h], [0, 0, high, h], [0, 0, w, high], [low, low, high, high], [-FARTHEST - 1, 0, w, h], [i32::MIN, i32::MIN, i32::MAX, i32::MAX]] {
            let mut s = Scene::new(W, H, 0x203040);
            let id = s.add(Rect::new(0, 0, 40, 30), Content::Frame(frame), 255, 0);
            s.set_dest(id, Some(Rect::from_edges(dest[0], dest[1], dest[2], dest[3])));
            assert!(!s.layers()[0].shows(), "{dest:?}");
            let mut buf = vec![0u32; (W * H) as usize];
            s.compose(&mut Target::new(W, H, W as usize, &mut buf));
            assert!(buf.iter().all(|&p| p == 0xFF20_3040), "{dest:?}");
        }
        // As far as may be it is drawn.
        let mut s = Scene::new(W, H, 0x203040);
        let id = s.add(Rect::new(0, 0, 40, 30), Content::Frame(frame), 255, 0);
        s.set_dest(id, Some(Rect::from_edges(-FARTHEST, -FARTHEST, FARTHEST, FARTHEST)));
        let mut buf = vec![0u32; (W * H) as usize];
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        assert!(buf.iter().all(|&p| p == 0xFFFF_FFFF));
    }

    #[test]
    fn a_renderer_learns_what_changed() {
        let mut s = Scene::new(W, H, 0x203040);
        assert_eq!(s.background(), 0xFF20_3040);
        let whole = Rect::new(0, 0, 40, 30);
        let id = s.add(whole.offset(5, 5), Content::Image(Image::new(40, 30, 0xFF11_2233)), 255, 0);
        let other = s.add(Rect::new(60, 50, 10, 10), Content::Solid(0xFF44_5566), 255, 0);
        assert_eq!(s.layer(id).unwrap().changed().rects(), [whole], "a new layer");
        assert_eq!(s.take_damage().rects(), [s.bounds()]);
        assert!(s.take_damage().is_empty() && s.pending_damage().is_empty());
        s.seen();
        assert!(s.layers().iter().all(|l| l.changed().is_empty()));
        // Its content, also where it reaches beyond and while hidden.
        let v = s.layer(id).unwrap().version();
        s.set_visible(id, false);
        s.damage_content(id, Rect::new(30, 20, 50, 50));
        assert_eq!(s.layer(id).unwrap().changed().rects(), [Rect::new(30, 20, 10, 10)]);
        assert!(s.layer(id).unwrap().version() > v);
        s.seen();
        // A move is no change of the content, but of the version.
        let v = s.layer(other).unwrap().version();
        s.move_to(other, 1, 1);
        assert!(s.layer(other).unwrap().changed().is_empty() && s.layer(other).unwrap().version() > v);
        s.set_content(id, Content::Image(Image::new(8, 9, 0)));
        assert_eq!(s.layer(id).unwrap().changed().rects(), [Rect::new(0, 0, 8, 9)]);
        // Two scenes never give the same version.
        let mut t = Scene::new(W, H, 0);
        let id2 = t.add(whole, Content::Solid(0), 255, 0);
        assert!(s.layers().iter().all(|l| l.version() != t.layer(id2).unwrap().version()));
        // The next picture of a chain: what it says changed; all of it when
        // it is another size.
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let f = frame_of(&Image::new(40, 30, 0xFFFF_FFFF), Frame::BGRA, &mut a);
        s.set_visible(id, true);
        s.set_content(id, Content::Frame(f));
        s.seen();
        s.take_damage();
        let part = Rect::new(3, 4, 5, 6);
        s.set_frame(id, Frame { serial: 2, ..f }, &[part]);
        assert_eq!(s.layer(id).unwrap().changed().rects(), [part]);
        assert_eq!(s.take_damage().rects(), [part.offset(5, 5)]);
        s.set_frame(id, frame_of(&Image::new(20, 30, 0), Frame::BGRA, &mut b), &[part]);
        assert_eq!(s.layer(id).unwrap().changed().rects(), [Rect::new(0, 0, 20, 30)]);
    }

    #[test]
    fn taken_damage_reaches_behind_glass() {
        let mut s = Scene::new(W, H, 0);
        let glass = s.add(Rect::new(20, 20, 50, 30), Content::Solid(0), 255, 0);
        s.set_glass(glass, Rect::new(0, 0, 50, 30));
        s.take_damage();
        let r = Rect::new(10, 25, 5, 5);
        s.damage(r);
        let mut want = Region::from_rect(r);
        want.add(r.inflate(blur::reach(s.blur_radius())).intersect(&Rect::new(20, 20, 50, 30)));
        assert_eq!(s.take_damage().area(), want.area());
    }

    #[test]
    fn a_resized_scene_is_drawn_as_a_new_one() {
        let layers = |s: &mut Scene| {
            s.add(Rect::new(4, 4, 60, 50), Content::Solid(0xFF80_4020), 255, 8);
            let g = s.add(Rect::new(10, 20, 80, 50), Content::Solid(0x2010_1010), 255, 4);
            s.set_glass(g, Rect::new(0, 0, 80, 50));
        };
        let mut old = Scene::new(64, 40, 0x203040);
        layers(&mut old);
        old.compose(&mut Target::new(64, 40, 64, &mut vec![0u32; 64 * 40]));
        old.resize(W, H);
        let mut new = Scene::new(W, H, 0x203040);
        layers(&mut new);
        let (mut a, mut b) = (vec![0u32; (W * H) as usize], vec![0u32; (W * H) as usize]);
        old.compose(&mut Target::new(W, H, W as usize, &mut a));
        new.compose(&mut Target::new(W, H, W as usize, &mut b));
        assert!(a == b);
    }

    /// An image with no pixels (a window sized to 0 wide or high) shows
    /// nothing, also scaled and behind glass (it made the scaled row code
    /// index an empty image: the compositor panicked when such a window
    /// was minimized).
    #[test]
    fn an_empty_image_shows_nothing_even_scaled() {
        for (iw, ih) in [(60u32, 0u32), (0, 40), (0, 0)] {
            let mut s = Scene::new(W, H, 0xFF20_3040);
            let id = s.add(Rect::new(10, 10, iw as i32, ih as i32), Content::Image(Image::new(iw, ih, 0)), 255, 4);
            s.set_glass(id, Rect::new(0, 0, 20, 20));
            let mut buf = vec![0u32; (W * H) as usize];
            for dest in [None, Some(Rect::new(20, 20, 50, 30)), Some(Rect::new(0, 0, 1, 1))] {
                s.set_dest(id, dest);
                s.damage_all();
                s.compose(&mut Target::new(W, H, W as usize, &mut buf));
                assert!(buf.iter().all(|&p| p == 0xFF20_3040), "{iw}x{ih} image, dest {dest:?}");
            }
        }
    }

    /// A clip in a layer's middle: its corners are the clip's, and what the
    /// clip leaves is not hidden from the layers below.
    #[test]
    fn a_clipped_layer_has_the_clips_corners() {
        let mut s = Scene::new(W, H, 0);
        s.add(s.bounds(), Content::Solid(0xFF00_FF00), 255, 0);
        let id = s.add(s.bounds(), Content::Solid(0xFFFF_0000), 255, 0);
        let c = Rect::new(20, 10, 40, 30);
        s.set_clip(id, Some((c, 6)));
        let mut buf = vec![0u32; (W * H) as usize];
        s.compose(&mut Target::new(W, H, W as usize, &mut buf));
        let at = |x: i32, y: i32| buf[(y as u32 * W + x as u32) as usize];
        assert_eq!([at(19, 25), at(20, 25), at(59, 25), at(60, 25)], [0xFF00_FF00, 0xFFFF_0000, 0xFFFF_0000, 0xFF00_FF00]);
        assert_eq!([at(40, 9), at(40, 10), at(40, 39), at(40, 40)], [0xFF00_FF00, 0xFFFF_0000, 0xFFFF_0000, 0xFF00_FF00]);
        for (x, y) in [(20, 10), (59, 10), (20, 39), (59, 39)] {
            assert_eq!(at(x, y), 0xFF00_FF00, "corner {x}, {y}");
        }
        assert!(buf == reference(&s));
        // The same again is no change; another damages both.
        let v = s.layer(id).unwrap().version();
        s.set_clip(id, Some((c, 6)));
        assert!(s.pending_damage().is_empty() && s.layer(id).unwrap().version() == v);
        let d = c.offset(30, 0);
        s.set_clip(id, Some((d, 6)));
        assert!(s.pending_damage().area() == c.bounds(&d).area() && s.layer(id).unwrap().version() > v);
        // Its corners hide nothing, nor does the layer outside of it.
        let l = s.layer(id).unwrap();
        assert!(l.covers_opaquely(&d.inflate(-6)) && l.covers_opaquely(&Rect::new(60, 10, 20, 30)));
        assert!(!l.covers_opaquely(&d) && !l.covers_opaquely(&s.bounds()));
    }
}
