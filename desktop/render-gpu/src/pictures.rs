//! The layers' pictures as textures. An image has a texture of its own,
//! into which what changed is uploaded before it is drawn; a chain's
//! pictures are read where they lie, or copied like an image where the
//! adapter lays them out in another way.

use crate::{put_rows, rounded, surface};
use alloc::vec::Vec;
use opos_gfx::{Content, Frame, Layer, Rect, Region, Scene, pixel};
use opos_gpu::{Device, List};
use opos_gputypes::{Area, Buffer, Command, Error, Format, Part, Texture, Use, usage};
use opos_winabi::gpu::MAX_BUFFERS;

/// Bytes of an upload that are kept for the next one.
const KEPT: u64 = 16 << 20;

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

/// What the GPU has of a layer's picture.
struct Picture {
    layer: u32,
    copy: Option<Texture>,
    /// What of the picture the copy lacks.
    stale: Region,
    shared: Vec<Shared>,
}

impl Picture {
    /// Whether the copy has room for the picture and is not far too large.
    fn fits(&self, (width, height, format): (u32, u32, Format)) -> bool {
        let area = |w: u32, h: u32| u64::from(w) * u64::from(h);
        self.copy.as_ref().is_some_and(|t| {
            let d = &t.desc;
            d.format == format && width <= d.width && height <= d.height && area(d.width, d.height) <= 4 * area(rounded(width), rounded(height))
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

impl Pictures {
    fn of(&self, layer: &Layer) -> Option<usize> {
        self.all.iter().position(|p| p.layer == layer.id)
    }

    /// The texture that holds the layer's picture.
    pub fn texture(&self, layer: &Layer) -> Option<&Texture> {
        let p = &self.all[self.of(layer)?];
        p.shared(layer).map(|s| &s.texture).or(p.copy.as_ref())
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

    /// Has the pictures of `layers` made and brought up to date by `list`.
    pub fn upload<'a>(&mut self, device: &Device, list: &mut List, layers: impl Iterator<Item = &'a Layer>) -> Result<(), Error> {
        let mut jobs: Vec<(usize, &Layer, Rect)> = Vec::new();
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
            if !p.fits(need) {
                p.copy = None;
                p.copy = Some(device.texture(&surface(need.2, rounded(need.0), rounded(need.1), usage::SAMPLED))?);
                p.stale = Region::from_rect(whole);
            }
            jobs.extend(p.stale.rects().iter().map(|r| (i, l, r.intersect(&whole))).filter(|(.., r)| !r.is_empty()));
            p.stale.clear();
        }
        self.copy(device, list, &jobs)
    }

    /// Uploads parts of layers' pictures into their textures.
    fn copy(&mut self, device: &Device, list: &mut List, jobs: &[(usize, &Layer, Rect)]) -> Result<(), Error> {
        let bytes: u64 = jobs.iter().map(|(.., r)| r.area() * 4).sum();
        if bytes == 0 {
            return Ok(());
        }
        if self.staging.as_ref().is_none_or(|b| b.size < bytes) {
            self.staging = None;
            self.staging = Some(device.buffer(bytes.next_power_of_two())?);
        }
        let Some(staging) = &self.staging else { return Ok(()) };
        let mut offset = 0;
        for (i, l, r) in jobs {
            let Some(to) = &self.all[*i].copy else { continue };
            let from = Buffer { memory: staging.memory.clone(), offset: staging.offset + offset, size: r.area() * 4 };
            put_rows(&from, r.width() as usize, |y, row| read(&l.content, r.x0 as usize, r.y0 as usize + y, row));
            offset += from.size;
            list.push(Command::Upload {
                from,
                row: r.width() as u32 * 4,
                slice: 0,
                to: Part { texture: to.clone(), mip: 0, layer: 0, plane: 0 },
                area: Area { x0: r.x0 as u32, y0: r.y0 as u32, z0: 0, x1: r.x1 as u32, y1: r.y1 as u32, z1: 1 },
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

/// Whether the alpha of a layer's picture counts.
pub fn has_alpha(content: &Content) -> bool {
    !matches!(content, Content::Frame(f) if f.opaque || f.format == Format::Bgrx8Unorm as u32)
}
