//! One draw: the state's fields become the rasterizer's own description. The
//! rasterizer gets plain points, lines and triangles that are shaded already;
//! what a pixel is comes from `pixel`.

use super::Replay;
use super::pixel::{self, COVERAGE, DEPTH, LINEAR, NUMBER, SMOOTH, Shading};
use super::planes::Planes;
use super::state::{self, State};
use super::vertex::{Primitives, Vertices, vertices};
use crate::memory::Memory;
use crate::message::World;
use crate::state::surface::{Kind, Surface, bits};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::{Inst, Interpolate, Io, Op, Place, Shader, Shape, Stage, Sys, SysValue, Value};
use opos_gputypes::{Blend, BlendOp, Compare, Cull, Depth, Error, Factor, Format, GraphicsDesc, Raster, StencilFace, StencilOp, Target, Topology, Viewport};
use opos_raster::{Counts, Drawing, Plane, SAMPLES};
use opos_shader::run::{Call, Lanes, Program};

/// Words of a vertex's header.
const LAYER: usize = 1;
const VIEWPORT: usize = 2;
const WIDTH: usize = 3;
const POSITION: usize = 4;
const DISTANCES: usize = 8;

/// Gives the rasterizer what the vertex shader left.
struct Shaded<'a> {
    vertices: &'a Vertices,
    clip: u32,
    cull: u32,
    /// A point's width, unless each vertex has its own.
    width: Option<f32>,
    /// The highest viewport there is.
    viewports: u32,
    /// Vertices choose their layer.
    layers: bool,
}

impl Shaded<'_> {
    /// A vertex's outputs, four a slot. `n` counts the primitives' corners.
    fn vertex(&self, n: u32) -> Result<[u32; 44], Error> {
        let v = self.vertices;
        let (number, corner) = (n as usize / v.sides, n as usize % v.sides);
        let p = &v.primitives[number];
        // How much of the first, second and third corner each is.
        let parts: [f32; 3] = match (p.half, corner) {
            (false, _) => core::array::from_fn(|k| if k == corner { 1.0 } else { 0.0 }),
            (true, 0) => [1.0, 0.0, 0.0],
            (true, 1) => [0.0, 0.0, 1.0],
            _ => [1.0, -1.0, 1.0],
        };
        let own = |word: usize| -> Result<u32, Error> {
            if let Some(k) = parts.iter().position(|part| *part == 1.0).filter(|_| parts[1] >= 0.0) {
                return v.word(p.vertices[k], word);
            }
            let mut sum = 0.0;
            for (k, part) in parts.iter().enumerate() {
                sum += part * f32::from_bits(v.word(p.vertices[k], word)?);
            }
            Ok(sum.to_bits())
        };
        let mut out = [0; 44];
        for c in 0..4 {
            out[c] = own(POSITION + c)?;
        }
        for d in 0..8 {
            if (self.clip | self.cull) >> d & 1 == 1 {
                let distance = own(DISTANCES + d)?;
                out[4 + d] = distance;
                out[12 + d] = distance;
            }
        }
        out[20] = match self.width {
            Some(width) => width.to_bits(),
            None => v.word(p.flat, WIDTH)?,
        };
        out[24] = if self.layers { v.word(p.flat, LAYER)? } else { 0 };
        out[28] = v.word(p.flat, VIEWPORT)?;
        if out[28] > self.viewports {
            out[28] = 0;
        }
        for c in 0..2 {
            out[SMOOTH * 4 + c] = parts[1 + c].to_bits();
            out[LINEAR * 4 + c] = parts[1 + c].to_bits();
        }
        out[NUMBER * 4] = number as u32;
        Ok(out)
    }
}

/// The vertices as the rasterizer asks for them; errors were found before.
impl Program for Shaded<'_> {
    unsafe fn run(&self, call: &mut Call) {
        // SAFETY: the rasterizer's buffers have what the description names.
        let numbers: Lanes = unsafe { *call.system.add(SysValue::VertexId as usize) };
        for lane in (0..8).filter(|l| call.live >> l & 1 == 1) {
            let out = self.vertex(numbers[lane]).unwrap_or([0; 44]);
            for (n, word) in out.into_iter().enumerate() {
                // SAFETY: as above.
                unsafe { (*call.outputs.add(n))[lane] = word };
            }
        }
    }
}

fn shader(stage: Stage, inputs: Vec<Io>, outputs: Vec<Io>, does: Vec<Op>) -> Shader {
    let does = does.into_iter().map(|op| Inst { first: Value(0), count: 1, op }).collect();
    Shader { stage, values: vec![], vars: vec![], blocks: vec![does], inputs, outputs, group: [1; 3], shared: 0, scratch: 0, early: false, per_sample: false, shape: Shape::None }
}

const NONE: Io = Io { mask: 0, kind: Interpolate::Flat, system: None };

fn vertex_shader(clip: u32, cull: u32) -> Shader {
    let own = |mask: u32, system: Sys| Io { mask: mask as u8 & 15, kind: Interpolate::Flat, system: Some(system) };
    let weights = Io { mask: 3, ..NONE };
    let outputs = vec![
        own(15, Sys::Position),
        own(clip, Sys::ClipDistance),
        own(clip >> 4, Sys::ClipDistance),
        own(cull, Sys::CullDistance),
        own(cull >> 4, Sys::CullDistance),
        own(1, Sys::PointSize),
        own(1, Sys::Layer),
        own(1, Sys::ViewportIndex),
        weights,
        weights,
        Io { mask: 1, ..NONE },
    ];
    shader(Stage::Vertex, vec![], outputs, vec![])
}

/// What the rasterizer has to know of the pixel shader.
fn pixel_shader(p: &Shading, extra: u32, early: bool, dual: bool) -> Shader {
    let mut inputs = vec![NONE; 11];
    inputs[SMOOTH] = Io { mask: 3, kind: Interpolate::Smooth, system: None };
    inputs[LINEAR] = Io { mask: 3, kind: Interpolate::Linear, system: None };
    inputs[NUMBER] = Io { mask: 1, ..NONE };
    let mut outputs = vec![NONE; 10];
    p.targets.iter().for_each(|(n, _)| outputs[*n].mask = 15);
    if dual {
        outputs[1].mask = 15;
    }
    outputs[DEPTH].mask = u8::from(pixel::gives_depth(extra));
    outputs[COVERAGE].mask = u8::from(pixel::covers(extra));
    use SysValue::*;
    let mut does: Vec<Op> = [PositionX, PositionY, PositionZ, PositionW, FrontFace, SampleIndex, Coverage].map(Op::System).into();
    if pixel::kills(extra) {
        does.push(Op::Discard(Value(0)));
    }
    if p.effects {
        does.push(Op::Store { to: Place::Root(0), at: Value(0), values: [Value(0); 4], count: 1 });
    }
    Shader { early, per_sample: pixel::per_sample(extra), ..shader(Stage::Pixel, inputs, outputs, does) }
}

fn compare(code: u32) -> Compare {
    use Compare::*;
    [Always, Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual][code as usize & 7]
}

fn stencil_op(code: u32) -> StencilOp {
    use StencilOp::*;
    [Keep, Zero, Replace, IncClamp, DecClamp, IncWrap, DecWrap, Invert][code as usize & 7]
}

/// The tests, and the stencil's reference.
fn depth_state(s: &State) -> Result<(Depth, u8), Error> {
    let [_, w, masks, refs] = s.get(state::WM_DEPTH_STENCIL)?;
    let face = |high: u32, test: u32| StencilFace {
        fail: stencil_op(bits(w, high, high - 2)),
        depth_fail: stencil_op(bits(w, high - 3, high - 5)),
        pass: stencil_op(bits(w, high - 6, high - 8)),
        test: compare(bits(w, test, test - 2)),
    };
    let front = face(31, 10);
    let two = bits(w, 4, 4) == 1;
    let stencil = bits(w, 3, 3) == 1;
    if stencil && two && (masks >> 16 != masks & 0xffff || bits(refs, 15, 8) != bits(refs, 7, 0)) {
        return Err(Error::Unsupported); // masks for each side
    }
    let write = bits(w, 0, 0) == 1;
    let test = if bits(w, 1, 1) == 1 { Some(compare(bits(w, 7, 5))) } else { write.then_some(Compare::Always) };
    let depth = Depth {
        test,
        write,
        stencil,
        read_mask: (masks >> 24) as u8,
        write_mask: if bits(w, 2, 2) == 1 { (masks >> 16) as u8 } else { 0 },
        front,
        back: if two { face(19, 22) } else { front },
    };
    Ok((depth, bits(refs, 15, 8) as u8))
}

fn factor(code: u32) -> Result<Factor, Error> {
    use Factor::*;
    Ok(match code {
        0x01 => One,
        0x02 => Src,
        0x03 => SrcAlpha,
        0x04 => DstAlpha,
        0x05 => Dst,
        0x06 => SrcAlphaSat,
        0x07 => Constant,
        // The layer has the constant's colour alone; in the alpha channel
        // the two are one.
        0x09 => Src1,
        0x0a => Src1Alpha,
        0x11 => Zero,
        0x12 => InvSrc,
        0x13 => InvSrcAlpha,
        0x14 => InvDstAlpha,
        0x15 => InvDst,
        0x17 => InvConstant,
        0x19 => InvSrc1,
        0x1a => InvSrc1Alpha,
        0x08 | 0x18 => return Err(Error::Unsupported),
        _ => return Err(Error::Invalid("a reserved factor to blend with")),
    })
}

/// In the alpha channel a constant's alpha is the constant.
fn factor_alpha(code: u32) -> Result<Factor, Error> {
    factor(if matches!(code, 0x08 | 0x18) { code - 1 } else { code })
}

fn blend_op(code: u32) -> Result<BlendOp, Error> {
    use BlendOp::*;
    [Add, Sub, RevSub, Min, Max].get(code as usize).copied().ok_or(Error::Invalid("a reserved way to blend"))
}

/// Direct3D 12's numbers of the hardware's logic operations.
const LOGIC: [u8; 16] = [0, 9, 13, 3, 12, 5, 10, 7, 6, 11, 4, 15, 2, 14, 8, 1];

/// BLEND_STATE: what happens to target `n`.
fn target(state: &[u32; 17], n: usize, format: Format) -> Result<Target, Error> {
    let [low, high] = [state[1 + 2 * n], state[2 + 2 * n]];
    let blend = if bits(low, 31, 31) == 1 {
        // Direct3D's way, which is the rasterizer's: both sides are held to
        // what the target can have.
        if !float(format) && bits(high, 1, 0) != 3 {
            return Err(Error::Unsupported);
        }
        let color = [bits(low, 30, 26), bits(low, 25, 21), bits(low, 20, 18)];
        let alpha = if bits(state[0], 30, 30) == 1 { [bits(low, 17, 13), bits(low, 12, 8), bits(low, 7, 5)] } else { color };
        Some(Blend {
            src: factor(color[0])?,
            dst: factor(color[1])?,
            op: blend_op(color[2])?,
            src_alpha: factor_alpha(alpha[0])?,
            dst_alpha: factor_alpha(alpha[1])?,
            op_alpha: blend_op(alpha[2])?,
        })
    } else {
        None
    };
    let logic = (bits(high, 31, 31) == 1).then(|| LOGIC[bits(high, 30, 27) as usize]);
    if blend.is_some() && logic.is_some() {
        return Err(Error::Invalid("a target that blends and has a logic operation"));
    }
    // Set bits hold back alpha, red, green, blue.
    let mask = [2, 1, 0, 3].iter().enumerate().fold(0, |m, (c, bit)| m | (!low >> bit & 1) << c);
    Ok(Target { format, blend, logic, mask: mask as u8 })
}

fn float(format: Format) -> bool {
    use Format::*;
    matches!(format, Rgba32Float | Rg32Float | R32Float | Rgba16Float | Rg16Float | R16Float | R11g11b10Float)
}

/// Whether a blend needs the shader's second colour.
fn asks_second(b: &Blend) -> bool {
    [b.src, b.dst, b.src_alpha, b.dst_alpha].iter().any(|f| matches!(f, Factor::Src1 | Factor::InvSrc1 | Factor::Src1Alpha | Factor::InvSrc1Alpha))
}

/// The viewports, and what each lets through: its own pixels, the scissor's
/// and the drawing rectangle's. `moved`: depths may leave the viewport's range,
/// by a bias or the shader. `banded`: there is a guard band.
fn views(s: &State, memory: &Memory, dynamic: u64, count: u32, raster: u32, moved: bool, banded: bool) -> Result<(Vec<Viewport>, Vec<[i32; 4]>), Error> {
    let place = |name| Ok::<_, Error>(dynamic + u64::from(s.word(name)? & !31));
    let [_, low, high, origin] = s.get(state::DRAWING_RECTANGLE)?;
    if origin != 0 {
        return Err(Error::Unsupported);
    }
    // Rectangles are given by their first and their last pixel.
    let whole = |low: u32, high: u32| [low & 0xffff, low >> 16, (high & 0xffff) + 1, (high >> 16) + 1].map(|n| n as i32);
    let within = |a: [i32; 4], b: [i32; 4]| [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    let (mut views, mut scissors) = (Vec::new(), Vec::new());
    for n in 0..u64::from(count) {
        let v = memory.words::<16>(place(state::VIEWPORTS)? + n * 64).map(f32::from_bits);
        let [near, far] = memory.words::<2>(place(state::DEPTHS)? + n * 8).map(f32::from_bits);
        let [sx, sy, sz, x, y, z] = [v[0], v[1], v[2], v[3], v[4], v[5]];
        // The hardware holds depths to the second pair, the rasterizer to the
        // viewport's. Clipped ones are inside both; for others the two have to
        // be the same.
        let range = [z.min(z + sz), z.max(z + sz)];
        let clips = bits(raster, 0, 0) == 1;
        let whole_range = near <= range[0] && far >= range[1];
        if !whole_range || (moved || !clips) && [near, far] != range {
            return Err(Error::Unsupported);
        }
        views.push(Viewport { x: x - sx, y: y + sy, width: sx * 2.0, height: -sy * 2.0, near: z, far: z + sz });
        let own = [v[12], v[14], v[13] + 1.0, v[15] + 1.0].map(|n| n as i32);
        let mut area = within(whole(low, high), own);
        if bits(raster, 1, 1) == 1 {
            let [low, high] = memory.words(place(state::SCISSORS)? + n * 8);
            area = within(area, whole(low, high));
        }
        // Corners behind the band are cut off, so nothing that is seen may lie
        // there; those within go to the rasterizer, whose numbers end at 32K
        // (9:209).
        let band = |low: usize, scale: f32, middle: f32| [v[low], v[low + 1]].map(|end| middle + end * scale);
        for (axis, [a, b]) in [band(8, sx, x), band(10, sy, y)].into_iter().enumerate() {
            let (first, last) = (a.min(b), a.max(b));
            if banded && !(first >= -32768.5 && last <= 32767.5) {
                return Err(Error::Invalid("a guard band wider than the rasterizer's numbers"));
            }
            let seen = area[0] < area[2] && area[1] < area[3];
            if banded && seen && !(first <= area[axis] as f32 && last >= area[axis + 2] as f32) {
                return Err(Error::Invalid("a guard band that cuts off what is seen"));
            }
        }
        scissors.push(area);
    }
    Ok((views, scissors))
}

/// What the triangles, lines and points are turned into pixels by.
fn raster(s: &State, samples: u32) -> Result<Raster, Error> {
    let [_, w, constant, slope, clamp] = s.get(state::RASTER)?;
    let fill = [bits(w, 6, 5), bits(w, 4, 3)];
    // Conservative, other numbers of samples, two ways to fill, points, one
    // border of depth alone.
    if bits(w, 24, 24) == 1 || bits(w, 20, 18) > u32::from(samples > 1) || fill[0] != fill[1] || fill[0] > 1 || bits(w, 26, 26) != bits(w, 0, 0) {
        return Err(Error::Unsupported);
    }
    let wire = fill[0] == 1;
    let biased = if wire { bits(w, 8, 8) } else { bits(w, 9, 9) } == 1;
    let [constant, slope, clamp] = [constant, slope, clamp].map(|v| if biased { f32::from_bits(v) } else { 0.0 });
    if constant as i32 as f32 != constant {
        return Err(Error::Unsupported);
    }
    let cull = match bits(w, 17, 16) {
        2 => Cull::Front,
        3 => Cull::Back,
        _ => Cull::None,
    };
    Ok(Raster { wire, cull, front_ccw: bits(w, 21, 21) == 1, bias: constant as i32, bias_clamp: clamp, bias_slope: slope, clip_depth: bits(w, 0, 0) == 1 })
}

/// How many samples a pixel has, and that they lie where the rasterizer has
/// them.
fn samples(s: &State) -> Result<(u32, [[f32; 2]; 8]), Error> {
    let w = s.word(state::MULTISAMPLE)?;
    let log = bits(w, 3, 1);
    if log > 3 || bits(w, 5, 4) != 0 {
        return Err(Error::Unsupported);
    }
    let known = SAMPLES[log as usize];
    if log > 0 {
        let pattern = s.get::<9>(state::SAMPLE_PATTERN)?;
        for (n, [x, y]) in known.iter().enumerate() {
            let byte = match log {
                1 => pattern[8] >> (8 * n),
                2 => pattern[7] >> (8 * n),
                _ => pattern[6 - n / 4] >> (8 * (n % 4)),
            };
            if [bits(byte, 7, 4) as i32 - 8, bits(byte, 3, 0) as i32 - 8] != [*x, *y] {
                return Err(Error::Unsupported);
            }
        }
    }
    let places = core::array::from_fn(|n| known.get(n).map_or([0.0; 2], |p| p.map(|v| v as f32 / 16.0)));
    Ok((1 << log, places))
}

/// Depth and stencil, as one plane.
fn depth_plane(s: &State, memory: &Memory, planes: &mut Planes, depth: &Depth, samples: u32) -> Result<Option<Plane>, Error> {
    let [_, words @ ..] = s.get::<8>(state::DEPTH_BUFFER)?;
    let (z, z_write) = Surface::depth(&words, false, samples)?;
    let [_, words @ ..] = s.get::<8>(state::STENCIL_BUFFER)?;
    let (stencil, s_write) = Surface::depth(&words, true, samples)?;
    if depth.write && !z_write && z.kind != Kind::Null || depth.stencil && depth.write_mask != 0 && !s_write && stencil.kind != Kind::Null {
        return Err(Error::Invalid("a depth or stencil buffer that is written but may not be"));
    }
    match (z.kind, stencil.kind) {
        (Kind::Null, Kind::Null) => Ok(None),
        (Kind::Null, _) if !depth.stencil => Ok(None),
        (Kind::Null, _) => Err(Error::Unsupported), // a stencil without a depth
        (_, Kind::Null) => planes.get(&z, None, memory).map(Some),
        // A depth that cannot have a stencil beside it, and needs none.
        (..) if z.format == Format::D16Unorm && !depth.stencil => planes.get(&z, None, memory).map(Some),
        _ => planes.get(&z, Some(&stencil), memory).map(Some),
    }
}

/// Stages and helpers that must be off.
const OFF: [state::Name; 9] = [state::HS, state::TE, state::DS, state::GS, state::STREAMOUT, state::WM_CHROMAKEY, state::REPLICATION, state::DEPTH_BOUNDS, (0x06f, "")];

impl Replay<'_> {
    pub fn draw(&mut self, d: &Primitives) -> Result<(), Error> {
        if OFF.iter().any(|name| self.state.says(*name)) {
            return Err(Error::Unsupported);
        }
        let s = &self.state;
        let [_, test, clip, more] = s.get(state::CLIP)?;
        // Clipping off, corners not divided by w; what is drawn is drawn.
        if bits(clip, 31, 31) == 0 || bits(clip, 9, 9) == 1 || bits(clip, 30, 30) == 1 {
            return Err(Error::Unsupported);
        }
        // Neither the viewport nor the band: any corner goes to the rasterizer.
        if bits(clip, 28, 28) == 0 && bits(clip, 26, 26) == 0 {
            return Err(Error::Invalid("corners that nothing holds within the rasterizer's numbers"));
        }
        let mode = bits(clip, 15, 13);
        if !matches!(mode, 0 | 3) {
            return Err(Error::Unsupported);
        }
        let [_, line, _, point] = s.get(state::SF)?;
        if bits(line, 1, 1) == 0 {
            return Err(Error::Unsupported); // corners in pixels already
        }
        let (samples, places) = samples(s)?;
        let [.., control] = s.get::<9>(state::VS)?;
        let distances = |force: u32, forced: u32, last: u32| if bits(test, force, force) == 1 { forced } else { last };
        let clip_mask = distances(17, bits(clip, 23, 16), bits(control, 15, 8));
        let cull_mask = distances(20, bits(test, 7, 0), bits(control, 7, 0));

        let world = |table, samplers| World { memory: &self.memory, textures: &self.textures, bases: self.bases, table, samplers };
        let table = |name| s.table(name, self.registers.aligns_tables(), self.bases.surface);
        let samplers = |name| Ok::<_, Error>(u64::from(s.word(name)? & !31));
        let shaded = vertices(s, d, &world(table(state::TABLE_VS)?, samplers(state::SAMPLERS_VS)?), self.crew)?;
        let raster = raster(s, samples)?;
        let topology = match shaded.sides {
            1 => Topology::Points,
            2 => Topology::Lines,
            _ => Topology::Triangles,
        };
        // Lines are a pixel wide or as thin as they can be.
        if (topology == Topology::Lines || raster.wire) && bits(line, 29, 12) > 3 << 6 {
            return Err(Error::Unsupported);
        }
        let viewports = bits(more, 3, 0);
        let gives = Shaded {
            vertices: &shaded,
            clip: clip_mask,
            cull: cull_mask,
            width: (bits(point, 11, 11) == 1).then(|| bits(point, 10, 0) as f32 / 8.0),
            viewports,
            layers: bits(more, 5, 5) == 0,
        };
        let [_, raster_word, ..] = s.get::<5>(state::RASTER)?;
        let extra = s.word(state::PS_EXTRA)?;
        let moved = raster.bias != 0 || raster.bias_slope != 0.0 || pixel::gives_depth(extra);
        let (views, scissors) = views(s, &self.memory, self.bases.dynamic, viewports + 1, raster_word, moved, bits(clip, 26, 26) == 1)?;
        let count = (shaded.primitives.len() * shaded.sides) as u32;
        // What a corner lacks is found here, where an error can be told.
        (0..count).try_for_each(|n| gives.vertex(n).map(drop))?;

        let (depth, reference) = depth_state(s)?;
        let around = world(table(state::TABLE_PS)?, samplers(state::SAMPLERS_PS)?);
        let pixel = Shading::new(s, around, &shaded, samples, places, self.crew.threads())?;

        // The targets, their surfaces by the shader's binding table.
        let blending = self.memory.words::<17>(self.bases.dynamic + u64::from(s.word(state::BLEND)? & !63));
        let ps_blend = s.word(state::PS_BLEND)?;
        // Alpha to one, dithering, the alpha test.
        if bits(blending[0], 29, 27) | bits(blending[0], 23, 23) != 0 {
            return Err(Error::Unsupported);
        }
        let mut color: [Option<Surface>; 8] = [None; 8];
        let mut targets = Vec::new();
        if let Some(p) = &pixel {
            for &(n, entry) in &p.targets {
                let surface = world(table(state::TABLE_PS)?, 0).entry(entry)?;
                if surface.kind == Kind::Null {
                    continue;
                }
                targets.resize(targets.len().max(n + 1), Target { format: Format::Unknown, blend: None, logic: None, mask: 0 });
                targets[n] = target(&blending, n, surface.format)?;
                color[n] = Some(surface);
            }
        }
        let first = targets.first().and_then(|t| t.blend);
        let to_coverage = bits(blending[0], 31, 31) == 1;
        let writes = targets.iter().zip(&color).any(|(t, surface)| surface.is_some() && t.mask != 0);
        if writes && bits(ps_blend, 30, 30) == 0 {
            return Err(Error::Invalid("targets are written, and 3DSTATE_PS_BLEND says there are none"));
        }
        if color[0].is_some() && (bits(ps_blend, 29, 29) == 1) != first.is_some() || pixel.is_some() && (bits(ps_blend, 31, 31) == 1) != to_coverage {
            return Err(Error::Invalid("3DSTATE_PS_BLEND and BLEND_STATE say two things"));
        }
        let dual = first.is_some_and(|b| asks_second(&b));

        let mut description = GraphicsDesc {
            vertex: Arc::new(vertex_shader(clip_mask, cull_mask)),
            middle: None,
            pixel: pixel.as_ref().map(|p| Arc::new(pixel_shader(p, extra, bits(s.word(state::WM).unwrap_or(0), 22, 21) == 2, dual))),
            elements: vec![],
            topology,
            strip_cut: false,
            raster,
            depth,
            depth_format: Format::Unknown,
            targets,
            alpha_to_coverage: to_coverage && bits(extra, 7, 7) == 0,
            samples,
            sample_mask: bits(s.word(state::SAMPLE_MASK)?, 15, 0),
        };
        let constants = self.memory.words::<6>(self.bases.dynamic + u64::from(s.word(state::CC_STATE)? & !63));
        let nothing = mode == 3 || bits(raster_word, 17, 16) == 0 && topology == Topology::Triangles;
        let wm = s.word(state::WM)?;
        let counted = [s.get::<1>(state::VF_STATISTICS).is_ok_and(|w| w[0] & 1 == 1), bits(control, 10, 10) == 1, bits(test, 10, 10) == 1, bits(wm, 31, 31) == 1];

        // From here on the planes change, which are the replay's own.
        let mut planes: [Option<Plane>; 8] = [None; 8];
        let memory = &self.memory;
        for (surface, plane) in color.iter().zip(&mut planes) {
            if let Some(surface) = surface {
                if surface.samples != samples {
                    return Err(Error::Invalid("a target of another number of samples than the draw's"));
                }
                *plane = Some(self.planes.get(surface, None, memory)?);
            }
        }
        let depth_plane = depth_plane(&self.state, memory, &mut self.planes, &description.depth, samples)?;
        description.depth_format = depth_plane.map_or(Format::Unknown, |p| p.format);
        color.iter().flatten().for_each(|surface| self.planes.draws(surface));

        let mut counts = Counts::default();
        if !nothing && count > 0 {
            let drawing = Drawing {
                state: &description,
                topology,
                vertex: &gives,
                pixel: pixel.as_ref().map(|p| p as &dyn Program),
                color: planes,
                depth: depth_plane,
                viewports: &views,
                scissors: &scissors,
                blend: [2, 3, 4, 5].map(|n| f32::from_bits(constants[n])),
                stencil: reference,
                streams: [None; 32],
                indices: None,
                first: 0,
                count,
                base: 0,
                first_instance: 0,
                instances: 1,
                root: &[0; 80],
                views: core::ptr::null(),
                samplers: core::ptr::null(),
                help: &opos_texture::HELP,
                stop: &opos_shader::run::NEVER,
            };
            // SAFETY: the planes are the replay's, and nobody else has them.
            counts = unsafe { opos_raster::draw(&drawing, self.crew) };
        }
        if let Some(p) = &pixel {
            p.fault.check()?;
        }
        let assembled = shaded.primitives.iter().filter(|p| !p.half).count() as u64;
        let [given, runs] = shaded.counts;
        let statistics = [
            (counted[0], [given, assembled], [0x2310, 0x2318]),
            (counted[1], [runs, 0], [0x2320, 0x2320]),
            (counted[2], [counts.statistics[5], counts.statistics[6]], [0x2338, 0x2340]),
            (counted[3], [counts.statistics[7], counts.samples], [0x2348, 0x2350]),
        ];
        for (_, values, registers) in statistics.into_iter().filter(|s| s.0) {
            for (value, register) in values.into_iter().zip(registers) {
                self.registers.count(register, value);
            }
        }
        Ok(())
    }
}
