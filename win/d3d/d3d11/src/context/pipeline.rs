//! Which pipeline a draw or a dispatch takes, from the shaders, the state
//! objects and the targets.

use super::bind::DRAWING;
use super::recorder::{Kept, Recorder};
use super::state::{State, part};
use crate::resource::Resource;
use crate::state::blend::TargetBlend;
use crate::view::{DepthView, Look, RenderView};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_abi::common::*;
use opos_d3d_common::Ready;
use opos_gputypes::shader::{Shader as Form, Stage};
use opos_gputypes::*;

/// Whatever chooses one.
const CHOICE: u64 = part::each(part::SHADER) | part::LAYOUT | part::TOPOLOGY | part::RASTER | part::BLEND | part::DEPTH | part::TARGETS;

/// A pipeline that is set.
#[derive(Clone)]
pub struct Drawn {
    pub ready: [Option<Arc<Ready>>; 5],
    /// How many targets it knows.
    pub targets: usize,
    /// How it uses depth.
    pub depth: Option<Use>,
    /// Slots of vertices it reads, a bit each.
    pub slots: u32,
}

const KEEP: StencilFace = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
/// What counts while no state is set.
const DEPTH: Depth = Depth { test: Some(Compare::Less), write: true, stencil: false, read_mask: 255, write_mask: 255, front: KEEP, back: KEEP };
const RASTER: Raster = Raster { wire: false, cull: Cull::Back, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true };
const BLEND: TargetBlend = TargetBlend { blend: None, logic: None, mask: 15 };

fn topology(number: u32) -> Option<Topology> {
    use Topology::*;
    Some(match number {
        D3D_PRIMITIVE_TOPOLOGY_POINTLIST => Points,
        D3D_PRIMITIVE_TOPOLOGY_LINELIST => Lines,
        D3D_PRIMITIVE_TOPOLOGY_LINESTRIP => LineStrip,
        D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST => Triangles,
        D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP => TriangleStrip,
        D3D_PRIMITIVE_TOPOLOGY_LINELIST_ADJ => LinesAdjacent,
        D3D_PRIMITIVE_TOPOLOGY_LINESTRIP_ADJ => LineStripAdjacent,
        D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST_ADJ => TrianglesAdjacent,
        D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP_ADJ => TriangleStripAdjacent,
        D3D_PRIMITIVE_TOPOLOGY_1_CONTROL_POINT_PATCHLIST..=D3D_PRIMITIVE_TOPOLOGY_32_CONTROL_POINT_PATCHLIST => Patches((number - D3D_PRIMITIVE_TOPOLOGY_1_CONTROL_POINT_PATCHLIST + 1) as u8),
        _ => return None,
    })
}

fn samples(resource: &Resource) -> u32 {
    if let Resource::Texture(t) = resource { t.desc.samples } else { 1 }
}

/// Numbers without a sign, and those with one.
pub fn whole(format: Format) -> [bool; 2] {
    use Format::*;
    [matches!(format, Rgba32Uint | Rgb32Uint | Rgba16Uint | Rg32Uint | Rgb10a2Uint | Rgba8Uint | Rg16Uint | R32Uint | Rg8Uint | R16Uint | R8Uint), matches!(format, Rgba32Sint | Rgb32Sint | Rgba16Sint | Rg32Sint | Rgba8Sint | Rg16Sint | R32Sint | Rg8Sint | R16Sint | R8Sint)]
}

fn target(view: Option<&Held<RenderView>>, blend: &TargetBlend) -> Target {
    match view.map(|v| v.look) {
        Some(Look::Texture { format, .. }) => {
            let [unsigned, signed] = whole(format);
            Target { format, blend: blend.blend.filter(|_| !unsigned && !signed), logic: blend.logic.filter(|_| unsigned), mask: blend.mask }
        }
        // Nothing, or a buffer, which the layer does not draw into.
        _ => Target { format: Format::Unknown, blend: None, logic: None, mask: blend.mask },
    }
}

/// Whether a second colour of the shader is blended with.
fn dual(target: &Target) -> bool {
    use Factor::*;
    target.blend.is_some_and(|b| [b.src, b.dst, b.src_alpha, b.dst_alpha].iter().any(|f| matches!(f, Src1 | InvSrc1 | Src1Alpha | InvSrc1Alpha)))
}

/// The state's depth as far as the view has it.
fn depth(state: &State, view: Option<&Held<DepthView>>) -> (Depth, Format) {
    let off = Depth { test: None, write: false, ..DEPTH };
    let Some((view, Look::Texture { format, .. })) = view.map(|v| (v, v.look)) else { return (off, Format::Unknown) };
    let mut depth = state.depth.as_ref().map_or(DEPTH, |d| d.depth);
    let fixed = view.reads_only();
    depth.write &= fixed & 1 == 0;
    depth.stencil &= matches!(format, Format::D24UnormS8 | Format::D32FloatS8);
    if fixed & 2 != 0 {
        depth.write_mask = 0;
    }
    (depth, format)
}

/// How a draw uses a depth texture.
fn depth_use(d: &Depth) -> Option<Use> {
    let changes = |f: &StencilFace| [f.fail, f.depth_fail, f.pass].iter().any(|&op| op != StencilOp::Keep);
    if d.write || d.stencil && d.write_mask != 0 && [&d.front, &d.back].into_iter().any(changes) {
        Some(Use::DepthWrite)
    } else {
        (d.test.is_some() || d.stencil).then_some(Use::DepthRead)
    }
}

/// The layout's elements, and nothing (which is 0) for inputs it lacks.
fn elements(state: &State, vertex: &Form) -> Vec<Element> {
    let mut all = state.layout.as_ref().map_or_else(Vec::new, |l| l.elements.clone());
    let slots = state.layout.as_ref().map_or(0, |l| l.slots);
    let free = (0..32).rev().find(|slot| slots >> slot & 1 == 0);
    for (input, _) in vertex.inputs.iter().enumerate().filter(|(_, i)| i.system.is_none() && i.mask != 0) {
        if let Some(slot) = free.filter(|_| all.iter().all(|e| e.input != input as u32)) {
            all.push(Element { slot, format: Format::Rgba32Uint, offset: 0, instances: 0, input: input as u32 });
        }
    }
    all
}

impl Recorder {
    /// Sets the pipeline of a draw, if it is another one. None: such a draw
    /// is none.
    pub fn graphics(&mut self, state: &State, changed: u64) -> Option<Drawn> {
        if changed & CHOICE == 0 {
            return self.set.drawn.clone();
        }
        self.set.drawn = None;
        let gpu = self.device.gpu.clone();
        let mut ready: [Option<Arc<Ready>>; 5] = Default::default();
        for (ready, stage) in ready.iter_mut().zip(DRAWING) {
            if let Some(shader) = &state.stage(stage).shader {
                *ready = Some(shader.code.wait().ok()?);
            }
        }
        let form = |at: usize| ready[at].as_ref().map(|r| &r.shader);
        let (vertex, pixel) = (form(0)?, form(4));
        if ready[1..4].iter().any(Option::is_some) {
            return None; // tessellation, geometry shaders and stream output: pieces 10 and 11
        }
        let joined = gpu.shaders.link_out(vertex, pixel, None, None);

        let (depth, depth_format) = depth(state, state.target_depth.as_ref());
        let blends = |at: usize| state.blend.as_ref().map_or(&BLEND, |b| &b.targets[at]);
        let count = state.targets.iter().last().map_or(0, |(at, _)| at as usize + 1);
        let mut targets: Vec<_> = (0..count).map(|at| target(state.targets.get(at as u32), blends(at))).collect();
        if targets.first().is_some_and(dual) {
            targets.truncate(1);
            if joined.to.as_ref().and_then(|p| p.outputs.get(1)).is_none_or(|o| o.mask == 0) {
                targets[0].blend = None;
            }
        }
        for t in targets.iter_mut().skip(1).filter(|t| dual(t)) {
            t.blend = None;
        }
        let forced = state.raster.as_ref().map_or(0, |r| r.desc.ForcedSampleCount).max(1);
        let views = state.targets.iter().map(|(_, v)| &v.resource).chain(state.target_depth.iter().map(|v| &v.resource));
        let topology = topology(state.topology)?;
        let desc = GraphicsDesc {
            elements: elements(state, &joined.from),
            vertex: joined.from,
            middle: None,
            pixel: joined.to,
            topology,
            // As in Windows, in lists too.
            strip_cut: true,
            raster: state.raster.as_ref().map_or(RASTER, |r| r.raster),
            depth,
            depth_format,
            targets,
            alpha_to_coverage: state.blend.as_ref().is_some_and(|b| b.alpha_to_coverage),
            samples: views.map(samples).next().unwrap_or(forced),
            sample_mask: state.mask,
        };
        let pipeline = gpu.pipelines.get(&gpu.device, &desc).ok()?;
        for ready in ready.iter().flatten() {
            self.keep(Kept::Shader(ready.clone()));
        }
        self.keep(Kept::Pipeline(pipeline.clone()));
        self.push(Command::Pipeline(pipeline));
        let slots = desc.elements.iter().fold(0, |all, e| all | 1 << e.slot);
        self.set.drawn = Some(Drawn { ready, targets: desc.targets.len(), depth: depth_use(&desc.depth), slots });
        self.set.drawn.clone()
    }

    /// The same for a dispatch.
    pub fn compute(&mut self, state: &State, changed: u64) -> Option<Arc<Ready>> {
        if changed & part::of(Stage::Compute, part::SHADER) == 0 {
            return self.set.computes.clone();
        }
        self.set.computes = None;
        let gpu = self.device.gpu.clone();
        let ready = state.stage(Stage::Compute).shader.as_ref()?.code.wait().ok()?;
        let pipeline = gpu.pipelines.compute(&gpu.device, &ready.shader).ok()?;
        self.keep(Kept::Shader(ready.clone()));
        self.keep(Kept::Pipeline(pipeline.clone()));
        self.push(Command::Pipeline(pipeline));
        self.set.computes = Some(ready.clone());
        Some(ready)
    }
}
