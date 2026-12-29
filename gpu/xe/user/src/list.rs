//! A list on the render engine: commands of the layer become commands of the
//! hardware. Draws and dispatches are here, with clears, resolves and copies,
//! which are draws and dispatches of the back end's own.

use crate::batch::{Batch, Block};
use crate::caches::{self, barrier};
use crate::compute::{Compute, Groups, threads};
use crate::device::Shared;
use crate::draw::{Drawing, Range, Root, dirty};
use crate::engine::{Engine, Mode};
use crate::forms::*;
use crate::graphics::{Graphics, topology};
use crate::kit::{Fill, Shape, TOGETHER, fills, moves as words};
use crate::layout::{Plane, mip_size};
use crate::moves::{self, Piece};
use crate::numbers::{Do, Holds, Keep, Numbers, RENDER, predicate, reg, set};
use crate::surface::{Look, plane, start, typed};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;

/// What general registers hold as long as the list runs.
pub mod held {
    /// All ones where the application's predicate lets commands run.
    pub const ASK: u8 = 14;
    /// Lanes of the back end's own dispatches, which statistics leave out, and
    /// where the counter stood before the last.
    pub const EXCESS: u8 = 13;
    pub const BEFORE: u8 = 12;
    /// How many indirect commands there are.
    pub const COUNT: u8 = 11;
}

pub struct List<'a> {
    pub shared: &'a Shared,
    pub engine: Engine,
    /// The state that no draw changes is in the engine.
    fixed: bool,
    pub drawing: Drawing,
    pub computing: Option<Arc<dyn Pipeline>>,
    pub root: Root,
    /// The memory threads that compute have.
    scratch: Option<(u32, u32)>,
    /// Commands run only if the predicate holds.
    pub asked: bool,
    /// Queries that have begun: what they count, where to, and where what the
    /// counters said is.
    pub queries: Vec<(QueryKind, u64, u64)>,
}

/// Puts a list for the render engine into memory.
pub fn translate(shared: &Shared, commands: &[Command]) -> Result<(Block, Vec<Arc<dyn Pipeline>>), Error> {
    let mut batch = Batch::new(shared);
    let scrap = batch.states.write(&[0; 16], 64)?;
    let drawing = Drawing { dirty: dirty::ALL, ..Drawing::default() };
    let engine = Engine::new(batch, scrap);
    let mut list = List { shared, engine, fixed: false, drawing, computing: None, root: Root::default(), scratch: None, asked: false, queries: Vec::new() };
    let mut used = Vec::new();
    for command in commands {
        if let Command::Pipeline(p) = command {
            used.push(p.clone());
        }
        list.run(command)?;
    }
    Ok((list.engine.finish().finish()?, used))
}

impl List<'_> {
    fn run(&mut self, command: &Command) -> Result<(), Error> {
        let d = &mut self.drawing;
        match command {
            Command::Pipeline(p) if p.any().is::<Compute>() => self.computing = Some(p.clone()),
            Command::Pipeline(p) => {
                (d.pipeline, d.topology) = (Some(p.clone()), None);
                d.dirty |= dirty::PIPELINE;
            }
            Command::Heaps { views, samplers } => {
                for root in [&mut d.root, &mut self.root] {
                    root.heaps(*views, *samplers);
                }
                d.dirty |= dirty::ROOT;
            }
            Command::Root { compute: true, first, count, words } => self.root.set(*first, &words[..usize::from(*count)]),
            Command::Root { compute: false, first, count, words } => {
                d.root.set(*first, &words[..usize::from(*count)]);
                d.dirty |= dirty::ROOT;
            }
            Command::Vertices { slot, address, size, stride } => {
                d.vertices[*slot as usize] = (Range { address: *address, size: *size }, *stride);
                d.dirty |= dirty::VERTICES;
            }
            Command::Indices { address, size, wide } => {
                d.indices = Some((Range { address: *address, size: *size }, *wide));
                d.dirty |= dirty::INDICES;
            }
            Command::Viewports(v) => {
                d.viewports.clone_from(v);
                d.dirty |= dirty::VIEWPORTS;
            }
            Command::Scissors(s) => {
                d.scissors.clone_from(s);
                d.dirty |= dirty::SCISSORS;
            }
            Command::BlendConstant(c) => {
                d.constant = Some(*c);
                d.dirty |= dirty::CONSTANT;
            }
            Command::StencilRef(r) => {
                d.reference = *r;
                d.dirty |= dirty::STENCIL;
            }
            Command::Targets { color, depth } => {
                d.color.clone_from(color);
                d.depth.clone_from(depth);
                d.dirty |= dirty::TARGETS;
            }
            Command::ClearColor { target, color, areas } => return self.clear_color(target, *color, areas),
            Command::ClearDepth { target, depth, stencil, areas } => return self.clear_depth(target, *depth, *stencil, areas),
            Command::Resolve { from, to, format } => return self.resolve(from, to, *format),
            Command::Draw { vertices, instances, first, first_instance } => {
                return self.draw(&Draw { indexed: false, count: *vertices, instances: *instances, first: *first, base: 0, first_instance: *first_instance });
            }
            Command::DrawIndexed { indices, instances, first, base, first_instance } => {
                return self.draw(&Draw { indexed: true, count: *indices, instances: *instances, first: *first, base: *base, first_instance: *first_instance });
            }
            Command::Dispatch { groups } => {
                let (Some(p), false) = (self.computing.clone(), groups.contains(&0)) else { return Ok(()) };
                let Some(p) = p.any().downcast_ref::<Compute>() else { return Ok(()) };
                self.ready(p)?;
                let constants = p.constants(&mut self.engine.batch, |n| self.root.word(n))?;
                p.walk(&mut self.engine.batch, constants, Groups::Are(*groups), self.asked);
            }
            Command::Indirect { layout, args, stride, most, counter } => return self.indirect(layout, args, *stride, *most, counter.as_ref()),
            Command::FillBuffer { to, value } => {
                let mut pieces = Vec::new();
                moves::bytes(None, at(to), to.size, &mut pieces);
                return self.move_all(&pieces, *value);
            }
            Command::CopyBuffer { from, to } => return self.moved(|out| moves::bytes(Some(at(from)), at(to), from.size.min(to.size), out)),
            Command::CopyTexture { from, area, to, at } => return self.moved(|out| moves::texture(from, area, to, *at, out)),
            Command::Upload { from, row, slice, to, area } => return self.moved(|out| moves::upload(from, *row, *slice, to, area, out)),
            Command::Download { from, area, to, row, slice } => return self.moved(|out| moves::download(from, area, to, *row, *slice, out)),
            Command::Barrier { before, after, .. } => self.engine.wait(barrier(*before, *after)),
            Command::QueryBegin { kind, to } => return self.begin(*kind, at(to)),
            Command::QueryEnd { kind, to } => return self.end(*kind, at(to)),
            Command::Predicate { from, equal_zero } => self.predicate(from.as_ref().map(at), *equal_zero),
            Command::Topology(t) => {
                d.topology = Some(topology(*t)?);
                d.dirty |= dirty::TOPOLOGY;
            }
            Command::Marker(_) => {}
            // Not before the driver has run on a chip.
            Command::Outputs(_) | Command::DrawFilled { .. } | Command::ClearStorage { .. } | Command::ResolveArea { .. } => return Err(Error::Unsupported),
        }
        Ok(())
    }

    /// The engine's own arithmetic.
    pub fn numbers(&mut self) -> Numbers<'_> {
        Numbers { batch: &mut self.engine.batch, base: RENDER }
    }

    fn predicate(&mut self, from: Option<u64>, equal_zero: bool) {
        self.asked = from.is_some();
        let Some(from) = from else { return };
        // Shaders may have written it.
        self.engine.settle();
        let mut n = self.numbers();
        n.load(held::ASK, from);
        n.is(0, 0);
        n.work(held::ASK, held::ASK, Do::Or, 0, if equal_zero { Keep::NotZero } else { Keep::Zero });
        self.ask();
    }

    /// Makes the engine's predicate the application's.
    fn ask(&mut self) {
        self.numbers().give(held::ASK, reg::PREDICATE_FIRST);
        self.compared(0);
        predicate(&mut self.engine.batch, Holds::Differ);
    }

    /// What the predicate's first number is compared with.
    fn compared(&mut self, with: u32) {
        set(&mut self.engine.batch, reg::PREDICATE_SECOND, with);
        set(&mut self.engine.batch, reg::PREDICATE_SECOND + 4, 0);
    }

    /// Everything a draw needs but the draw. False: nothing can come of it.
    fn prepare(&mut self) -> Result<bool, Error> {
        if self.engine.mode(Mode::Draw) || !self.fixed {
            self.engine.fixed();
            (self.fixed, self.scratch) = (true, None);
            self.drawing.dirty = dirty::ALL;
        }
        self.engine.draw();
        let some = self.drawing.send(&mut self.engine)?;
        self.engine.settle();
        Ok(some)
    }

    fn draw(&mut self, d: &Draw) -> Result<(), Error> {
        if d.count == 0 || d.instances == 0 || !self.prepare()? {
            return Ok(());
        }
        let (topology, asked) = (self.topology(), self.asked);
        self.engine.batch.put(&primitive::FORM, |f| {
            use primitive as p;
            f.set(p::PREDICATE_ENABLE, u32::from(asked)).set(p::PRIMITIVE_TOPOLOGY_TYPE, topology).set(p::VERTEX_ACCESS_TYPE, u32::from(d.indexed));
            f.set(p::VERTEX_COUNT_PER_INSTANCE, d.count).set(p::START_VERTEX_LOCATION, d.first).set(p::INSTANCE_COUNT, d.instances);
            f.set(p::START_INSTANCE_LOCATION, d.first_instance).set(p::BASE_VERTEX_LOCATION, d.base as u32);
        });
        Ok(())
    }

    fn topology(&self) -> u32 {
        let own = || self.drawing.pipeline.as_ref().and_then(|p| p.any().downcast_ref::<Graphics>()).map_or(0, |p| p.topology);
        self.drawing.topology.unwrap_or_else(own)
    }

    /// Everything threads that compute need before their constants.
    fn ready(&mut self, p: &Compute) -> Result<(), Error> {
        if self.engine.mode(Mode::Compute) {
            self.scratch = None;
        }
        let wants = p.scratch();
        // Memory that nobody uses need not go.
        if self.scratch.is_none_or(|has| wants != (0, 0) && has != wants) {
            self.engine.wait(caches::WAIT);
            self.engine.settle();
            threads(&mut self.engine.batch, self.shared.threads, wants);
            self.scratch = Some(wants);
        }
        self.engine.settle();
        Ok(())
    }

    fn moved(&mut self, fill: impl FnOnce(&mut Vec<Piece>)) -> Result<(), Error> {
        let mut pieces = Vec::new();
        fill(&mut pieces);
        self.move_all(&pieces, 0)
    }

    fn move_all(&mut self, pieces: &[Piece], value: u32) -> Result<(), Error> {
        let counted = self.queries.iter().any(|q| q.0 == QueryKind::Statistics);
        if counted {
            self.engine.wait(caches::WAIT);
            self.engine.settle();
            self.numbers().take(held::BEFORE, reg::COMPUTED);
        }
        // Copies onto each other come one after the other.
        if pieces.iter().any(|p| self.engine.written.meets(&p.to.seen(p.bytes, p.size))) {
            self.engine.wait(caches::DATA);
        }
        for piece in pieces {
            let to = piece.to.seen(piece.bytes, piece.size);
            let from = piece.from.map(|f| f.seen(piece.bytes, piece.size));
            let p = self.shared.kit.moving(self.shared, from.map_or(Shape::Value, |f| f.shape), to.shape)?;
            let mut root = Root::default();
            for (table, at, side) in [(words::TO, words::TO_AT, Some(to)), (words::FROM, words::FROM_AT, from)] {
                let Some(side) = side else { continue };
                let view = self.engine.batch.views.write(&typed(side.address, side.size, plain(piece.bytes))?, 64)?;
                root.0[table as usize] = crate::place::offset(view) / VIEW_BYTES as u32;
                root.set(at as u8, &side.words);
            }
            let size = piece.size.map(|n| n as u32);
            let sample = piece.from.map_or(0, |f| f.sample.max(piece.to.sample));
            for (n, word) in [(words::WIDTH, size[0]), (words::BYTES, piece.bytes.ilog2()), (words::MASK, piece.mask), (words::SAMPLE, sample), (words::VALUE, value)] {
                root.0[n as usize] = word;
            }
            self.ready(&p)?;
            let constants = p.constants(&mut self.engine.batch, |n| root.word(n))?;
            p.walk(&mut self.engine.batch, constants, Groups::Are([size[0].div_ceil(TOGETHER), size[1], size[2]]), self.asked);
        }
        if counted {
            self.engine.wait(caches::WAIT);
            self.engine.settle();
            let mut n = self.numbers();
            n.take(0, reg::COMPUTED);
            n.work(0, 0, Do::Sub, held::BEFORE, Keep::Result);
            n.work(held::EXCESS, held::EXCESS, Do::Add, 0, Keep::Result);
        }
        Ok(())
    }

    fn clear_color(&mut self, target: &Attachment, color: [f32; 4], areas: &[[i32; 4]]) -> Result<(), Error> {
        let color = color.map(|c| match opos_texture::kind(target.format) {
            opos_texture::Kind::Uint => c as u32,
            opos_texture::Kind::Sint => c as i32 as u32,
            _ => c.to_bits(),
        });
        let mut root = Root::default();
        root.set(fills::COLOR as u8, &color);
        self.fill(Fill::Color, target, target.format, root, 0, areas)
    }

    fn clear_depth(&mut self, target: &Attachment, depth: Option<f32>, stencil: Option<u8>, areas: &[[i32; 4]]) -> Result<(), Error> {
        let format = target.part.texture.desc.format;
        let what = Fill::Depth { depth: depth.is_some(), stencil: stencil.is_some() && crate::format::has_stencil(format) };
        let mut root = Root::default();
        root.0[fills::DEPTH as usize] = depth.unwrap_or(0.0).clamp(0.0, 1.0).to_bits();
        self.fill(what, target, format, root, stencil.unwrap_or(0), areas)
    }

    fn resolve(&mut self, from: &Part, to: &Part, format: Format) -> Result<(), Error> {
        let t = &from.texture;
        let look = Look { format, dimension: Dimension::D2, mip: from.mip, mips: 1, layer: from.layer, layers: 1, target: false, swizzle: [0, 1, 2, 3] };
        let view = self.engine.batch.views.write(&plane(&Plane::new(&t.desc, 0), start(t, 0), &look), 64)?;
        let mut root = Root::default();
        root.0[fills::VIEW as usize] = crate::place::offset(view) / VIEW_BYTES as u32;
        let target = Attachment { part: to.clone(), format, layers: 1 };
        self.fill(Fill::Resolve { from: t.desc.samples as u8 }, &target, format, root, 0, &[])
    }

    /// Draws over areas of a target, or all of it, with a pipeline of the back
    /// end's own.
    fn fill(&mut self, what: Fill, target: &Attachment, format: Format, root: Root, reference: u8, areas: &[[i32; 4]]) -> Result<(), Error> {
        let d = &target.part.texture.desc;
        let size = [d.width, d.height].map(|s| mip_size(s, target.part.mip));
        let all = [[0, 0, size[0] as i32, size[1] as i32]];
        let pipeline: Arc<dyn Pipeline> = self.shared.kit.filling(self.shared, what, format, d.samples)?;
        let deep = matches!(what, Fill::Depth { .. });
        let own = Drawing {
            pipeline: Some(pipeline),
            root,
            viewports: vec![Viewport { x: 0.0, y: 0.0, width: size[0] as f32, height: size[1] as f32, near: 0.0, far: 1.0 }],
            reference,
            color: if deep { Vec::new() } else { vec![Some(target.clone())] },
            depth: deep.then(|| target.clone()),
            dirty: dirty::ALL,
            ..Drawing::default()
        };
        let theirs = core::mem::replace(&mut self.drawing, own);
        let done = if areas.is_empty() { &all[..] } else { areas }.iter().try_for_each(|area| {
            self.drawing.scissors = vec![*area];
            self.drawing.dirty |= dirty::SCISSORS;
            self.draw(&Draw { indexed: false, count: 3, instances: target.layers, first: 0, base: 0, first_instance: 0 })
        });
        self.drawing = theirs;
        self.drawing.dirty = dirty::ALL;
        done
    }

    fn indirect(&mut self, layout: &[IndirectArg], args: &Buffer, stride: u32, most: u32, counter: Option<&Buffer>) -> Result<(), Error> {
        self.engine.settle();
        if let Some(counter) = counter {
            let mut n = self.numbers();
            n.load_word(held::COUNT, at(counter));
        }
        if counter.is_some() && self.asked {
            self.numbers().work(held::COUNT, held::COUNT, Do::And, held::ASK, Keep::Result);
        }
        let last = layout.last().copied();
        let from = |i: u32| at(args) + u64::from(i) * u64::from(stride);
        match last {
            Some(IndirectArg::Dispatch) => self.indirect_groups(layout, &from, most, counter.is_some())?,
            Some(IndirectArg::Draw | IndirectArg::DrawIndexed) => self.indirect_draws(layout, &from, most, counter.is_some())?,
            _ => return Ok(()),
        }
        if counter.is_some() && self.asked {
            self.ask();
        }
        Ok(())
    }

    /// Before the command `i` of those the counter counts.
    pub fn counted(&mut self, i: u32) {
        if i == 0 {
            self.numbers().give(held::COUNT, reg::PREDICATE_FIRST);
        }
        self.compared(i);
        predicate(&mut self.engine.batch, if i == 0 { Holds::Differ } else { Holds::Until });
    }

    pub fn prepare_draw(&mut self) -> Result<bool, Error> {
        self.prepare()
    }

    pub fn prepare_groups(&mut self, p: &Compute) -> Result<(), Error> {
        self.ready(p)
    }

    pub fn draws(&self) -> u32 {
        self.topology()
    }
}

struct Draw {
    indexed: bool,
    count: u32,
    instances: u32,
    first: u32,
    base: i32,
    first_instance: u32,
}

pub fn at(buffer: &Buffer) -> u64 {
    buffer.memory.address + buffer.offset
}

/// The format of elements that are only moved.
fn plain(bytes: u32) -> Format {
    match bytes {
        1 => Format::R8Uint,
        2 => Format::R16Uint,
        4 => Format::R32Uint,
        8 => Format::Rg32Uint,
        _ => Format::Rgba32Uint,
    }
}
