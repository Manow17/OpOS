//! Pipelines: the rules for their descriptions, what the checks of a list
//! need to know of them later, and shaders, each compiled once.

use crate::base::Core;
use crate::desc::{known, need, samples};
use crate::format::Kind;
use crate::sync::Lock;
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::backend::{Code, Codes};
use opos_gputypes::shader::{Bound, Op, Place, Shader, Stage, Sys, Type};
use opos_gputypes::{Blend, ComputeDesc, Depth, Error, Factor, Format, GraphicsDesc, Pipeline, StencilFace, StencilOp, Topology, usage};

/// A place in a heap that a shader reaches: `root[table] + index`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slot {
    pub table: u32,
    /// The furthest index known when the shader was written.
    pub index: u32,
}

/// Two root words that are an address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Address {
    pub word: u32,
    /// A shader writes there.
    pub written: bool,
}

/// What a pipeline's shaders reach through the root.
#[derive(Default, Debug)]
pub struct Reach {
    pub views: Vec<Slot>,
    pub samplers: Vec<Slot>,
    pub addresses: Vec<Address>,
}

/// What `Draw` needs to know.
#[derive(Debug)]
pub struct Drawn {
    pub targets: Vec<Format>,
    pub depth: Format,
    pub depth_reads: bool,
    pub depth_writes: bool,
    pub samples: u32,
    /// Slots of vertices it reads.
    pub slots: Vec<u32>,
    pub topology: Topology,
}

/// None: a compute pipeline.
#[derive(Debug)]
pub struct PipelineFacts {
    pub reach: Reach,
    pub drawn: Option<Drawn>,
}

/// The layer's own pipeline around the back end's.
pub struct Made {
    pub core: Arc<Core>,
    pub back: Arc<dyn Pipeline>,
    pub facts: Arc<PipelineFacts>,
}

impl Pipeline for Made {
    fn any(&self) -> &dyn core::any::Any {
        self
    }
}

impl Reach {
    /// What a shader reaches, if it is a good one. What the form itself
    /// demands (words of the root that are there, sizes of groups) is
    /// `opos_shader::check`'s.
    fn of(core: &Core, shader: &Shader) -> Result<Reach, Error> {
        let mut reach = Reach::default();
        opos_shader::check(shader)?;
        if !core.back.info().doubles && shader.values.iter().chain(&shader.vars).any(|&t| t == Type::F64) {
            return Err(Error::Unsupported);
        }
        let instructions = || shader.blocks.iter().flatten();
        let mut constants = vec![0; shader.values.len()];
        for i in instructions() {
            if let (Op::Const(_, bits), Some(c)) = (&i.op, constants.get_mut(i.first.0 as usize)) {
                *c = *bits as u32;
            }
        }
        let index = |b: &Bound| constants.get(b.index.0 as usize).copied().unwrap_or(0);
        for i in instructions() {
            let (view, sampler) = match &i.op {
                Op::Load { from: p, .. } | Op::Store { to: p, .. } | Op::Atomic { on: p, .. } => match p {
                    Place::View(b) => (Some(b), None),
                    Place::Root(word) => {
                        reach.address(Address { word: *word, written: !matches!(i.op, Op::Load { .. }) });
                        continue;
                    }
                    Place::Shared | Place::Scratch => continue,
                },
                Op::Sample { view, sampler, .. } | Op::Gather { view, sampler, .. } | Op::LodOf { view, sampler, .. } => (Some(view), Some(sampler)),
                Op::Fetch { view, .. } | Op::Write { view, .. } | Op::AtomicTexel { view, .. } | Op::Counter { view, .. } | Op::Size { view, .. } | Op::Samples { view: Some(view) } => (Some(view), None),
                _ => continue,
            };
            for (bound, slots) in [(view, &mut reach.views), (sampler, &mut reach.samplers)] {
                bound.into_iter().for_each(|b| furthest(slots, Slot { table: b.table, index: index(b) }));
            }
        }
        Ok(reach)
    }

    fn address(&mut self, address: Address) {
        if !self.addresses.contains(&address) {
            self.addresses.push(address);
        }
    }

    /// What another shader reaches too.
    fn add(&mut self, other: &Reach) {
        other.views.iter().for_each(|&s| furthest(&mut self.views, s));
        other.samplers.iter().for_each(|&s| furthest(&mut self.samplers, s));
        other.addresses.iter().for_each(|&a| self.address(a));
    }
}

/// Adds a slot, of each table only the furthest.
fn furthest(slots: &mut Vec<Slot>, new: Slot) {
    match slots.iter_mut().find(|s| s.table == new.table) {
        Some(s) => s.index = s.index.max(new.index),
        None => slots.push(new),
    }
}

/// What is known of a shader, however it is used later.
struct Known {
    /// Its own Arc: while this is here, no other shader can lie there.
    shader: Weak<Shader>,
    reach: Lock<Option<Arc<Reach>>>,
    /// Held while it is compiled, so that whoever asks meanwhile waits.
    code: Lock<Option<Arc<dyn Code>>>,
}

/// The shaders a device has seen, by where their Arcs point.
#[derive(Default)]
pub struct Shaders {
    known: Lock<BTreeMap<usize, Arc<Known>>>,
}

/// Fewer shaders than this are not looked through for dropped ones.
const FEW: usize = 64;

impl Shaders {
    fn get(&self, shader: &Arc<Shader>) -> Arc<Known> {
        let mut known = self.known.lock();
        if let Some(k) = known.get(&(Arc::as_ptr(shader) as usize)) {
            return k.clone();
        }
        // Looked through whenever there are twice as many: a power of two.
        let over = if known.len() >= FEW && known.len().is_power_of_two() { gone(&mut known) } else { Vec::new() };
        let new = Arc::new(Known { shader: Arc::downgrade(shader), reach: Lock::default(), code: Lock::default() });
        known.insert(Arc::as_ptr(shader) as usize, new.clone());
        drop(known);
        drop(over); // code is given back without the lock
        new
    }

    /// Lets go of the code of shaders nobody has any more.
    pub fn sweep(&self) {
        let over = gone(&mut self.known.lock());
        drop(over);
    }

    fn reach(&self, core: &Core, shader: &Arc<Shader>, stage: Stage) -> Result<Arc<Reach>, Error> {
        need(shader.stage == stage, "a shader of another stage")?;
        let known = self.get(shader);
        let mut reach = known.reach.lock();
        if let Some(reach) = &*reach {
            return Ok(reach.clone());
        }
        Ok(reach.insert(Arc::new(Reach::of(core, shader)?)).clone())
    }

    /// The back end's code, made by the first who asks.
    pub fn code(&self, core: &Core, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        let known = self.get(shader);
        let mut code = known.code.lock();
        if let Some(code) = &*code {
            return Ok(code.clone());
        }
        Ok(code.insert(core.back.code(shader)?).clone())
    }
}

/// Takes out what is known of shaders that were dropped.
fn gone(known: &mut BTreeMap<usize, Arc<Known>>) -> Vec<Arc<Known>> {
    known.extract_if(.., |_, k| k.shader.strong_count() == 0).map(|(_, k)| k).collect()
}

/// Checks and compiles a shader before a pipeline names it.
pub fn prepare(core: &Core, shader: &Arc<Shader>) -> Result<(), Error> {
    core.shaders.reach(core, shader, shader.stage)?;
    core.shaders.code(core, shader).map(|_| ())
}

/// The back end's pipeline: its shaders' codes put together.
pub fn made(core: &Core, d: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error> {
    let code = |s: &Arc<Shader>| core.shaders.code(core, s);
    let some = |s: &Option<Arc<Shader>>| s.as_ref().map(code).transpose();
    let vertex = code(&d.vertex)?;
    let middle = d.middle.clone().unwrap_or_default();
    let hull = middle.hull.map(|[point, patch]| Ok::<_, Error>([code(&point)?, code(&patch)?])).transpose()?;
    let (domain, geometry, pixel) = (some(&middle.domain)?, some(&middle.geometry)?, some(&d.pixel)?);
    let hull = hull.as_ref().map(|[point, patch]| [point, patch]);
    core.back.graphics(d, &Codes { vertex: &vertex, hull, domain: domain.as_ref(), geometry: geometry.as_ref(), pixel: pixel.as_ref() })
}

/// Topologies that need no stage between the vertices and the rasterizer.
pub fn simple(t: Topology) -> bool {
    use Topology::*;
    matches!(t, Points | Lines | LineStrip | Triangles | TriangleStrip | TriangleFan)
}

/// What a topology is made of. One may stand in for another of its kind.
pub fn kind(t: Topology) -> (u8, u8) {
    use Topology::*;
    match t {
        Points => (1, 0),
        Lines | LineStrip | LinesAdjacent | LineStripAdjacent => (2, 0),
        Triangles | TriangleStrip | TriangleFan | TrianglesAdjacent | TriangleStripAdjacent => (3, 0),
        Patches(points) => (0, points),
    }
}

pub fn graphics(core: &Core, d: &GraphicsDesc) -> Result<PipelineFacts, Error> {
    // Pieces 10 and 11 write the rules for these.
    if d.middle.is_some() || !simple(d.topology) {
        return Err(Error::Unsupported);
    }
    let mut reach = Reach::default();
    reach.add(&*core.shaders.reach(core, &d.vertex, Stage::Vertex)?);
    if let Some(pixel) = &d.pixel {
        reach.add(&*core.shaders.reach(core, pixel, Stage::Pixel)?);
    }
    linked(d)?;
    elements(d)?;
    samples(d.samples)?;
    need(d.raster.bias_clamp.is_finite() && d.raster.bias_slope.is_finite(), "a depth bias that is no number")?;
    need(d.targets.len() <= 8, "more than eight targets")?;
    for t in &d.targets {
        need(t.mask <= 15, "a mask of four channels")?;
        if t.format == Format::Unknown {
            need(t.blend.is_none() && t.logic.is_none(), "blending without a target")?;
            continue;
        }
        let f = known(t.format)?;
        if core.back.format(t.format) & usage::TARGET == 0 {
            return Err(Error::Unsupported);
        }
        if let Some(b) = &t.blend {
            need(t.logic.is_none(), "either blending or a logic operation")?;
            need(!matches!(f.kind, Kind::Uint | Kind::Sint), "whole numbers do not blend")?;
            blend(b, d)?;
        }
        if let Some(logic) = t.logic {
            need(logic <= 15, "one of sixteen logic operations")?;
            need(f.kind == Kind::Uint, "logic operations need whole numbers without a sign")?;
        }
    }
    depth(core, &d.depth, d.depth_format)?;
    let mut slots: Vec<u32> = d.elements.iter().map(|e| e.slot).collect();
    slots.sort_unstable();
    slots.dedup();
    let stencil_writes = d.depth.stencil && d.depth.write_mask != 0 && [d.depth.front, d.depth.back].iter().any(changes);
    let drawn = Drawn {
        targets: d.targets.iter().map(|t| t.format).collect(),
        depth: d.depth_format,
        depth_reads: d.depth.test.is_some() || d.depth.stencil,
        depth_writes: d.depth.write && d.depth.test.is_some() || stencil_writes,
        samples: d.samples,
        slots,
        topology: d.topology,
    };
    Ok(PipelineFacts { reach, drawn: Some(drawn) })
}

fn changes(face: &StencilFace) -> bool {
    [face.fail, face.depth_fail, face.pass].iter().any(|&op| op != StencilOp::Keep)
}

/// What the vertex shader gives is what the pixel shader takes.
fn linked(d: &GraphicsDesc) -> Result<(), Error> {
    let given = &d.vertex.outputs;
    need(given.iter().any(|o| o.system == Some(Sys::Position)), "a vertex shader gives a position")?;
    let Some(pixel) = &d.pixel else { return Ok(()) };
    for (slot, i) in pixel.inputs.iter().enumerate().filter(|(_, i)| i.system.is_none()) {
        let mask = given.get(slot).map_or(0, |o| o.mask);
        need(i.mask & !mask == 0, "a pixel shader reads what no vertex gives")?;
    }
    Ok(())
}

fn elements(d: &GraphicsDesc) -> Result<(), Error> {
    need(d.elements.len() <= 32, "more than 32 elements")?;
    for (i, e) in d.elements.iter().enumerate() {
        let f = known(e.format)?;
        need(f.vertex, "vertices in a format only textures have")?;
        need(e.slot < 32, "one of 32 slots of vertices")?;
        need(e.input < 32, "one of 32 inputs")?;
        need(e.offset < 2048 && e.offset.is_multiple_of(f.bytes.min(4)), "an element at an odd place")?;
        need(d.elements[..i].iter().all(|o| o.input != e.input), "two elements for one input")?;
    }
    for (slot, _) in d.vertex.inputs.iter().enumerate().filter(|(_, i)| i.system.is_none() && i.mask != 0) {
        need(d.elements.iter().any(|e| e.input as usize == slot), "a vertex shader reads what no element gives")?;
    }
    Ok(())
}

fn blend(b: &Blend, d: &GraphicsDesc) -> Result<(), Error> {
    use Factor::*;
    let coloured = |f| matches!(f, Src | InvSrc | Dst | InvDst | Src1 | InvSrc1);
    need(!coloured(b.src_alpha) && !coloured(b.dst_alpha), "alpha blends with alpha")?;
    let second = [b.src, b.dst, b.src_alpha, b.dst_alpha].iter().any(|&f| matches!(f, Src1 | InvSrc1 | Src1Alpha | InvSrc1Alpha));
    if second {
        need(d.targets.len() == 1, "two sources blend into one target")?;
        let gives = d.pixel.as_ref().and_then(|p| p.outputs.get(1)).is_some_and(|o| o.mask != 0);
        need(gives, "blending with a second source the shader does not give")?;
    }
    Ok(())
}

fn depth(core: &Core, d: &Depth, format: Format) -> Result<(), Error> {
    if format == Format::Unknown {
        return need(d.test.is_none() && !d.write && !d.stencil, "a depth test without a format");
    }
    let f = known(format)?;
    need(f.depth, "depth in a format of colour")?;
    need(f.stencil || !d.stencil, "a stencil test in a format without stencil")?;
    need(d.test.is_some() || !d.write, "depth is written by its test")?;
    if core.back.format(format) & usage::DEPTH == 0 {
        return Err(Error::Unsupported);
    }
    Ok(())
}

pub fn compute(core: &Core, d: &ComputeDesc) -> Result<PipelineFacts, Error> {
    let mut reach = Reach::default();
    reach.add(&*core.shaders.reach(core, &d.shader, Stage::Compute)?);
    Ok(PipelineFacts { reach, drawn: None })
}
