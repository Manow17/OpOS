//! What Direct3D does in one call and the layer in several: generated mips,
//! stretched and converting copies, resolves of every kind, clears of storage,
//! copies between blocks and numbers. One set for all runtimes.
//!
//! * `blit/copies.rs`: what needs no shader;
//! * `blit/clear.rs`: clears of storage, by dispatches;
//! * `blit/shaders.rs`: the shaders, written in the form itself;
//! * `blit/texels.rs`: depth and stencil in one texel, as Map shows them.
//!
//! # For who calls
//!
//! * **State.** A blit sets the pipeline, both heaps, root words, targets,
//!   viewport and scissor of its list, and does not put them back.
//! * **Barriers** it writes itself, with the [`Tracker`] of its list. (Direct3D
//!   12 gives it one that is new, and barriers around it: each of the
//!   textures it names is in no use before, and gets `Use::Common` after.)
//!   Only [`Blit::clear`] has none: the view's resource is in use as storage.
//! * **Mistakes** come back before anything is recorded: whatever a program
//!   asked for, the list stays good.
//! * **Lifetime.** What a blit makes for itself its [`Blit`] keeps until
//!   [`Blit::reached`], also for lists that hold nothing. What the caller names
//!   is the caller's to keep there.
//! * **Queries** that are open count the pixels of a blit too: end them first.
//! * Textures are sampled: make every texture with `usage::SAMPLED`, whether
//!   the program asked for it or not.

mod clear;
mod copies;
mod shaders;
mod texels;

pub use texels::{join, split};

use crate::Tracker;
use crate::sync::Lock;
use crate::{Gpu, Pipelines};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gpu::{Device, List, SamplerHeap, ViewHeap};
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use shaders::{Combine, To, What, word};

/// Views in one heap of a [`Blit`].
const VIEWS: u32 = 64;
/// The swizzle that changes nothing.
const SAME: [u8; 4] = [0, 1, 2, 3];

/// Blits for one context, or one command allocator. Like a [`Ring`](crate::Ring) it is told
/// what the GPU has passed: its views lie in heaps that are used again.
pub struct Blit {
    gpu: Arc<Gpu>,
    /// The heap views go into, and how many are taken.
    now: Option<(ViewHeap, u32)>,
    /// What the commands since the last [`Blit::close`] need, but for `now`.
    kept: Vec<Kept>,
    waits: VecDeque<(u64, Kept)>,
    free: Vec<ViewHeap>,
}

enum Kept {
    /// A full one.
    Heap(ViewHeap),
    /// A picture or bytes that something goes through.
    Between(#[expect(dead_code, reason = "held, not read")] Arc<Memory>),
}

/// An area of a picture as a blit reads it: left, top, right, bottom.
#[derive(Clone)]
pub struct Seen {
    /// Of a volume, `layer` is the slice.
    pub part: Part,
    pub area: [u32; 4],
    /// What its texels are taken as; of a depth texture whatever its plane has.
    pub format: Format,
    /// As `ViewDesc::Texture` has it; `[0, 1, 2, 3]` changes nothing.
    pub swizzle: [u8; 4],
    /// What the colours become after that, if they become others.
    pub table: Option<Table>,
}

/// Colours for colours: a gamma ramp, an extended range, a palette.
#[derive(Clone)]
pub struct Table {
    /// `count` times red, green, blue and alpha as floats. The GPU only reads it.
    pub colors: Buffer,
    /// 2 or more. The first is for 0, the last for 1, and what lies beyond.
    pub count: u32,
    /// Red alone chooses the entry, the nearest one, and all four channels are
    /// its. Else red, green and blue go through the table each for itself,
    /// between two entries, and alpha stays.
    pub palette: bool,
}

/// An area of a target as a blit draws into it.
#[derive(Clone)]
pub struct Drawn {
    pub part: Part,
    pub area: [u32; 4],
    pub format: Format,
}

/// The shaders of blits and their samplers, one set for a [`Gpu`].
#[derive(Default)]
pub struct Tools {
    shaders: Lock<Vec<(What, Arc<Shader>)>>,
    sampler: Lock<Option<Arc<SamplerHeap>>>,
}

impl Tools {
    fn shader(&self, what: What) -> Result<Arc<Shader>, Error> {
        let mut all = self.shaders.lock();
        if let Some((_, there)) = all.iter().find(|(w, _)| *w == what) {
            return Ok(there.clone());
        }
        let new = Arc::new(shaders::write(what)?);
        all.push((what, new.clone()));
        Ok(new)
    }

    /// The address of a heap whose one sampler is linear.
    fn sampler(&self, device: &Device) -> Result<u64, Error> {
        let mut there = self.sampler.lock();
        if let Some(heap) = &*there {
            return Ok(heap.address());
        }
        let linear = Filter::Linear;
        let desc = SamplerDesc { min: linear, mag: linear, mip: Filter::Point, anisotropy: 1, wrap: [Wrap::Clamp; 3], bias: 0.0, min_lod: 0.0, max_lod: 0.0, compare: None, border: [0.0; 4] };
        let heap = device.samplers(1)?;
        heap.set(0, &desc)?;
        Ok(there.insert(Arc::new(heap)).address())
    }
}

fn need(ok: bool, why: &'static str) -> Result<(), Error> {
    if ok { Ok(()) } else { Err(Error::Invalid(why)) }
}

/// A mip's size in texels, its layers as its depth where it is no volume.
fn extent(t: &Texture, mip: u32) -> [u32; 3] {
    let side = |size: u32| size.checked_shr(mip).unwrap_or(0).max(1);
    let d = &t.desc;
    [side(d.width), side(d.height), if d.dimension == Dimension::D3 { side(d.depth) } else { d.layers }]
}

fn there(p: &Part) -> Result<(), Error> {
    let stencil = matches!(p.texture.desc.format, Format::D24UnormS8 | Format::D32FloatS8);
    need(p.mip < p.texture.desc.mips && p.layer < extent(&p.texture, p.mip)[2] && p.plane <= u8::from(stencil), "a part the texture lacks")
}

fn inside(p: &Part, area: [u32; 4]) -> Result<(), Error> {
    let [width, height, _] = extent(&p.texture, p.mip);
    need(area[0] < area[2] && area[1] < area[3] && area[2] <= width && area[3] <= height, "an area outside the picture")
}

/// The layers of a part as [`Tracker::texture`] counts: a volume's slices are one.
fn layers(p: &Part) -> [u32; 2] {
    [if p.texture.desc.dimension == Dimension::D3 { 0 } else { p.layer }, 1]
}

fn deep(t: &Texture) -> bool {
    t.desc.usage & usage::DEPTH != 0
}

fn same(a: &Part, b: &Part) -> bool {
    Arc::ptr_eq(&a.texture.memory, &b.texture.memory) && a.texture.offset == b.texture.offset && (a.mip, layers(a)[0], a.plane) == (b.mip, layers(b)[0], b.plane)
}

/// What a plane of depth is sampled as; else `format`.
fn sampled(p: &Part, format: Format) -> Format {
    match (p.texture.desc.format, p.plane) {
        (Format::D32Float, _) => Format::R32Float,
        (Format::D16Unorm, _) => Format::R16Unorm,
        (Format::D24UnormS8, 0) => Format::R24UnormX8,
        (Format::D24UnormS8, _) => Format::X24G8Uint,
        (Format::D32FloatS8, 0) => Format::R32FloatX8,
        (Format::D32FloatS8, _) => Format::X32G8Uint,
        _ => format,
    }
}

impl Blit {
    pub fn new(gpu: &Arc<Gpu>) -> Blit {
        Blit { gpu: gpu.clone(), now: None, kept: Vec::new(), waits: VecDeque::new(), free: Vec::new() }
    }

    /// What was recorded since the last call is over once `done` is reached.
    pub fn close(&mut self, done: u64) {
        self.waits.extend(self.kept.drain(..).map(|kept| (done, kept)));
    }

    pub fn reached(&mut self, value: u64) {
        let over = self.waits.partition_point(|(done, _)| *done <= value);
        self.free.extend(self.waits.drain(..over).filter_map(|(_, kept)| match kept {
            Kept::Heap(heap) => Some(heap),
            Kept::Between(_) => None,
        }));
        self.free.truncate(4);
    }

    /// Fills `mips` (the first of them is there already, then how many follow)
    /// of `layers` (the first, and how many; not for a volume), each with
    /// the mean of two texels a side of the one before. A last odd row is left
    /// out, as WARP does.
    pub fn mips(&mut self, list: &mut List, tracker: &mut Tracker, texture: &Texture, format: Format, mips: [u32; 2], layers: [u32; 2]) -> Result<(), Error> {
        let volume = texture.desc.dimension == Dimension::D3;
        let layers = if volume { [0, 1] } else { layers };
        need(mips[0].checked_add(mips[1]).is_some_and(|last| last < texture.desc.mips), "mips the texture lacks")?;
        need(layers[1] >= 1 && layers[0].checked_add(layers[1]).is_some_and(|end| end <= texture.desc.layers), "layers the texture lacks")?;
        need(texture.desc.usage & usage::TARGET != 0 && shaders::number(format) == Combine::Float, "mips of what cannot be drawn")?;
        for mip in mips[0] + 1..=mips[0] + mips[1] {
            let (size, from) = (extent(texture, mip), extent(texture, mip - 1));
            let steps = from.map(|side| if side > 1 { 2 } else { 1 });
            let slices = if volume { 0..size[2] } else { layers[0]..layers[0] + layers[1] };
            // All views at first: afterwards nothing can go wrong.
            let views = slices
                .map(|layer| {
                    let from = Part { texture: texture.clone(), mip: mip - 1, layer: if volume { 0 } else { layer }, plane: 0 };
                    Ok((layer, self.view(&from, format, SAME)?))
                })
                .collect::<Result<Vec<_>, Error>>()?;
            let quad = self.quad(What::Mean { volume }, To::Color(format), 1)?;
            tracker.texture(list, texture, [mip - 1, 1], layers, Use::Sampled);
            tracker.texture(list, texture, [mip, 1], layers, Use::Target);
            for (layer, view) in views {
                let to = Part { texture: texture.clone(), mip, layer, plane: 0 };
                let mut words = [0; word::COUNT];
                words[word::STEPS..word::STEPS + 3].copy_from_slice(&steps);
                words[word::SLICE] = if volume { layer } else { 0 };
                quad.draw(list, view, &words, &to, [0, 0, size[0], size[1]]);
            }
        }
        Ok(())
    }

    /// One area into another, of any size and in any format that the numbers can
    /// be turned into. `linear`: between texels, and not beyond the area; else
    /// the nearest. Samples are resolved at first. The target may be a swap
    /// chain's picture. Like every blit this only records: who has the list
    /// submits it.
    pub fn stretch(&mut self, list: &mut List, tracker: &mut Tracker, from: &Seen, to: &Drawn, linear: bool) -> Result<(), Error> {
        let Drawn { part: to, area: to_area, format } = to;
        let (area, to_area, format) = (from.area, *to_area, *format);
        [&from.part, to].into_iter().try_for_each(there)?;
        inside(&from.part, area)?;
        inside(to, to_area)?;
        need(!same(&from.part, to), "a copy onto itself")?;
        need(from.part.plane == 0, "stencil is only copied and resolved")?;
        need(to.texture.desc.usage & usage::TARGET != 0, "a copy into what is no target")?;
        let seen = sampled(&from.part, from.format);
        let kind = shaders::number(seen);
        need(kind == shaders::number(format), "whole numbers become no others")?;
        if let Some(Table { colors, count, .. }) = &from.table {
            need(kind == Combine::Float, "whole numbers have no table")?;
            need(*count >= 2 && u64::from(*count) * 16 <= colors.size, "a table shorter than it says")?;
        }
        if from.part.texture.desc.samples > 1 {
            let plain = self.plain(&from.part, seen)?;
            let all = extent(&from.part.texture, 0);
            let how = if kind == Combine::Float { ResolveHow::Average } else { ResolveHow::First };
            self.resolve(list, tracker, (&from.part, [0, 0, all[0], all[1]]), (&plain, [0, 0]), seen, how)?;
            return self.stretch(list, tracker, &Seen { part: plain, format: seen, ..from.clone() }, &Drawn { part: to.clone(), area: to_area, format }, linear);
        }
        let size = extent(&from.part.texture, from.part.mip);
        let scale: [f32; 2] = core::array::from_fn(|i| (area[i + 2] - area[i]) as f32 / (to_area[i + 2] - to_area[i]) as f32);
        let offset = core::array::from_fn(|i| area[i] as f32 - to_area[i] as f32 * scale[i]);
        let volume = from.part.texture.desc.dimension == Dimension::D3;
        let mut words = stretched(scale, offset, if volume { from.part.layer as f32 + 0.5 } else { 0.5 }, size, area);
        // Both views in one heap.
        self.room(2)?;
        let view = self.view(&from.part, from.format, from.swizzle)?;
        let mut palette = None;
        if let Some(Table { colors, count, palette: by_red }) = &from.table {
            let buffer = Buffer { size: u64::from(*count) * 16, ..colors.clone() };
            words[word::TABLE] = self.place(&ViewDesc::Buffer { buffer, stride: 0, format: Format::Unknown, write: false, counter: None })?.slot;
            words[word::LAST] = count - 1;
            palette = Some(*by_red);
        }
        let linear = linear && kind == Combine::Float && palette != Some(true);
        let quad = self.quad(What::Stretch { linear, palette }, To::Color(format), to.texture.desc.samples)?;
        if let Some(table) = &from.table {
            tracker.buffer(list, &table.colors, Use::Sampled);
        }
        tracker.texture(list, &from.part.texture, [from.part.mip, 1], layers(&from.part), Use::Sampled);
        tracker.texture(list, &to.texture, [to.mip, 1], layers(to), Use::Target);
        quad.draw(list, view, &words, to, to_area);
        Ok(())
    }

    /// An area of a picture with samples to a place in one without. `format`: what
    /// both are taken as; depth and stencil (`Part::plane`) have their own.
    pub fn resolve(&mut self, list: &mut List, tracker: &mut Tracker, (from, area): (&Part, [u32; 4]), (to, at): (&Part, [u32; 2]), format: Format, how: ResolveHow) -> Result<(), Error> {
        [from, to].into_iter().try_for_each(there)?;
        inside(from, area)?;
        let end: [Option<u32>; 2] = core::array::from_fn(|i| at[i].checked_add(area[i + 2] - area[i]));
        let [Some(right), Some(bottom)] = end else { return Err(Error::Invalid("an area outside the picture")) };
        let to_area = [at[0], at[1], right, bottom];
        inside(to, to_area)?;
        need(from.texture.desc.samples > 1 && to.texture.desc.samples == 1, "a resolve goes from samples to none")?;
        need(deep(&to.texture) || to.plane == 0, "stencil resolves into stencil")?;
        let seen = sampled(from, format);
        let kind = shaders::number(seen);
        need(kind == Combine::Float || how != ResolveHow::Average, "whole numbers have no mean")?;
        let uses = |tracker: &mut Tracker, list: &mut List, from_use, to_use| {
            tracker.texture(list, &from.texture, [0, 1], layers(from), from_use);
            tracker.texture(list, &to.texture, [to.mip, 1], layers(to), to_use);
        };

        let whole = |p: &Part, a: [u32; 4]| a[..2] == [0, 0] && a[2..] == extent(&p.texture, p.mip)[..2];
        if how == ResolveHow::Average && !deep(&from.texture) && !deep(&to.texture) && whole(from, area) && whole(to, to_area) {
            uses(tracker, list, Use::CopyFrom, Use::CopyTo);
            list.push(Command::Resolve { from: from.clone(), to: to.clone(), format });
            return Ok(());
        }
        if !deep(&to.texture) && to.texture.desc.usage & usage::TARGET == 0 {
            // Drawn beside it.
            let beside = self.plain(from, seen)?;
            self.resolve(list, tracker, (from, area), (&beside, [area[0], area[1]]), seen, how)?;
            return self.copy(list, tracker, &beside, Area { x0: area[0], y0: area[1], z0: 0, x1: area[2], y1: area[3], z1: 1 }, to, [at[0], at[1], 0]);
        }
        let into = match (deep(&to.texture), to.plane) {
            (false, _) => To::Color(format),
            (true, 0) => To::Depth(to.texture.desc.format),
            (true, _) => To::Stencil(to.texture.desc.format),
        };
        need(!matches!(into, To::Depth(_)) || kind == Combine::Float, "depth is no whole number")?;
        need(!matches!(into, To::Stencil(_)) || kind == Combine::Uint, "stencil is a whole number")?;
        let what = What::Resolve { samples: from.texture.desc.samples as u8, how: how as u8, kind, channel: from.plane, slot: into.slot() };
        let view = self.view(from, format, SAME)?;
        let quad = self.quad(what, into, 1)?;
        uses(tracker, list, Use::Sampled, if deep(&to.texture) { Use::DepthWrite } else { Use::Target });
        let mut words = [0; word::COUNT];
        (words[word::OFFSET], words[word::OFFSET + 1]) = (area[0].wrapping_sub(at[0]), area[1].wrapping_sub(at[1]));
        quad.draw(list, view, &words, to, to_area);
        Ok(())
    }

    /// A texture as large as a part with samples, without them.
    fn plain(&mut self, from: &Part, format: Format) -> Result<Part, Error> {
        let [width, height, _] = extent(&from.texture, from.mip);
        // What a target of stencil's numbers can be.
        let format = match format {
            Format::X24G8Uint | Format::X32G8Uint => Format::R8Uint,
            Format::R24UnormX8 | Format::R32FloatX8 => Format::R32Float,
            format => format,
        };
        let desc = TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::SAMPLED | usage::TARGET };
        let texture = self.gpu.pool.texture(&desc)?;
        self.kept.push(Kept::Between(texture.memory.clone()));
        Ok(Part { texture, mip: 0, layer: 0, plane: 0 })
    }

    /// Bytes to copy by way of.
    fn between(&mut self, size: u64) -> Result<Buffer, Error> {
        let buffer = self.gpu.pool.buffer(size)?;
        self.kept.push(Kept::Between(buffer.memory.clone()));
        Ok(buffer)
    }

    /// A view of one mip, and one layer or the whole volume, in a slot of its own.
    fn view(&mut self, part: &Part, format: Format, swizzle: [u8; 4]) -> Result<Place, Error> {
        let Part { texture, mip, layer, plane } = part;
        let dimension = if texture.desc.dimension == Dimension::Cube { Dimension::D2 } else { texture.desc.dimension };
        let (layer, layers) = if dimension == Dimension::D3 { (0, extent(texture, *mip)[2]) } else { (*layer, 1) };
        let format = sampled(part, format);
        self.place(&ViewDesc::Texture { texture: texture.clone(), format, dimension, mip: *mip, mips: 1, layer, layers, plane: *plane, swizzle, write: false })
    }

    /// Has the next `count` views lie in one heap.
    fn room(&mut self, count: u32) -> Result<(), Error> {
        if self.now.as_ref().is_none_or(|(_, taken)| *taken + count > VIEWS) {
            let heap = match self.free.pop() {
                Some(heap) => heap,
                None => self.gpu.device.views(VIEWS)?,
            };
            let old = self.now.replace((heap, 0));
            self.kept.extend(old.map(|(heap, _)| Kept::Heap(heap)));
        }
        Ok(())
    }

    fn place(&mut self, view: &ViewDesc) -> Result<Place, Error> {
        self.room(1)?;
        let (heap, taken) = self.now.as_mut().ok_or(Error::NoMemory)?;
        heap.set(*taken, view)?;
        *taken += 1;
        Ok(Place { heap: heap.address(), slot: *taken - 1 })
    }

    fn quad(&self, what: What, to: To, samples: u32) -> Result<Quad, Error> {
        let Gpu { device, pipelines, tools, .. } = &*self.gpu;
        let (vertex, pixel) = (tools.shader(What::Cover)?, tools.shader(what)?);
        Ok(Quad { pipeline: covering(device, pipelines, vertex, pixel, to, samples)?, sampler: tools.sampler(device)?, to })
    }
}

/// A slot of a view heap.
#[derive(Clone, Copy)]
struct Place {
    heap: u64,
    slot: u32,
}

/// The root words of [`What::Stretch`]. A texel's middle is at a half.
fn stretched(scale: [f32; 2], offset: [f32; 2], z: f32, size: [u32; 3], area: [u32; 4]) -> [u32; word::COUNT] {
    let mut words = [0; word::COUNT];
    let mut put = |at: usize, some: &[f32]| words[at..at + some.len()].copy_from_slice(&Vec::from_iter(some.iter().map(|v| v.to_bits())));
    put(word::SCALE, &scale);
    put(word::OFFSET, &offset);
    put(word::DEPTH, &[z]);
    put(word::SIZE, &size.map(|side| side as f32));
    put(word::LEAST, &[area[0] as f32 + 0.5, area[1] as f32 + 0.5]);
    put(word::MOST, &[area[2] as f32 - 0.5, area[3] as f32 - 0.5]);
    words
}

struct Quad {
    pipeline: Arc<dyn Pipeline>,
    sampler: u64,
    to: To,
}

impl Quad {
    /// Draws into `area`; the first word becomes the view's.
    fn draw(&self, list: &mut List, from: Place, words: &[u32; word::COUNT], to: &Part, area: [u32; 4]) {
        let mut words = *words;
        words[word::VIEW] = from.slot;
        let at = |format| Some(Attachment { part: Part { plane: 0, ..to.clone() }, format, layers: 1 });
        let (color, depth) = match self.to {
            To::Color(format) => (vec![at(format)], None),
            To::Depth(format) | To::Stencil(format) => (Vec::new(), at(format)),
        };
        let [x0, y0, x1, y1] = area;
        list.push(Command::Pipeline(self.pipeline.clone()));
        list.push(Command::Heaps { views: from.heap, samplers: self.sampler });
        list.root(false, 0, &words);
        list.push(Command::Targets { color, depth });
        list.push(Command::Viewports(vec![Viewport { x: x0 as f32, y: y0 as f32, width: (x1 - x0) as f32, height: (y1 - y0) as f32, near: 0.0, far: 1.0 }]));
        list.push(Command::Scissors(vec![[x0 as i32, y0 as i32, x1 as i32, y1 as i32]]));
        list.push(Command::Draw { vertices: 3, instances: 1, first: 0, first_instance: 0 });
    }
}

/// A pipeline that puts what a pixel shader says into every pixel.
fn covering(device: &Device, pipelines: &Pipelines, vertex: Arc<Shader>, pixel: Arc<Shader>, to: To, samples: u32) -> Result<Arc<dyn Pipeline>, Error> {
    let stencil = matches!(to, To::Stencil(_));
    let face = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: if stencil { StencilOp::Replace } else { StencilOp::Keep }, test: Compare::Always };
    let depth = matches!(to, To::Depth(_));
    let (targets, depth_format) = match to {
        To::Color(format) => (vec![Target { format, blend: None, logic: None, mask: 15 }], Format::Unknown),
        To::Depth(format) | To::Stencil(format) => (Vec::new(), format),
    };
    pipelines.get(
        device,
        &GraphicsDesc {
            vertex,
            middle: None,
            pixel: Some(pixel),
            elements: Vec::new(),
            topology: Topology::Triangles,
            strip_cut: false,
            raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: Depth { test: depth.then_some(Compare::Always), write: depth, stencil, read_mask: 255, write_mask: 255, front: face, back: face },
            depth_format,
            targets,
            alpha_to_coverage: false,
            samples,
            sample_mask: u32::MAX,
        },
    )
}

#[cfg(test)]
mod tests;
