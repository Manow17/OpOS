//! Pipelines: the rules for their descriptions, and what the checks of a
//! list need to know of them later.

use crate::base::Core;
use crate::desc::{known, need, samples};
use crate::format::Kind;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::backend::{Backend, Codes};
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
    /// What the form itself demands (words of the root that are there, sizes
    /// of groups) is `opos_shader::check`'s.
    fn add(&mut self, core: &Core, shader: &Shader, stage: Stage) -> Result<(), Error> {
        need(shader.stage == stage, "a shader of another stage")?;
        opos_shader::check(shader)?;
        opos_shader::plain(shader)?;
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
                        let address = Address { word: *word, written: !matches!(i.op, Op::Load { .. }) };
                        if !self.addresses.contains(&address) {
                            self.addresses.push(address);
                        }
                        continue;
                    }
                    Place::Shared | Place::Scratch => continue,
                },
                Op::Sample { view, sampler, .. } | Op::Gather { view, sampler, .. } | Op::LodOf { view, sampler, .. } => (Some(view), Some(sampler)),
                Op::Fetch { view, .. } | Op::Write { view, .. } | Op::AtomicTexel { view, .. } | Op::Counter { view, .. } | Op::Size { view, .. } => (Some(view), None),
                _ => continue,
            };
            for (bound, slots) in [(view, &mut self.views), (sampler, &mut self.samplers)] {
                let Some(b) = bound else { continue };
                match slots.iter_mut().find(|s| s.table == b.table) {
                    Some(s) => s.index = s.index.max(index(b)),
                    None => slots.push(Slot { table: b.table, index: index(b) }),
                }
            }
        }
        Ok(())
    }
}

/// The back end's pipeline: each shader compiled, then put together.
pub fn made(back: &dyn Backend, d: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error> {
    let code = |s: &Option<Arc<Shader>>| s.as_ref().map(|s| back.code(s)).transpose();
    let vertex = back.code(&d.vertex)?;
    let middle = d.middle.clone().unwrap_or_default();
    let hull = middle.hull.map(|[point, patch]| Ok::<_, Error>([back.code(&point)?, back.code(&patch)?])).transpose()?;
    let (domain, geometry, pixel) = (code(&middle.domain)?, code(&middle.geometry)?, code(&d.pixel)?);
    let hull = hull.as_ref().map(|[point, patch]| [point, patch]);
    back.graphics(d, &Codes { vertex: &vertex, hull, domain: domain.as_ref(), geometry: geometry.as_ref(), pixel: pixel.as_ref() })
}

/// Topologies that need no stage between the vertices and the rasterizer.
pub fn simple(t: Topology) -> bool {
    use Topology::*;
    matches!(t, Points | Lines | LineStrip | Triangles | TriangleStrip | TriangleFan)
}

pub fn graphics(core: &Core, d: &GraphicsDesc) -> Result<PipelineFacts, Error> {
    // Pieces 10 and 11 write the rules for these.
    if d.middle.is_some() || !simple(d.topology) {
        return Err(Error::Unsupported);
    }
    let mut reach = Reach::default();
    reach.add(core, &d.vertex, Stage::Vertex)?;
    if let Some(pixel) = &d.pixel {
        reach.add(core, pixel, Stage::Pixel)?;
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
    reach.add(core, &d.shader, Stage::Compute)?;
    Ok(PipelineFacts { reach, drawn: None })
}
