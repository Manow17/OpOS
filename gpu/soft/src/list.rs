//! Lists of commands: translated once, on the thread that recorded them, into
//! steps that name memory by address, and run as often as they are submitted.

use crate::compute::Compute;
use crate::grid::{self, Copy, Grid, Resolve, Texel, plane, pointer};
use crate::pipeline::{Graphics, Root, assembled};
use crate::sys;
use crate::watch::{Watch, Watched};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use opos_gputypes::backend::{Crew, Ready};
use opos_gputypes::{Attachment, ClearValue, Command, Error, Format, IndirectArg, Part, Pipeline, QueryKind, ROOT_WORDS, Topology, ViewDesc, Viewport};
use opos_raster::{Counts, Drawing, Plane, Stream};
use opos_shader::run::Program;
use opos_texture::HELP;

/// The place of Direct3D 11's CSInvocations among the statistics.
const COMPUTE_RUNS: usize = 10;
/// Most groups on a side; an indirect dispatch of more does nothing.
const MOST_GROUPS: u32 = 65535;

struct Targets {
    color: [Option<Plane>; 8],
    depth: Option<Plane>,
}

/// Commands of the same kind that come after one another.
struct Indirect {
    layout: Arc<[IndirectArg]>,
    args: *const u8,
    stride: usize,
    most: u32,
    counter: Option<*const u32>,
}

/// A command without the memory it names: only `Queue`'s caller keeps that
/// alive (`Hold::Nothing`).
enum Step {
    /// One that names none, as it was recorded.
    Plain(Command),
    Targets(Box<Targets>),
    Clear { plane: Plane, texel: Texel, areas: Vec<[i32; 4]> },
    /// Ranges of bytes.
    Fill { to: Grid, texel: Texel, ranges: Vec<[usize; 2]> },
    CopyBytes { from: Grid, to: Grid, size: usize },
    Copy(Box<Copy>),
    Resolve(Box<Resolve>),
    Indirect(Indirect),
    Begin { kind: QueryKind, to: *mut u64 },
    End { kind: QueryKind, to: *mut u64 },
    Predicate(Option<(*const u64, bool)>),
}

impl Step {
    /// Whether a predicate leaves it out: all that draws, computes, copies or
    /// clears, but nothing that sets a state or belongs to a query.
    fn conditional(&self) -> bool {
        match self {
            Step::Plain(command) => matches!(command, Command::Draw { .. } | Command::DrawIndexed { .. } | Command::Dispatch { .. }),
            Step::Clear { .. } | Step::Fill { .. } | Step::CopyBytes { .. } | Step::Copy(_) | Step::Resolve(_) | Step::Indirect(_) => true,
            Step::Targets(_) | Step::Begin { .. } | Step::End { .. } | Step::Predicate(_) => false,
        }
    }
}

pub struct List {
    steps: Vec<Step>,
}

// SAFETY: the addresses in it are of memory that whoever submits the list
// keeps, and orders with fences.
unsafe impl Send for List {}
// SAFETY: as above; a list itself never changes.
unsafe impl Sync for List {}

impl Ready for List {
    fn any(&self) -> &dyn Any {
        self
    }
}

impl List {
    pub fn new(commands: &[Command]) -> Result<List, Error> {
        let mut steps = Vec::with_capacity(commands.len());
        for command in commands {
            steps.extend(translate(command)?);
        }
        Ok(List { steps })
    }

    /// Runs it, up to the step under way when it is stopped.
    ///
    /// # Safety
    /// What the list names is there, and nobody touches it in a way the
    /// layer's fences and barriers do not order.
    pub unsafe fn run(&self, crew: &dyn Crew, watch: &Watch) -> Result<(), Error> {
        let mut state = State::new(crew, watch);
        for step in &self.steps {
            if watch.stopped() {
                break;
            }
            // SAFETY: the caller's promise.
            unsafe { state.step(step)? };
        }
        Ok(())
    }
}

fn translate(command: &Command) -> Result<Option<Step>, Error> {
    Ok(Some(match command {
        Command::Barrier { .. } | Command::Marker(_) => return Ok(None), // steps run one after another
        Command::Topology(topology) if !assembled(*topology) => return Err(Error::Unsupported),
        // Piece 10.
        Command::Outputs(_) | Command::DrawFilled { .. } => return Err(Error::Unsupported),
        Command::Pipeline(p) => {
            if !p.any().is::<Graphics>() && !p.any().is::<Compute>() {
                return Err(Error::Invalid("a pipeline of another back end"));
            }
            Step::Plain(command.clone())
        }
        Command::Heaps { .. }
        | Command::Root { .. }
        | Command::Vertices { .. }
        | Command::Indices { .. }
        | Command::Viewports(_)
        | Command::Scissors(_)
        | Command::BlendConstant(_)
        | Command::StencilRef(_)
        | Command::Draw { .. }
        | Command::DrawIndexed { .. }
        | Command::Dispatch { .. }
        | Command::Topology(_) => Step::Plain(command.clone()),
        Command::Targets { color, depth } => {
            let color = core::array::from_fn(|i| color.get(i)?.as_ref().map(plane));
            Step::Targets(Box::new(Targets { color, depth: depth.as_ref().map(plane) }))
        }
        Command::ClearColor { target, color, areas } => Step::Clear { plane: plane(target), texel: Texel::color(target.format, *color), areas: areas.clone() },
        Command::ClearDepth { target, depth, stencil, areas } => Step::Clear { plane: plane(target), texel: Texel::depth(target.format, *depth, *stencil), areas: areas.clone() },
        Command::Indirect { layout, args, stride, most, counter } => {
            let counter = counter.as_ref().map(|c| pointer(c).cast_const().cast());
            Step::Indirect(Indirect { layout: layout.clone(), args: pointer(args), stride: *stride as usize, most: *most, counter })
        }
        Command::FillBuffer { to, value } => Step::Fill { to: grid::plain(to), texel: Texel::word(*value), ranges: [[0, to.size as usize]].into() },
        Command::ClearStorage { view, value, areas } => return Ok(clear_storage(view, *value, areas)),
        Command::CopyBuffer { from, to } => Step::CopyBytes { from: grid::plain(from), to: grid::plain(to), size: from.size.min(to.size) as usize },
        Command::CopyTexture { from, area, to, at } => Step::Copy(Box::new(Copy::texture(from, area, to, *at))),
        Command::Upload { from, row, slice, to, area } => Step::Copy(Box::new(Copy::upload(from, *row, *slice, to, area))),
        Command::Download { from, area, to, row, slice } => Step::Copy(Box::new(Copy::download(from, area, to, *row, *slice))),
        Command::Resolve { from, to, format } => Step::Resolve(Box::new(Resolve::new(from, to, *format))),
        Command::ResolveArea { from, area, to, at, format, how } => Step::Resolve(Box::new(Resolve::area(from, area, to, *at, *format, *how))),
        Command::QueryBegin { kind, to } => Step::Begin { kind: *kind, to: pointer(to).cast() },
        Command::QueryEnd { kind, to } => Step::End { kind: *kind, to: pointer(to).cast() },
        Command::Predicate { from, equal_zero } => Step::Predicate(from.as_ref().map(|b| (pointer(b).cast_const().cast(), *equal_zero))),
    }))
}

/// A clear of what a view that shaders write shows. A null view shows nothing.
fn clear_storage(view: &ViewDesc, value: ClearValue, areas: &[[i32; 4]]) -> Option<Step> {
    match view {
        ViewDesc::Null(_) => None,
        ViewDesc::Buffer { buffer, stride, format, .. } => {
            let (texel, step) = match (format, value) {
                // Every word becomes the first number.
                (Format::Unknown, ClearValue::Bits([word, ..])) => (Texel::word(word), if *stride == 0 { 4 } else { *stride as usize }),
                (Format::Unknown, ClearValue::Float(_)) => return None,
                _ => (Texel::stored(*format, value), opos_texture::bytes(*format) as usize),
            };
            let all = [[0, buffer.size as usize / step * step]];
            let ranges = if areas.is_empty() { all.into() } else { areas.iter().map(|a| [a[0], a[2]].map(|x| x as usize * step)).collect() };
            Some(Step::Fill { to: grid::plain(buffer), texel, ranges })
        }
        ViewDesc::Texture { texture, format, mip, layer, layers, .. } => {
            let part = Part { texture: texture.clone(), mip: *mip, layer: *layer, plane: 0 };
            let plane = plane(&Attachment { part, format: *format, layers: *layers });
            Some(Step::Clear { plane, texel: Texel::stored(*format, value), areas: areas.to_vec() })
        }
    }
}

/// What is set while a list runs.
struct State<'a> {
    crew: &'a dyn Crew,
    watch: &'a Watch,
    graphics: Option<&'a Graphics>,
    topology: Topology,
    compute: Option<&'a Compute>,
    /// Of graphics and of compute.
    root: [Root; 2],
    vertices: [Option<Stream>; 32],
    /// Whether they are of 32 bits.
    indices: Option<(Stream, bool)>,
    viewports: &'a [Viewport],
    scissors: &'a [[i32; 4]],
    blend: [f32; 4],
    stencil: u8,
    targets: Option<&'a Targets>,
    /// Everything counted since the list began.
    counts: Counts,
    /// Queries begun, and what was counted until then.
    queries: Vec<(QueryKind, *mut u64, Counts)>,
    /// Conditional steps are left out.
    skip: bool,
}

/// Numbers one after another in an indirect command's memory.
struct Words(*const u32);

impl Words {
    /// # Safety
    /// The next `N` words are there.
    unsafe fn next<const N: usize>(&mut self) -> [u32; N] {
        // SAFETY: the caller's promise.
        unsafe {
            let words = self.0.cast::<[u32; N]>().read_unaligned();
            self.0 = self.0.add(N);
            words
        }
    }
}

fn stream(address: u64, size: u32, stride: u32) -> Option<Stream> {
    (size != 0).then_some(Stream { base: address as *const u8, size, stride })
}

fn indices(address: u64, size: u32, wide: bool) -> Option<(Stream, bool)> {
    Some((stream(address, size, if wide { 4 } else { 2 })?, wide))
}

impl<'a> State<'a> {
    fn new(crew: &'a dyn Crew, watch: &'a Watch) -> State<'a> {
        let root = Root { words: [0; ROOT_WORDS], views: core::ptr::null(), samplers: core::ptr::null() };
        State {
            crew,
            watch,
            graphics: None,
            topology: Topology::Triangles,
            compute: None,
            root: [root.clone(), root],
            vertices: [None; 32],
            indices: None,
            viewports: &[],
            scissors: &[],
            blend: [1.0; 4],
            stencil: 0,
            targets: None,
            counts: Counts::default(),
            queries: Vec::new(),
            skip: false,
        }
    }

    /// # Safety
    /// As for [`List::run`].
    unsafe fn step(&mut self, step: &'a Step) -> Result<(), Error> {
        if self.skip && step.conditional() {
            return Ok(());
        }
        let crew = self.crew;
        // SAFETY: the caller's promise; the layer checked that the parts and
        // buffers lie in their memory.
        unsafe {
            match step {
                Step::Plain(command) => self.plain(command)?,
                Step::Targets(targets) => self.targets = Some(targets),
                Step::Clear { plane, texel, areas } => grid::clear(crew, plane, texel, areas),
                Step::Fill { to, texel, ranges } => grid::fill(crew, *to, texel, ranges),
                Step::CopyBytes { from, to, size } => grid::copy(crew, *from, *to, *size),
                Step::Copy(copy) => copy.run(crew),
                Step::Resolve(resolve) => resolve.run(crew),
                Step::Indirect(indirect) => self.indirect(indirect)?,
                Step::Begin { kind, to } => self.queries.push((*kind, *to, self.counts)),
                Step::End { kind, to } => self.end(*kind, *to)?,
                Step::Predicate(None) => self.skip = false,
                Step::Predicate(Some((from, equal_zero))) => self.skip = (from.read() == 0) == *equal_zero,
            }
        }
        Ok(())
    }

    /// # Safety
    /// As for [`List::run`].
    unsafe fn plain(&mut self, command: &'a Command) -> Result<(), Error> {
        match *command {
            Command::Pipeline(ref p) => self.pipeline(p),
            Command::Heaps { views, samplers } => {
                for root in &mut self.root {
                    (root.views, root.samplers) = (views as *const u8, samplers as *const u8);
                }
            }
            Command::Root { compute, first, count, ref words } => self.words(compute, first, &words[..usize::from(count)]),
            Command::Vertices { slot, address, size, stride } => self.vertices[slot as usize] = stream(address, size, stride),
            Command::Indices { address, size, wide } => self.indices = indices(address, size, wide),
            Command::Viewports(ref list) => self.viewports = list,
            Command::Scissors(ref list) => self.scissors = list,
            Command::BlendConstant(color) => self.blend = color,
            Command::StencilRef(value) => self.stencil = value,
            Command::Topology(topology) => self.topology = topology,
            // SAFETY: the caller's promise.
            Command::Draw { vertices, instances, first, first_instance } => unsafe { self.draw(false, [vertices, instances, first, 0, first_instance]) },
            // SAFETY: as above.
            Command::DrawIndexed { indices, instances, first, base, first_instance } => unsafe { self.draw(true, [indices, instances, first, base as u32, first_instance]) },
            // SAFETY: as above.
            Command::Dispatch { groups } => unsafe { self.dispatch(groups)? },
            _ => unreachable!("a command that names memory was not translated"),
        }
        Ok(())
    }

    fn pipeline(&mut self, p: &'a Arc<dyn Pipeline>) {
        if let Some(graphics) = p.any().downcast_ref::<Graphics>() {
            (self.graphics, self.topology) = (Some(graphics), graphics.desc.topology);
        } else {
            self.compute = p.any().downcast_ref();
        }
    }

    fn words(&mut self, compute: bool, first: u8, words: &[u32]) {
        self.root[usize::from(compute)].words[usize::from(first)..][..words.len()].copy_from_slice(words);
    }

    /// `n`: vertices (indices), instances, the first of them, what is added to
    /// an index, the first instance.
    ///
    /// # Safety
    /// As for [`List::run`].
    unsafe fn draw(&mut self, indexed: bool, n: [u32; 5]) {
        let Some(graphics) = self.graphics else { return };
        let desc = &graphics.desc;
        // A target the pipeline does not know is not its business.
        let color = |i: usize| self.targets?.color[i].filter(|_| desc.targets.get(i).is_some_and(|t| t.format != Format::Unknown));
        let depth = self.targets.and_then(|t| t.depth).filter(|_| desc.depth_format != Format::Unknown);
        let root = &self.root[0];
        let watched = |program| Watched { program, watch: self.watch };
        let (vertex, pixel) = (watched(&*graphics.vertex), graphics.pixel.as_deref().map(watched));
        let drawing = Drawing {
            state: desc,
            topology: self.topology,
            vertex: &vertex,
            pixel: pixel.as_ref().map(|p| p as &dyn Program),
            color: core::array::from_fn(color),
            depth,
            viewports: self.viewports,
            scissors: self.scissors,
            blend: self.blend,
            stencil: self.stencil,
            streams: self.vertices,
            // Without indices every one reads as 0.
            indices: indexed.then(|| self.indices.unwrap_or((Stream { base: core::ptr::dangling(), size: 0, stride: 4 }, true))),
            first: n[2],
            count: n[0],
            base: n[3] as i32,
            first_instance: n[4],
            instances: n[1],
            root: &root.words,
            views: root.views,
            samplers: root.samplers,
            help: &HELP,
            stop: &self.watch.stop,
        };
        // SAFETY: the caller's promise.
        let counts = self.watch.shade(|| unsafe { opos_raster::draw(&drawing, self.crew) });
        self.counts.samples = self.counts.samples.wrapping_add(counts.samples);
        for (sum, n) in self.counts.statistics.iter_mut().zip(counts.statistics) {
            *sum = sum.wrapping_add(n);
        }
    }

    /// # Safety
    /// As for [`List::run`].
    unsafe fn dispatch(&mut self, groups: [u32; 3]) -> Result<(), Error> {
        let Some(compute) = self.compute else { return Ok(()) };
        if groups.iter().any(|&n| n > MOST_GROUPS) {
            return Ok(());
        }
        // SAFETY: the caller's promise.
        self.watch.shade(|| unsafe { compute.dispatch(groups, &self.root[1], self.crew, self.watch) })?;
        let threads = groups.iter().fold(compute.threads(), |all, &n| all.wrapping_mul(n.into()));
        let runs = &mut self.counts.statistics[COMPUTE_RUNS];
        *runs = runs.wrapping_add(threads);
        Ok(())
    }

    /// # Safety
    /// As for [`List::run`].
    unsafe fn indirect(&mut self, of: &Indirect) -> Result<(), Error> {
        // SAFETY: the layer checked that the words of `most` commands are
        // there, and the counter's.
        unsafe {
            let count = of.counter.map_or(of.most, |c| c.read().min(of.most));
            for i in 0..count as usize {
                if self.watch.stopped() {
                    break;
                }
                let mut from = Words(of.args.add(i * of.stride).cast());
                for arg in &*of.layout {
                    self.argument(arg, &mut from)?;
                }
            }
        }
        Ok(())
    }

    /// One part of an indirect command, in Direct3D 12's form.
    ///
    /// # Safety
    /// As for [`List::run`]; its words are there.
    unsafe fn argument(&mut self, arg: &IndirectArg, from: &mut Words) -> Result<(), Error> {
        const R32_UINT: u32 = Format::R32Uint as u32;
        let address = |low: u32, high: u32| u64::from(low) | u64::from(high) << 32;
        // SAFETY: the caller's promise.
        unsafe {
            match *arg {
                IndirectArg::Draw => {
                    let [vertices, instances, first, first_instance] = from.next();
                    self.draw(false, [vertices, instances, first, 0, first_instance]);
                }
                IndirectArg::DrawIndexed => {
                    let n = from.next();
                    self.draw(true, n);
                }
                IndirectArg::Dispatch => {
                    let groups = from.next();
                    self.dispatch(groups)?;
                }
                IndirectArg::Root { compute, first, count } => {
                    for word in first..first + count {
                        let words: [u32; 1] = from.next();
                        self.words(compute, word, &words);
                    }
                }
                IndirectArg::Vertices { slot } => {
                    let [low, high, size, stride] = from.next();
                    self.vertices[usize::from(slot)] = stream(address(low, high), size, stride);
                }
                IndirectArg::Indices => {
                    let [low, high, size, format] = from.next();
                    self.indices = indices(address(low, high), size, format == R32_UINT);
                }
            }
        }
        Ok(())
    }

    /// Writes a query's result.
    ///
    /// # Safety
    /// As for [`List::run`]; `to` has room for it.
    unsafe fn end(&mut self, kind: QueryKind, to: *mut u64) -> Result<(), Error> {
        if kind == QueryKind::Time {
            // SAFETY: the caller's promise.
            unsafe { to.write(sys::now()) };
            return Ok(());
        }
        let begun = self.queries.iter().position(|q| (q.0, q.1) == (kind, to)).ok_or(Error::Invalid("a query that was not begun"))?;
        let (_, _, before) = self.queries.swap_remove(begun);
        let samples = self.counts.samples.wrapping_sub(before.samples);
        // SAFETY: the caller's promise.
        unsafe {
            match kind {
                QueryKind::Samples => to.write(samples),
                QueryKind::AnySample => to.write(u64::from(samples != 0)),
                _ => {
                    for (i, (now, before)) in self.counts.statistics.into_iter().zip(before.statistics).enumerate() {
                        to.add(i).write(now.wrapping_sub(before));
                    }
                }
            }
        }
        Ok(())
    }
}
