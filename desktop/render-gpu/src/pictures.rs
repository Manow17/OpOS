//! The layers' pictures as textures. An image has a texture of its own,
//! into which what changed is uploaded before it is drawn; a chain's
//! pictures are read where they lie, or copied like an image where the
//! adapter lays them out in another way.
//!
//! A program chooses how large its pictures are, so what one costs has a
//! limit: of a picture far larger than the screen only what shows is copied,
//! as large as it shows. And where there is no memory for a picture, that
//! picture is missing, and no other.

use crate::{put_rows, rounded, surface};
use alloc::vec::Vec;
use opos_gfx::{Content, Frame, Layer, Rect, Region, Scene, pixel};
use opos_gpu::{Device, List};
use opos_gputypes::{Area, Buffer, Command, Error, Format, Part, Texture, Use, usage};
use opos_winabi::gpu::MAX_BUFFERS;

/// Bytes of an upload that are kept for the next one.
const KEPT: u64 = 16 << 20;
/// The largest picture that is copied whole, in screens.
const WHOLE: u64 = 4;

/// What a picture needs of its texture.
fn needs(content: &Content) -> Option<(u32, u32, Format)> {
    match content {
        Content::Image(i) => Some((i.width, i.height, Format::Bgra8Unorm)),
        Content::Frame(f) => Some((f.width, f.height, format(f))),
        Content::Solid(_) | Content::Shadow(_) => None,
    }
}

/// A chain's picture's format, as it is read.
fn format(f: &Frame) -> Format {
    if f.format == Format::Rgba8Unorm as u32 { Format::Rgba8Unorm } else { Format::Bgra8Unorm }
}

/// A chain's picture that is read where it lies.
struct Shared {
    frame: Frame,
    texture: Texture,
}

impl Shared {
    fn is(&self, f: &Frame) -> bool {
        let key = |f: &Frame| (f.chain, f.buffer, f.section, f.offset, f.stride, f.width, f.height, f.format);
        key(&self.frame) == key(f)
    }

    /// None: it cannot be read there.
    fn new(device: &Device, f: &Frame) -> Option<Shared> {
        if f.section == 0 {
            return None;
        }
        let desc = surface(format(f), f.width, f.height, usage::SAMPLED | usage::SCREEN);
        let layout = device.layout(&desc).ok()?;
        if layout.tiling != 0 || layout.mips[0].offset != 0 || layout.mips[0].row != f.stride {
            return None;
        }
        let memory = device.import(f.section, f.offset + layout.size, false).ok()?;
        Some(Shared { frame: *f, texture: device.place(&desc, &memory, f.offset).ok()? })
    }
}

/// What a copy has of a picture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// All of it, in its own size.
    Whole,
    /// Of the picture as it is on the screen what shows; `size` if it is
    /// scaled there.
    Shown { size: Option<(i32, i32)>, part: Rect },
}

struct Copy {
    texture: Texture,
    holds: Holds,
}

/// What the GPU has of a layer's picture.
struct Picture {
    layer: u32,
    copy: Option<Copy>,
    /// What of the picture (of all of it, in its own size) the copy lacks.
    stale: Region,
    shared: Vec<Shared>,
}

/// A layer's picture for the shaders.
pub struct Source<'a> {
    pub texture: &'a Texture,
    /// Where on the screen the texture's first pixel is, if it holds the
    /// picture in the size in which it is drawn.
    pub at: Option<(i32, i32)>,
}

impl Picture {
    /// Whether the copy has room for so many pixels and is not far too
    /// large.
    fn fits(&self, (width, height, format): (u32, u32, Format)) -> bool {
        let area = |w: u32, h: u32| u64::from(w) * u64::from(h);
        self.copy.as_ref().is_some_and(|c| {
            let d = &c.texture.desc;
            d.format == format && width <= d.width && height <= d.height && area(d.width, d.height) <= 4 * area(rounded(width), rounded(height))
        })
    }

    /// Whether the copy holds what `wanted` does.
    fn holds(&self, wanted: Holds) -> bool {
        self.copy.as_ref().is_some_and(|c| match (c.holds, wanted) {
            (Holds::Shown { size: a, part }, Holds::Shown { size: b, part: wanted }) => a == b && part.contains(&wanted),
            (a, b) => a == b,
        })
    }

    fn shared(&self, layer: &Layer) -> Option<&Shared> {
        let Content::Frame(f) = &layer.content else { return None };
        self.shared.iter().find(|s| s.is(f))
    }
}

#[derive(Default)]
pub struct Pictures {
    all: Vec<Picture>,
    staging: Option<Buffer>,
}

/// How a layer's picture of `width` x `height` is copied for this screen.
fn wanted(l: &Layer, (width, height): (u32, u32), screen: Rect) -> Holds {
    if u64::from(width) * u64::from(height) <= WHOLE * screen.area() {
        return Holds::Whole;
    }
    let r = l.screen_rect();
    Holds::Shown { size: l.dest.map(|d| (d.width(), d.height())), part: l.extent().intersect(&screen).offset(-r.x0, -r.y0) }
}

/// An upload: of which picture, what, and where to.
struct Job<'a> {
    picture: usize,
    layer: &'a Layer,
    /// In the pixels that the copy holds.
    from: Rect,
    to: (i32, i32),
}

impl Pictures {
    fn of(&self, layer: &Layer) -> Option<usize> {
        self.all.iter().position(|p| p.layer == layer.id)
    }

    /// What holds the layer's picture; None if there was no memory for it.
    pub fn source(&self, layer: &Layer) -> Option<Source<'_>> {
        let p = &self.all[self.of(layer)?];
        let own = |at: Option<(i32, i32)>| at.or(layer.dest.is_none().then_some((layer.rect.x0, layer.rect.y0)));
        if let Some(s) = p.shared(layer) {
            return Some(Source { texture: &s.texture, at: own(None) });
        }
        let c = p.copy.as_ref()?;
        let r = layer.screen_rect();
        Some(Source {
            texture: &c.texture,
            at: match c.holds {
                Holds::Whole => own(None),
                Holds::Shown { part, .. } => Some((r.x0 + part.x0, r.y0 + part.y0)),
            },
        })
    }

    /// Takes note of what changed since the last frame, for the pictures
    /// there are; those of layers that are gone go. Everything of a new one
    /// is stale.
    pub fn follow(&mut self, scene: &Scene) {
        self.all.retain_mut(|p| {
            let Some(l) = scene.layer(p.layer) else { return false };
            if needs(&l.content).is_none() {
                return false;
            }
            p.stale.add_region(l.changed());
            true
        });
    }

    /// Has the pictures of `layers`, on a screen like `screen`, made and
    /// brought up to date by `list`.
    pub fn upload<'a>(&mut self, device: &Device, list: &mut List, screen: Rect, layers: impl Iterator<Item = &'a Layer>) -> Result<(), Error> {
        let mut jobs: Vec<Job> = Vec::new();
        for l in layers {
            let Some(need) = needs(&l.content) else { continue };
            let i = self.of(l).unwrap_or_else(|| {
                self.all.push(Picture { layer: l.id, copy: None, stale: Region::new(), shared: Vec::new() });
                self.all.len() - 1
            });
            let p = &mut self.all[i];
            if let Content::Frame(f) = &l.content {
                if p.shared(l).is_none()
                    && let Some(new) = Shared::new(device, f)
                {
                    // Of the chain's pictures only: a chain made anew has
                    // others.
                    p.shared.retain(|s| s.frame.chain == f.chain && (s.frame.width, s.frame.height) == (f.width, f.height) && s.frame.buffer != f.buffer);
                    p.shared.truncate(MAX_BUFFERS - 1);
                    p.shared.push(new);
                }
                if p.shared(l).is_some() {
                    p.copy = None;
                    continue;
                }
            }
            let whole = Rect::new(0, 0, need.0 as i32, need.1 as i32);
            let holds = wanted(l, (need.0, need.1), screen);
            let room = match holds {
                Holds::Whole => need,
                Holds::Shown { part, .. } => (part.width() as u32, part.height() as u32, Format::Bgra8Unorm),
            };
            if !p.holds(holds) || !p.fits(room) {
                let kept = p.copy.take().map(|c| c.texture).filter(|t| t.desc.format == room.2 && room.0 <= t.desc.width && room.1 <= t.desc.height && holds != Holds::Whole);
                let texture = match kept {
                    Some(t) => Ok(t),
                    None => device.texture(&surface(room.2, rounded(room.0), rounded(room.1), usage::SAMPLED)),
                };
                p.copy = missing(texture)?.map(|texture| Copy { texture, holds });
                p.stale = Region::from_rect(whole);
            }
            let Some(copy) = &p.copy else { continue };
            // (What it holds may be more than what is wanted of it now.)
            let part = if let Holds::Shown { part, .. } = copy.holds { part } else { whole };
            if matches!(copy.holds, Holds::Shown { size: Some(_), .. }) && !p.stale.is_empty() {
                // A pixel on the screen comes from several of the picture.
                p.stale = Region::from_rect(part);
            }
            let stale = p.stale.rects().iter().map(|r| r.intersect(&part)).filter(|r| !r.is_empty());
            jobs.extend(stale.map(|from| Job { picture: i, layer: l, from, to: (from.x0 - part.x0, from.y0 - part.y0) }));
            p.stale.subtract(part);
            p.stale.clip(whole);
        }
        self.copy(device, list, &jobs)
    }

    /// Uploads parts of layers' pictures into their textures.
    fn copy(&mut self, device: &Device, list: &mut List, jobs: &[Job]) -> Result<(), Error> {
        let bytes: u64 = jobs.iter().map(|j| j.from.area() * 4).sum();
        if bytes == 0 {
            return Ok(());
        }
        if self.staging.as_ref().is_none_or(|b| b.size < bytes) {
            self.staging = None;
            self.staging = missing(device.buffer(bytes.next_power_of_two()))?;
        }
        let Some(staging) = &self.staging else {
            // They are made anew when they are drawn next.
            jobs.iter().for_each(|j| self.all[j.picture].copy = None);
            return Ok(());
        };
        let mut offset = 0;
        for Job { picture, layer, from: r, to: (x, y) } in jobs {
            let Some(to) = &self.all[*picture].copy else { continue };
            let from = Buffer { memory: staging.memory.clone(), offset: staging.offset + offset, size: r.area() * 4 };
            match to.holds {
                Holds::Whole => put_rows(&from, r.width() as usize, |y, row| read(&layer.content, r.x0 as usize, r.y0 as usize + y, row)),
                Holds::Shown { .. } => layer.picture(*r, crate::pixels(&from)),
            }
            offset += from.size;
            let [x, y] = [*x as u32, *y as u32];
            list.push(Command::Upload {
                from,
                row: r.width() as u32 * 4,
                slice: 0,
                to: Part { texture: to.texture.clone(), mip: 0, layer: 0, plane: 0 },
                area: Area { x0: x, y0: y, z0: 0, x1: x + r.width() as u32, y1: y + r.height() as u32, z1: 1 },
            });
        }
        // Shaders read them, or they are copied.
        [Use::Sampled, Use::CopyFrom].into_iter().for_each(|after| list.push(Command::Barrier { buffer: None, texture: None, before: Use::CopyTo, after }));
        Ok(())
    }

    /// Between two frames: lets go of a large upload's memory.
    pub fn trim(&mut self) {
        if self.staging.as_ref().is_some_and(|b| b.size > KEPT) {
            self.staging = None;
        }
    }
}

/// None if there is no memory for it: then a picture is missing.
fn missing<T>(made: Result<T, Error>) -> Result<Option<T>, Error> {
    match made {
        Err(Error::NoMemory) => Ok(None),
        made => made.map(Some),
    }
}

/// Pixels of a picture's row `y` from `x` on, as they lie there.
fn read(content: &Content, x: usize, y: usize, out: &mut [u32]) {
    match content {
        Content::Image(i) => out.copy_from_slice(&i.row(y as u32)[x..x + out.len()]),
        Content::Frame(f) => {
            debug_assert!(x + out.len() <= f.width as usize && y < f.height as usize);
            // SAFETY: inside the picture, which is mapped while it is in a
            // scene (see `Frame`); a layer that shows has one whose rows are
            // as long as its stride says.
            unsafe { pixel::read(out, f.base.byte_add(y * f.stride as usize).add(x), 0) }
        }
        Content::Solid(_) | Content::Shadow(_) => {}
    }
}

/// A layer's colour while its picture is missing: black where nothing is
/// drawn below it.
pub fn instead(l: &Layer) -> u32 {
    let hides = match &l.content {
        Content::Image(i) => i.opaque,
        content => !has_alpha(content),
    };
    if hides || l.opaque.is_some() { 0xFF00_0000 } else { 0 }
}

/// Whether the alpha of a layer's picture counts.
pub fn has_alpha(content: &Content) -> bool {
    !matches!(content, Content::Frame(f) if f.opaque || f.format == Format::Bgrx8Unorm as u32)
}
