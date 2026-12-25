//! The rules for commands. `List::finish` runs a list through a
//! [`Checker`], which follows the state the commands build up; the back end
//! only sees lists that passed.
//!
//! With `Checks::Safe` the rules are only those of memory, and a command that
//! breaks one is left out ([`Checker::keep`]): what the back end then sees is
//! a list that would have passed those rules.

use crate::access::{Accesses, PartKey, writes};
use crate::base::Core;
use crate::desc::{self, known, need, own};
use crate::device::Hold;
use crate::format::{Facts, Kind, blocks, mip_size, sees};
use crate::heap::{Found, Heap};
use crate::list::Checks;
use crate::pipeline::{self, Address, Drawn, Made, PipelineFacts, Reach, Slot};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::{
    Area, Attachment, Buffer, ClearValue, Command, Dimension, Error, Format, IndirectArg, Memory, Part, Pipeline, QueryKind, ROOT_WORDS, ResolveHow, Texture, Use, ViewDesc,
    usage,
};
use opos_winabi::gpu as abi;

type Checked = Result<(), Error>;

/// What a list uses, for as long as it may run.
#[derive(Default)]
pub struct Holds {
    pub memory: BTreeMap<usize, Arc<Memory>>,
    pub heaps: Vec<Arc<Heap>>,
    pub pipelines: Vec<Arc<dyn Pipeline>>,
}

fn key(memory: &Arc<Memory>) -> usize {
    Arc::as_ptr(memory) as usize
}

/// Some bytes of memory, bound by their address.
struct Bound {
    memory: Arc<Memory>,
    offset: u64,
    size: u64,
}

#[derive(Default)]
struct Targets {
    color: Vec<Option<Attachment>>,
    depth: Option<Attachment>,
    samples: Option<u32>,
}

/// What an indirect command sets itself, so that it is not checked here.
#[derive(Default)]
struct Later {
    root: u128,
    slots: u32,
    indices: bool,
}

pub struct Checker<'a> {
    core: &'a Core,
    queue: u32,
    /// Only the rules of memory count.
    safe: bool,
    /// The list keeps what it uses.
    holding: bool,
    accesses: Accesses,
    holds: Holds,
    /// Of graphics and of compute, like the next two.
    pipeline: [Option<Arc<PipelineFacts>>; 2],
    root: [[u32; ROOT_WORDS]; 2],
    /// Something changed since the last draw (dispatch) was checked.
    changed: [bool; 2],
    /// The indices were checked since then too.
    indices_checked: bool,
    /// How many entries the heaps have.
    views: Option<u64>,
    samplers: Option<u64>,
    vertices: [Option<Bound>; 32],
    indices: Option<Bound>,
    viewports: usize,
    scissors: usize,
    targets: Targets,
    /// Begun and not ended, with where the result goes.
    queries: Vec<(QueryKind, usize, u64)>,
}

/// A mip's size in texels.
fn extent(part: &Part) -> [u32; 3] {
    let d = &part.texture.desc;
    [mip_size(d.width, part.mip), mip_size(d.height, part.mip), mip_size(d.depth, part.mip)]
}

fn texture_key(t: &Texture) -> (usize, u64) {
    (key(&t.memory), t.offset)
}

fn part_key(part: &Part) -> PartKey {
    (part.plane, part.mip, part.layer)
}

/// What a view shows of a layer: texels, or elements in one row.
fn shown(view: &ViewDesc) -> [u64; 2] {
    match view {
        ViewDesc::Null(_) => [u64::MAX; 2],
        ViewDesc::Buffer { buffer, stride, format, .. } => {
            let element = known(*format).map_or(4, |f| f.bytes);
            [buffer.size / u64::from(if *stride == 0 { element } else { *stride }), 1]
        }
        ViewDesc::Texture { texture, mip, .. } => [mip_size(texture.desc.width, *mip), mip_size(texture.desc.height, *mip)].map(u64::from),
    }
}

fn inside(areas: &[[i32; 4]], [width, height]: [u64; 2]) -> Checked {
    let fits = |r: &[i32; 4]| r[0] >= 0 && r[1] >= 0 && r[0] < r[2] && r[1] < r[3] && r[2] as u64 <= width && r[3] as u64 <= height;
    need(areas.iter().all(fits), "an area outside the picture")
}

fn whole(area: &Area, size: [u32; 3]) -> bool {
    [area.x0, area.y0, area.z0] == [0; 3] && [area.x1, area.y1, area.z1] == size
}

/// Bytes a single command of an indirect layout takes.
fn indirect_bytes(arg: &IndirectArg) -> u32 {
    match arg {
        IndirectArg::Draw | IndirectArg::Vertices { .. } | IndirectArg::Indices => 16,
        IndirectArg::DrawIndexed => 20,
        IndirectArg::Dispatch => 12,
        IndirectArg::Root { count, .. } => u32::from(*count) * 4,
    }
}

impl<'a> Checker<'a> {
    pub fn new(core: &'a Core, queue: u32, hold: Hold, checks: Checks) -> Checker<'a> {
        Checker {
            core,
            queue,
            safe: checks == Checks::Safe,
            holding: hold == Hold::Everything,
            accesses: Accesses::default(),
            holds: Holds::default(),
            pipeline: [None, None],
            root: [[0; ROOT_WORDS]; 2],
            changed: [true; 2],
            indices_checked: false,
            views: None,
            samplers: None,
            vertices: [const { None }; 32],
            indices: None,
            viewports: 0,
            scissors: 0,
            targets: Targets::default(),
            queries: Vec::new(),
        }
    }

    pub fn finish(self) -> Result<Holds, Error> {
        self.rule(self.queries.is_empty(), "a query that is not ended")?;
        Ok(self.holds)
    }

    /// A rule that is not about memory: `Safe` does without.
    fn rule(&self, ok: bool, why: &'static str) -> Checked {
        need(ok || self.safe, why)
    }

    /// For `Safe`: whether a command stays in the list, mended if need be.
    pub fn keep(&mut self, command: &mut Command, made: Option<&Arc<dyn Pipeline>>) -> bool {
        if !self.mend(command) {
            return false;
        }
        if self.step(command, made).is_ok() {
            return true;
        }
        // The next draw is looked at in full, whatever this one saw.
        self.changed = [true; 2];
        // What it would have set is not set, here and in the back end.
        match command {
            Command::Pipeline(_) => {
                self.pipeline = [None, None];
                return false;
            }
            Command::Targets { color, depth } => {
                color.clear();
                *depth = None;
            }
            Command::Vertices { slot: 0..32, address, size, stride } => (*address, *size, *stride) = (0, 0, 0),
            Command::Indices { address, size, .. } => (*address, *size) = (0, 0),
            Command::Predicate { from, .. } => *from = None,
            _ => return false,
        }
        // Not even that on a queue that does not run such commands.
        self.step(command, None).is_ok()
    }

    /// Takes out of a command what `Safe` does not refuse all of it for;
    /// false if nothing is left.
    fn mend(&self, command: &mut Command) -> bool {
        let (areas, size) = match command {
            Command::ClearColor { target, areas, .. } | Command::ClearDepth { target, areas, .. } => {
                let [width, height, _] = extent(&target.part);
                (areas, [width, height].map(u64::from))
            }
            Command::ClearStorage { view, areas, .. } => (areas, shown(view)),
            Command::Heaps { views, samplers } => {
                for (address, of_samplers) in [(views, false), (samplers, true)] {
                    if self.heap(*address, of_samplers).is_err() {
                        *address = 0;
                    }
                }
                return true;
            }
            Command::Viewports(list) => {
                list.truncate(16);
                return true;
            }
            Command::Scissors(list) => {
                list.truncate(16);
                return true;
            }
            _ => return true,
        };
        if areas.is_empty() {
            return true;
        }
        let most = size.map(|n| i32::try_from(n).unwrap_or(i32::MAX));
        areas.iter_mut().for_each(|r| *r = [r[0].max(0), r[1].max(0), r[2].min(most[0]), r[3].min(most[1])]);
        areas.retain(|r| r[0] < r[2] && r[1] < r[3]);
        !areas.is_empty()
    }

    /// `made`: the pipeline of a `Command::Pipeline`, as the layer made it.
    pub fn step(&mut self, command: &Command, made: Option<&Arc<dyn Pipeline>>) -> Checked {
        self.allowed(command)?;
        let quiet = matches!(
            command,
            Command::Draw { .. } | Command::DrawIndexed { .. } | Command::Dispatch { .. } | Command::Marker(_) | Command::BlendConstant(_) | Command::StencilRef(_) | Command::Topology(_)
        );
        if !quiet {
            self.changed = [true; 2];
        }
        match command {
            Command::Pipeline(_) => self.set_pipeline(made),
            Command::Heaps { views, samplers } => self.set_heaps(*views, *samplers),
            Command::Root { compute, first, count, words } => {
                let (first, count) = (usize::from(*first), usize::from(*count));
                need((1..=16).contains(&count) && first + count <= ROOT_WORDS, "words outside the root")?;
                self.root[usize::from(*compute)][first..first + count].copy_from_slice(&words[..count]);
                Ok(())
            }
            Command::Vertices { slot, address, size, stride } => {
                need(*slot < 32, "one of 32 slots of vertices")?;
                need(*stride <= 2048, "a stride of up to 2048 bytes")?;
                self.vertices[*slot as usize] = self.bound(*address, *size, 1)?;
                Ok(())
            }
            Command::Indices { address, size, wide } => {
                self.indices = self.bound(*address, *size, if *wide { 4 } else { 2 })?;
                Ok(())
            }
            Command::Viewports(list) => {
                need(list.len() <= 16, "up to 16 viewports")?;
                for v in list.iter().filter(|_| !self.safe) {
                    let edges = [v.x, v.y, v.x + v.width, v.y + v.height];
                    need(edges.iter().all(|e| (-32768.0..=32767.0).contains(e)), "a viewport outside -32768 to 32767")?;
                    need(v.width >= 0.0 && v.height >= 0.0, "a viewport of negative size")?;
                    need([v.near, v.far].iter().all(|d| (0.0..=1.0).contains(d)), "a viewport's depth outside 0 to 1")?;
                }
                self.viewports = list.len();
                Ok(())
            }
            Command::Scissors(list) => {
                need(list.len() <= 16, "up to 16 scissors")?;
                self.rule(list.iter().all(|r| r[0] <= r[2] && r[1] <= r[3]), "a rectangle turned inside out")?;
                self.scissors = list.len();
                Ok(())
            }
            Command::BlendConstant(_) | Command::StencilRef(_) | Command::Marker(_) => Ok(()),
            Command::Targets { color, depth } => self.set_targets(color, depth.as_ref()),
            Command::ClearColor { target, color: _, areas } => {
                self.attachment(target, false)?;
                self.areas(target, areas)?;
                self.attached(target, Use::Target)
            }
            Command::ClearDepth { target, depth, stencil, areas } => {
                let f = self.attachment(target, true)?;
                need(depth.is_some() || stencil.is_some(), "a clear of nothing")?;
                self.rule(depth.is_none_or(|d| (0.0..=1.0).contains(&d)), "a depth outside 0 to 1")?;
                self.rule(stencil.is_none() || f.stencil, "stencil in a format without it")?;
                self.areas(target, areas)?;
                self.attached_planes(target, Use::DepthWrite, [depth.is_some(), stencil.is_some()])
            }
            Command::Draw { vertices, instances, first, first_instance } => {
                self.rule(first.checked_add(*vertices).is_some() && first_instance.checked_add(*instances).is_some(), "a draw past the last number")?;
                self.draw(false, &Later::default())
            }
            Command::DrawIndexed { indices, instances, first, base: _, first_instance } => {
                self.rule(first.checked_add(*indices).is_some() && first_instance.checked_add(*instances).is_some(), "a draw past the last number")?;
                self.draw(true, &Later::default())
            }
            Command::Dispatch { groups } => {
                need(groups.iter().all(|&g| g <= 65535), "up to 65535 groups a side")?;
                self.dispatch(&Later::default())
            }
            Command::Indirect { layout, args, stride, most, counter } => self.indirect(layout, args, *stride, *most, counter.as_ref()),
            Command::FillBuffer { to, value: _ } => {
                self.core.buffer(to)?;
                need(to.offset.is_multiple_of(4) && to.size.is_multiple_of(4), "a fill of whole words")?;
                self.buffer(to, Use::CopyTo)
            }
            Command::CopyBuffer { from, to } => {
                self.core.buffer(from)?;
                self.core.buffer(to)?;
                need(from.size == to.size, "a copy between buffers of two sizes")?;
                let apart = !Arc::ptr_eq(&from.memory, &to.memory) || from.offset + from.size <= to.offset || to.offset + to.size <= from.offset;
                need(apart, "a copy onto itself")?;
                self.buffer(from, Use::CopyFrom)?;
                self.buffer(to, Use::CopyTo)
            }
            Command::CopyTexture { from, area, to, at } => self.copy_texture(from, area, to, *at),
            Command::Upload { from, row, slice, to, area } => {
                self.linear(from, *row, *slice, to, area)?;
                self.buffer(from, Use::CopyFrom)?;
                self.part(to, Use::CopyTo)
            }
            Command::Download { from, area, to, row, slice } => {
                self.linear(to, *row, *slice, from, area)?;
                self.part(from, Use::CopyFrom)?;
                self.buffer(to, Use::CopyTo)
            }
            Command::Resolve { from, to, format } => self.resolve(from, to, *format),
            Command::Barrier { .. } if self.safe => Ok(()),
            Command::Barrier { buffer, texture, before, after } => self.barrier(buffer.as_ref(), texture.as_ref(), *before, *after),
            Command::QueryBegin { kind, to } => {
                need(*kind != QueryKind::Time, "a time is only taken at the end")?;
                let query = self.query(*kind, to)?;
                need(!self.queries.contains(&query), "a query begun twice")?;
                self.queries.push(query);
                Ok(())
            }
            Command::QueryEnd { kind, to } => {
                let query = self.query(*kind, to)?;
                if *kind != QueryKind::Time {
                    let begun = self.queries.iter().position(|q| *q == query).ok_or(Error::Invalid("a query that was not begun"))?;
                    self.queries.swap_remove(begun);
                }
                self.buffer(to, Use::CopyTo)
            }
            Command::Predicate { from: None, .. } => Ok(()),
            Command::Predicate { from: Some(from), .. } => {
                self.core.buffer(from)?;
                need(from.offset.is_multiple_of(8) && from.size >= 8, "a condition of eight bytes")?;
                self.buffer(from, Use::Indirect)
            }
            Command::Topology(topology) => {
                let drawn = self.pipeline[0].as_ref().and_then(|facts| facts.drawn.as_ref()).ok_or(Error::Invalid("a topology without a pipeline"))?;
                need(pipeline::kind(*topology) == pipeline::kind(drawn.topology), "a topology of another kind than its pipeline's")?;
                if pipeline::simple(*topology) { Ok(()) } else { Err(Error::Unsupported) }
            }
            Command::ClearStorage { view, value, areas } => self.clear_storage(view, *value, areas),
            Command::ResolveArea { from, area, to, at, format, how } => self.resolve_area(from, area, to, *at, *format, *how),
            // Piece 10 writes their rules.
            Command::Outputs(_) | Command::DrawFilled { .. } => Err(Error::Unsupported),
        }
    }

    /// Whether the list's queue runs such commands.
    fn allowed(&self, command: &Command) -> Checked {
        use Command::*;
        let least = match command {
            FillBuffer { .. } | CopyBuffer { .. } | CopyTexture { .. } | Upload { .. } | Download { .. } | Barrier { .. } | Predicate { .. } | Marker(_) => abi::QUEUE_COPY,
            QueryEnd { kind: QueryKind::Time, .. } => abi::QUEUE_COPY,
            Root { compute: true, .. } | Heaps { .. } | Dispatch { .. } | Pipeline(_) | ClearStorage { .. } => abi::QUEUE_COMPUTE,
            Indirect { layout, .. } if matches!(layout.last(), Some(IndirectArg::Dispatch)) => abi::QUEUE_COMPUTE,
            _ => abi::QUEUE_GRAPHICS,
        };
        need(self.queue <= least, "a command its queue does not run")
    }

    // ------------------------------------------------- what is set ----

    fn set_pipeline(&mut self, made: Option<&Arc<dyn Pipeline>>) -> Checked {
        let whose = Error::Invalid("a pipeline of another device");
        let pipeline = made.ok_or(whose)?;
        let ours = pipeline.any().downcast_ref::<Made>().ok_or(whose)?;
        if !core::ptr::eq(Arc::as_ptr(&ours.core), self.core) {
            return Err(whose);
        }
        let compute = ours.facts.drawn.is_none();
        need(compute || self.queue == abi::QUEUE_GRAPHICS, "a command its queue does not run")?;
        self.pipeline[usize::from(compute)] = Some(ours.facts.clone());
        if self.holding && !self.holds.pipelines.iter().any(|p| Arc::ptr_eq(p, pipeline)) {
            self.holds.pipelines.push(pipeline.clone());
        }
        Ok(())
    }

    fn set_heaps(&mut self, views: u64, samplers: u64) -> Checked {
        for (address, of_samplers) in [(views, false), (samplers, true)] {
            let found = self.heap(address, of_samplers)?;
            *if of_samplers { &mut self.samplers } else { &mut self.views } = found.as_ref().map(|h| h.count);
            let Some(Found { memory, known: Some(heap), .. }) = found else { continue };
            self.hold(&memory);
            if self.holding && !self.holds.heaps.iter().any(|h| Arc::ptr_eq(h, &heap)) {
                self.holds.heaps.push(heap);
            }
        }
        Ok(())
    }

    fn heap(&self, address: u64, samplers: bool) -> Result<Option<Found>, Error> {
        if address == 0 {
            return Ok(None);
        }
        let found = self.core.heap(address).filter(|h| h.samplers == samplers).ok_or(Error::Invalid("an address that is no heap's"))?;
        need(found.known.is_some() || !self.holding, "a plain heap in a list that holds what it uses")?;
        Ok(Some(found))
    }

    /// The memory behind an address; none for no bytes.
    fn bound(&mut self, address: u64, size: u32, align: u64) -> Result<Option<Bound>, Error> {
        if size == 0 {
            return Ok(None);
        }
        let size = u64::from(size);
        need(address.is_multiple_of(align), "an address at an odd place")?;
        let (memory, offset) = self.core.find(address, size).ok_or(Error::Invalid("an address outside the device's memory"))?;
        self.hold(&memory);
        Ok(Some(Bound { memory, offset, size }))
    }

    fn set_targets(&mut self, color: &[Option<Attachment>], depth: Option<&Attachment>) -> Checked {
        need(color.len() <= 8, "more than eight targets")?;
        let shape = |a: &Attachment| {
            let [width, height, _] = extent(&a.part);
            ([width, height], (a.layers, a.part.texture.desc.samples))
        };
        for a in color.iter().flatten() {
            self.attachment(a, false)?;
            self.hold(&a.part.texture.memory);
        }
        let mut shapes = color.iter().flatten().map(shape);
        let first = shapes.next();
        need(shapes.all(|s| Some(s) == first), "targets of different sizes, layers or samples")?;
        if let Some(depth) = depth {
            self.attachment(depth, true)?;
            self.hold(&depth.part.texture.memory);
            // It may be larger, as in Direct3D 9; the colour's size counts.
            let (size, rest) = shape(depth);
            let covers = first.is_none_or(|(least, same)| size[0] >= least[0] && size[1] >= least[1] && rest == same);
            need(covers, "depth smaller than its targets, or of other layers or samples")?;
        }
        let samples = first.or(depth.map(shape)).map(|(_, (_, samples))| samples);
        let spot = |a: &Attachment| (texture_key(&a.part.texture), a.part.mip, a.part.layer);
        for (i, a) in color.iter().enumerate() {
            let Some(a) = a else { continue };
            let again = color[..i].iter().flatten().any(|b| {
                let ((at, am, al), (bt, bm, bl)) = (spot(a), spot(b));
                at == bt && am == bm && al < bl + b.layers && bl < al + a.layers
            });
            self.rule(!again, "one picture as two targets")?;
        }
        self.targets = Targets { color: color.to_vec(), depth: depth.cloned(), samples };
        Ok(())
    }

    // --------------------------------------------------- resources ----

    fn hold(&mut self, memory: &Arc<Memory>) {
        if self.holding {
            self.holds.memory.entry(key(memory)).or_insert_with(|| memory.clone());
        }
    }

    /// A command uses this memory.
    fn used(&mut self, memory: &Arc<Memory>, by: Use) -> Checked {
        self.hold(memory);
        if writes(by) { self.core.writable(memory) } else { Ok(()) }
    }

    fn buffer(&mut self, b: &Buffer, by: Use) -> Checked {
        self.used(&b.memory, by)?;
        self.bytes(&b.memory, b.offset, b.size, by)
    }

    /// Bytes are used; `Safe` does not follow how.
    fn bytes(&mut self, memory: &Arc<Memory>, offset: u64, size: u64, by: Use) -> Checked {
        if self.safe { Ok(()) } else { self.accesses.bytes(key(memory), offset, size, by) }
    }

    /// As [`Checker::bytes`], of one part of a texture.
    fn parts(&mut self, texture: &Texture, part: PartKey, by: Use) -> Checked {
        if self.safe { Ok(()) } else { self.accesses.part(texture_key(texture), part, by) }
    }

    fn part(&mut self, p: &Part, by: Use) -> Checked {
        self.used(&p.texture.memory, by)?;
        self.parts(&p.texture, part_key(p), by)
    }

    /// The part is there; its format's facts.
    fn there(&self, p: &Part) -> Result<Facts, Error> {
        let t = &p.texture;
        own(self.core, t)?;
        let f = known(t.desc.format)?;
        need(p.mip < t.desc.mips, "a mip the texture lacks")?;
        need(p.layer < t.desc.layers, "a layer the texture lacks")?;
        need(p.plane == 0 || p.plane == 1 && f.stencil, "a plane the texture lacks")?;
        Ok(f)
    }

    /// Something drawn into; layers of a volume are its slices.
    fn attachment(&self, a: &Attachment, depth: bool) -> Result<Facts, Error> {
        let t = &a.part.texture;
        let volume = t.desc.dimension == Dimension::D3;
        let first = Part { layer: if volume { 0 } else { a.part.layer }, ..a.part.clone() };
        let own = self.there(&first)?;
        let all = if volume { extent(&a.part)[2] } else { t.desc.layers };
        need(a.layers >= 1 && a.part.layer.checked_add(a.layers).is_some_and(|end| end <= all), "a layer the texture lacks")?;
        need(a.part.plane == 0, "a target is a texture's first plane")?;
        let f = known(a.format)?;
        if depth {
            need(t.desc.usage & usage::DEPTH != 0, "a texture that was not made for depth")?;
            need(a.format == t.desc.format, "depth in another format than its texture's")?;
        } else {
            need(t.desc.usage & usage::TARGET != 0, "a texture that was not made as a target")?;
            need(sees(t.desc.format, a.format, false) && !f.depth, "a target in a format of another family")?;
            if self.core.back.format(a.format) & usage::TARGET == 0 {
                return Err(Error::Unsupported);
            }
        }
        Ok(own)
    }

    fn areas(&self, a: &Attachment, areas: &[[i32; 4]]) -> Checked {
        let [width, height, _] = extent(&a.part);
        inside(areas, [width, height].map(u64::from))
    }

    fn attached(&mut self, a: &Attachment, by: Use) -> Checked {
        self.attached_planes(a, by, [true, false])
    }

    fn attached_planes(&mut self, a: &Attachment, by: Use, planes: [bool; 2]) -> Checked {
        self.used(&a.part.texture.memory, by)?;
        // A volume's slices count as one part.
        let layers = if a.part.texture.desc.dimension == Dimension::D3 { 0..1 } else { a.part.layer..a.part.layer + a.layers };
        for layer in layers {
            for plane in (0..2).filter(|&p| planes[usize::from(p)]) {
                self.parts(&a.part.texture, (plane, a.part.mip, layer), by)?;
            }
        }
        Ok(())
    }

    /// The area lies in the part, on whole blocks.
    fn area(&self, p: &Part, f: &Facts, a: &Area) -> Checked {
        let size = extent(p);
        let sides = [(a.x0, a.x1, size[0], f.block), (a.y0, a.y1, size[1], f.block), (a.z0, a.z1, size[2], 1)];
        need(sides.iter().all(|&(from, to, size, _)| from < to && to <= size), "an area outside the picture")?;
        need(sides.iter().all(|&(from, to, size, block)| from.is_multiple_of(block) && (to.is_multiple_of(block) || to == size)), "an area of parts of blocks")
    }

    fn copy_texture(&mut self, from: &Part, area: &Area, to: &Part, at: [u32; 3]) -> Checked {
        let (f, g) = (self.there(from)?, self.there(to)?);
        need(f.family == g.family && from.plane == to.plane, "a copy between formats of two families")?;
        need(from.texture.desc.samples == to.texture.desc.samples, "a copy between textures of different samples")?;
        self.area(from, &f, area)?;
        let end = |from: u32, to: u32, at: u32| at.checked_add(to - from).ok_or(Error::Invalid("an area outside the picture"));
        let mut there = Area { x0: at[0], y0: at[1], z0: at[2], x1: end(area.x0, area.x1, at[0])?, y1: end(area.y0, area.y1, at[1])?, z1: end(area.z0, area.z1, at[2])? };
        // Blocks are copied whole, also those a small mip only has a part of.
        let size = extent(to);
        for (end, size) in [(&mut there.x1, size[0]), (&mut there.y1, size[1])] {
            let blocks = end.checked_next_multiple_of(g.block).ok_or(Error::Invalid("an area outside the picture"))?;
            *end = if blocks > size && blocks - size < g.block { size } else { blocks };
        }
        self.area(to, &g, &there)?;
        if f.depth || g.depth || from.texture.desc.samples > 1 {
            need(whole(area, extent(from)) && whole(&there, extent(to)), "depth and samples are copied whole")?;
        }
        need(texture_key(&from.texture) != texture_key(&to.texture) || part_key(from) != part_key(to), "a copy onto itself")?;
        self.part(from, Use::CopyFrom)?;
        self.part(to, Use::CopyTo)
    }

    /// A buffer that holds an area of a texture, row by row.
    fn linear(&self, b: &Buffer, row: u32, slice: u32, p: &Part, area: &Area) -> Checked {
        self.core.buffer(b)?;
        let f = self.there(p)?;
        need(p.texture.desc.samples == 1, "samples are resolved, not copied to a buffer")?;
        self.area(p, &f, area)?;
        let bytes = f.plane_bytes(p.plane);
        let (columns, rows, depth) = (blocks(area.x1 - area.x0, f.block), blocks(area.y1 - area.y0, f.block), area.z1 - area.z0);
        let [row, slice, bytes, columns, rows, depth] = [row, slice, bytes, columns, rows, depth].map(u64::from);
        need([b.offset, row, slice].iter().all(|n| n.is_multiple_of(f.align(p.plane).into())), "rows of whole texels")?;
        need(row >= columns * bytes, "a row shorter than its texels")?;
        let one = (rows - 1) * row + columns * bytes;
        need(depth == 1 || slice >= one, "a slice shorter than its rows")?;
        need((depth - 1) * slice + one <= b.size, "a buffer too small for the area")
    }

    fn resolve(&mut self, from: &Part, to: &Part, format: Format) -> Checked {
        self.there(from)?;
        self.there(to)?;
        need(from.texture.desc.samples > 1 && to.texture.desc.samples == 1, "a resolve goes from samples to none")?;
        need(extent(from) == extent(to), "a resolve between two sizes")?;
        let f = known(format)?;
        need(sees(from.texture.desc.format, format, false) && sees(to.texture.desc.format, format, false), "a resolve in a format of another family")?;
        need(!f.depth && [from, to].iter().all(|p| p.texture.desc.usage & usage::DEPTH == 0 && p.plane == 0), "depth does not resolve")?;
        need(!matches!(f.kind, Kind::Uint | Kind::Sint), "whole numbers do not resolve")?;
        self.part(from, Use::CopyFrom)?;
        self.part(to, Use::CopyTo)
    }

    fn resolve_area(&mut self, from: &Part, area: &Area, to: &Part, at: [u32; 2], format: Format, how: ResolveHow) -> Checked {
        let own = self.there(from)?;
        self.there(to)?;
        let (a, b) = (from.texture.desc, to.texture.desc);
        need(a.samples > 1 && b.samples == 1, "a resolve goes from samples to none")?;
        need(area.z0 == 0 && area.z1 == 1 && b.dimension != Dimension::D3, "a resolve of a flat picture")?;
        self.area(from, &own, area)?;
        let fits = [(area.x0, area.x1, at[0], extent(to)[0]), (area.y0, area.y1, at[1], extent(to)[1])];
        need(fits.iter().all(|&(from, end, at, size)| at.checked_add(end - from).is_some_and(|end| end <= size)), "an area outside the picture")?;
        let f = known(format)?;
        need(from.plane == to.plane, "a resolve between two planes")?;
        let mut kind = f.kind;
        if f.depth || own.depth {
            need(a.format == format && b.format == format, "depth resolves in its own format")?;
            if from.plane == 1 {
                kind = Kind::Uint;
            }
        } else {
            need(sees(a.format, format, false) && sees(b.format, format, false), "a resolve in a format of another family")?;
        }
        need(how != ResolveHow::Average || !matches!(kind, Kind::Uint | Kind::Sint), "whole numbers have no middle")?;
        self.part(from, Use::CopyFrom)?;
        self.part(to, Use::CopyTo)
    }

    fn clear_storage(&mut self, view: &ViewDesc, value: ClearValue, areas: &[[i32; 4]]) -> Checked {
        desc::view(self.core, view)?;
        let (format, write) = match view {
            ViewDesc::Null(_) => return Ok(()),
            ViewDesc::Buffer { format, write, .. } | ViewDesc::Texture { format, write, .. } => (*format, *write),
        };
        need(write, "a clear of a view that is only read")?;
        let numbers = known(format).is_ok_and(|f| !matches!(f.kind, Kind::Uint | Kind::Sint));
        need(numbers || matches!(value, ClearValue::Bits(_)), "whole numbers and words are cleared by their bits")?;
        inside(areas, shown(view))?;
        match view {
            ViewDesc::Null(_) => Ok(()),
            ViewDesc::Buffer { buffer, .. } => self.buffer(buffer, Use::Storage),
            ViewDesc::Texture { texture, format, mip, layer, layers, .. } => {
                let part = Part { texture: texture.clone(), mip: *mip, layer: *layer, plane: 0 };
                self.attached(&Attachment { part, format: *format, layers: *layers }, Use::Storage)
            }
        }
    }

    fn query(&self, kind: QueryKind, to: &Buffer) -> Result<(QueryKind, usize, u64), Error> {
        if kind == QueryKind::Time && self.core.back.info().timer == 0 || matches!(kind, QueryKind::Output(_)) {
            return Err(Error::Unsupported);
        }
        self.core.buffer(to)?;
        let bytes = if kind == QueryKind::Statistics { 88 } else { 8 };
        need(to.offset.is_multiple_of(8) && to.size >= bytes, "room for a query's result")?;
        Ok((kind, key(&to.memory), to.offset))
    }

    fn barrier(&mut self, buffer: Option<&Buffer>, texture: Option<&Texture>, before: Use, after: Use) -> Checked {
        let copies = |u| matches!(u, Use::Common | Use::CopyFrom | Use::CopyTo);
        let draws = |u| matches!(u, Use::Target | Use::DepthWrite | Use::DepthRead | Use::Vertex | Use::Index);
        for u in [before, after] {
            need(self.queue != abi::QUEUE_COPY || copies(u), "a use its queue does not know")?;
            need(self.queue != abi::QUEUE_COMPUTE || !draws(u), "a use its queue does not know")?;
        }
        if let Some(t) = texture {
            own(self.core, t)?;
            for u in [before, after] {
                let bits = match u {
                    Use::Common | Use::CopyFrom | Use::CopyTo => continue,
                    Use::Target => usage::TARGET,
                    Use::DepthWrite | Use::DepthRead => usage::DEPTH,
                    Use::Sampled => usage::SAMPLED,
                    Use::Storage => usage::STORAGE,
                    Use::Screen => usage::SCREEN,
                    Use::Vertex | Use::Index | Use::Constant | Use::Indirect => 0,
                };
                need(t.desc.usage & bits != 0, "a use the texture was not made for")?;
            }
            self.hold(&t.memory);
            self.accesses.texture_barrier(texture_key(t), before, after)?;
        }
        if let Some(b) = buffer {
            self.core.buffer(b)?;
            let pictures = |u| matches!(u, Use::Target | Use::DepthWrite | Use::DepthRead | Use::Screen);
            need(!pictures(before) && !pictures(after), "a use only textures have")?;
            self.hold(&b.memory);
            self.accesses.buffer_barrier(key(&b.memory), b.offset, b.size, before, after)?;
        }
        if texture.is_none() && buffer.is_none() {
            self.accesses.barrier(before, after);
        }
        Ok(())
    }

    // ------------------------------------------ draws and dispatches ----

    fn draw(&mut self, indexed: bool, later: &Later) -> Checked {
        let facts = self.pipeline[0].clone();
        let Some(PipelineFacts { reach, drawn: Some(drawn) }) = facts.as_deref() else { return Err(Error::Invalid("a draw without a pipeline")) };
        self.rule(self.viewports > 0 && self.scissors >= self.viewports, "a draw without viewports and as many scissors")?;
        let changed = core::mem::take(&mut self.changed[0]);
        if indexed && !later.indices && (changed || !self.indices_checked) {
            self.rule(self.indices.is_some(), "a draw without its indices")?;
            if let Some(b) = self.indices.as_ref().filter(|_| !self.safe) {
                self.accesses.bytes(key(&b.memory), b.offset, b.size, Use::Index)?;
            }
            self.indices_checked = true;
        } else if changed {
            self.indices_checked = false;
        }
        if !changed {
            return Ok(());
        }
        self.reached(0, reach, later.root)?;
        for &slot in drawn.slots.iter().filter(|&&s| !self.safe && later.slots >> s & 1 == 0) {
            if let Some(b) = &self.vertices[slot as usize] {
                self.accesses.bytes(key(&b.memory), b.offset, b.size, Use::Vertex)?;
            }
        }
        self.drawn_into(drawn)
    }

    fn drawn_into(&mut self, drawn: &Drawn) -> Checked {
        let targets = core::mem::take(&mut self.targets);
        let result = self.drawn_to(drawn, &targets);
        self.targets = targets;
        result
    }

    fn drawn_to(&mut self, drawn: &Drawn, targets: &Targets) -> Checked {
        need(targets.samples.is_none_or(|s| s == drawn.samples), "a pipeline of other samples than its targets")?;
        for (a, format) in targets.color.iter().zip(&drawn.targets) {
            let Some(a) = a else { continue };
            if *format == Format::Unknown {
                continue;
            }
            need(a.format == *format, "a pipeline of another format than its target")?;
            self.attached(a, Use::Target)?;
        }
        match &targets.depth {
            Some(a) if drawn.depth != Format::Unknown => {
                need(a.format == drawn.depth, "a pipeline of another format than its depth")?;
                let stencil = known(a.format)?.stencil;
                if drawn.depth_writes || drawn.depth_reads {
                    self.attached_planes(a, if drawn.depth_writes { Use::DepthWrite } else { Use::DepthRead }, [true, stencil])?;
                }
            }
            Some(_) => {}
            None => self.rule(!drawn.depth_reads, "a depth test without depth")?,
        }
        Ok(())
    }

    fn dispatch(&mut self, later: &Later) -> Checked {
        let Some(facts) = self.pipeline[1].clone() else { return Err(Error::Invalid("a dispatch without a pipeline")) };
        if !core::mem::take(&mut self.changed[1]) {
            return Ok(());
        }
        self.reached(1, &facts.reach, later.root)
    }

    /// What the shaders reach through the root is there.
    fn reached(&mut self, which: usize, reach: &Reach, later: u128) -> Checked {
        let root = self.root[which];
        let inside = |slots: &[Slot], count: Option<u64>| {
            if slots.is_empty() {
                return Ok(());
            }
            let Some(count) = count else { return Err(Error::Invalid("a shader reads a heap that is not set")) };
            let ends = |s: &Slot| later >> s.table & 1 != 0 || u64::from(root[s.table as usize]) + u64::from(s.index) < count;
            need(slots.iter().all(ends), "a shader reads past its heap")
        };
        inside(&reach.views, self.views)?;
        inside(&reach.samplers, self.samplers)?;
        for &Address { word, written } in reach.addresses.iter().filter(|a| later >> a.word & 3 == 0) {
            let address = u64::from(root[word as usize]) | u64::from(root[word as usize + 1]) << 32;
            need(address.is_multiple_of(4), "an address at an odd place")?;
            let (memory, offset) = self.core.find(address, 4).ok_or(Error::Invalid("an address outside the device's memory"))?;
            if written {
                self.buffer(&Buffer { memory, offset, size: 4 }, Use::Storage)?;
            } else {
                if !self.safe {
                    self.accesses.root(key(&memory), offset, 4)?;
                }
                self.hold(&memory);
            }
        }
        Ok(())
    }

    fn indirect(&mut self, layout: &[IndirectArg], args: &Buffer, stride: u32, most: u32, counter: Option<&Buffer>) -> Checked {
        let ends = |a: &IndirectArg| matches!(a, IndirectArg::Draw | IndirectArg::DrawIndexed | IndirectArg::Dispatch);
        let Some((last, before)) = layout.split_last() else { return Err(Error::Invalid("an indirect command of nothing")) };
        need(ends(last) && !before.iter().any(ends), "an indirect command ends with its one draw or dispatch")?;
        let compute = *last == IndirectArg::Dispatch;
        let mut later = Later::default();
        for arg in before {
            match *arg {
                IndirectArg::Root { compute: of, first, count } => {
                    need(of == compute, "root words of the other kind of pipeline")?;
                    need((1..=16).contains(&count) && usize::from(first) + usize::from(count) <= ROOT_WORDS, "words outside the root")?;
                    later.root |= ((1 << count) - 1) << first;
                }
                IndirectArg::Vertices { slot } => {
                    need(slot < 32 && !compute, "one of 32 slots of vertices")?;
                    later.slots |= 1 << slot;
                }
                _ => {
                    need(*last == IndirectArg::DrawIndexed, "indices for a draw without them")?;
                    later.indices = true;
                }
            }
        }
        let bytes = u64::from(layout.iter().map(indirect_bytes).fold(0, u32::saturating_add));
        self.core.buffer(args)?;
        need(most >= 1, "an indirect command that never runs")?;
        need(stride.is_multiple_of(4) && (u64::from(stride) >= bytes || most == 1), "a stride of whole words, no shorter than a command")?;
        need(args.offset.is_multiple_of(4) && u64::from(most - 1) * u64::from(stride) + bytes <= args.size, "room for the most commands")?;
        if compute { self.dispatch(&later)? } else { self.draw(*last == IndirectArg::DrawIndexed, &later)? }
        self.buffer(args, Use::Indirect)?;
        if let Some(counter) = counter {
            self.core.buffer(counter)?;
            need(counter.offset.is_multiple_of(4) && counter.size >= 4, "a counter is a word")?;
            self.buffer(&Buffer { size: 4, ..counter.clone() }, Use::Indirect)?;
        }
        self.changed = [true; 2];
        Ok(())
    }
}
