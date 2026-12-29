//! Graphics pipelines: all the state that a draw's list does not change, as
//! commands ready to be copied into a batch.

use crate::device::Shared;
use crate::engine::VERTICES;
use crate::format;
use crate::forms::*;
use crate::place::{Piece, offset};
use crate::program::Program;
use crate::words::{put, state};
use alloc::vec::Vec;
use opos_gputypes::shader::{Inst, Interpolate, Io, Op, Shader, Stage, Sys};
use opos_gputypes::*;
use opos_xe_compiler::*;

/// The most that a vertex fetch and a pixel shader take.
const ELEMENTS: usize = 34;
const ATTRIBUTES: usize = 32;
/// Vertices on their way at once (2d:128).
const MOST_VERTICES: u32 = 3576;
/// Lines' width with several samples: Direct3D's rectangle of 1.4 pixels, in
/// 128ths.
const WIDE: u32 = 179;

pub struct Graphics {
    pub vertex: Program,
    pub pixel: Option<Program>,
    /// What stays the same with whatever is bound.
    pub words: Vec<u32>,
    /// Vertex buffers that are read.
    pub slots: u32,
    pub topology: u32,
    pub cut: bool,
    pub clip: Clip,
    pub depth: Depth,
    /// Whether each target is one the shader writes.
    pub targets: Vec<Format>,
    pub depth_format: Format,
    pub samples: u32,
    /// Its work shows in statistics.
    pub counted: bool,
    _blend: Piece,
}

/// What 3DSTATE_CLIP needs besides the number of viewports.
#[derive(Clone, Copy)]
pub struct Clip {
    /// The vertex shader names no layer, no viewport.
    pub one_layer: bool,
    pub one_viewport: bool,
    /// Pixels take inputs that do not follow perspective.
    pub linear: bool,
}

impl Pipeline for Graphics {
    fn any(&self) -> &dyn core::any::Any {
        self
    }
}

/// The slots a pixel shader reads, in their order.
fn read(pixel: &Shader) -> Vec<u32> {
    let mut read: Vec<u32> = pixel.blocks.iter().flatten().filter_map(|i| if let Op::Input { slot, .. } = i.op { Some(slot) } else { None }).collect();
    read.sort_unstable();
    read.dedup();
    // The header tells these.
    read.retain(|&s| !matches!(pixel.inputs[s as usize].system, Some(Sys::Layer | Sys::ViewportIndex)));
    read
}

/// The vertex shader with the outputs that pixels read first and in their
/// order, those for the rasterizer behind them, and no others: so attributes
/// need not be sorted, which the hardware does only for 16 of them.
fn trimmed(vertex: &Shader, read: &[u32]) -> Result<Shader, Error> {
    if read.iter().any(|&s| s as usize >= vertex.outputs.len()) {
        return Err(Error::Invalid("a pixel shader reads what no vertex gives"));
    }
    let told = (0..vertex.outputs.len() as u32).filter(|&s| vertex.outputs[s as usize].system.is_some());
    let from: Vec<(u32, bool)> = read.iter().map(|&s| (s, false)).chain(told.map(|s| (s, true))).collect();
    let mut s = vertex.clone();
    s.outputs = from.iter().map(|&(slot, told)| Io { system: vertex.outputs[slot as usize].system.filter(|_| told), ..vertex.outputs[slot as usize] }).collect();
    for block in &mut s.blocks {
        let old = core::mem::take(block);
        for inst in old {
            let Op::Output { slot, component, value } = inst.op else {
                block.push(inst);
                continue;
            };
            let to = from.iter().enumerate().filter(|(_, f)| f.0 == slot);
            block.extend(to.map(|(n, _)| Inst { op: Op::Output { slot: n as u32, component, value }, ..inst.clone() }));
        }
    }
    Ok(s)
}

fn components(s: &Shader, what: Sys) -> u32 {
    s.outputs.iter().filter(|o| o.system == Some(what)).map(|o| o.mask.count_ones()).sum()
}

/// Whether blending takes a second colour.
fn second(targets: &[Target]) -> bool {
    use Factor::*;
    let of = |b: &Blend| [b.src, b.dst, b.src_alpha, b.dst_alpha].iter().any(|f| matches!(f, Src1 | InvSrc1 | Src1Alpha | InvSrc1Alpha));
    targets.first().and_then(|t| t.blend.as_ref()).is_some_and(of)
}

impl Graphics {
    /// `counted`: its work shows in statistics.
    pub fn new(shared: &Shared, d: &GraphicsDesc, counted: bool) -> Result<Graphics, Error> {
        // Not before the driver has run on a chip.
        if d.middle.is_some() {
            return Err(Error::Unsupported);
        }
        let topology = topology(d.topology)?;
        let read = d.pixel.as_ref().map_or(Vec::new(), |p| read(p));
        let vertex = trimmed(&d.vertex, &read)?;
        let key = |stage| Key { stage, elements: d.elements.clone(), inputs: Vec::new(), targets: d.targets.len() as u8, samples: d.samples, dual: false };
        let vertices = Program::new(shared, &vertex, &key(Stage::Vertex))?;
        let pixel = match &d.pixel {
            None => None,
            Some(p) => {
                let place = |slot: u32| read.iter().position(|&r| r == slot).unwrap_or(ATTRIBUTES) as u32;
                let inputs = (0..p.inputs.len() as u32).map(place).collect();
                Some(Program::new(shared, p, &Key { inputs, dual: second(&d.targets), ..key(Stage::Pixel) })?)
            }
        };
        let blend = shared.states.take(4 * 17, 64)?;
        blend.write_words(0, &blending(d));

        let mut m = Maker { d, words: Vec::new(), counted: u32::from(counted), few: false };
        let (slots, elements) = m.fetch(&vertices.kernel)?;
        let [clip, cull] = [Sys::ClipDistance, Sys::CullDistance].map(|what| components(&vertex, what));
        if clip + cull > 8 {
            return Err(Error::Invalid("more than eight distances to clip by"));
        }
        let skip = if clip + cull != 0 { 2 } else { 0 };
        m.vertices(shared, &vertices, elements, 2 + skip + vertices.kernel.outputs.len() as u32, clip, cull);
        m.raster(vertices.widths);
        let numbered = pixel.as_ref().is_some_and(|p| p.kernel.uses & USES_PRIMITIVE_ID != 0);
        m.attributes(&read, numbered, skip)?;
        m.pixels(pixel.as_ref(), numbered || !read.is_empty());
        put(&mut m.words, &blend_state_pointers::FORM, |f| {
            f.on(&[blend_state_pointers::BLEND_STATE_POINTER_VALID]).set(blend_state_pointers::BLEND_STATE_POINTER, offset(blend.address()));
        });
        let has = |what| components(&vertex, what) != 0;
        let clip = Clip {
            one_layer: !has(Sys::Layer),
            one_viewport: !has(Sys::ViewportIndex),
            linear: pixel.as_ref().is_some_and(|p| p.kernel.barycentrics & 0b11_1000 != 0),
        };
        Ok(Graphics {
            words: m.words,
            vertex: vertices,
            pixel,
            slots,
            topology,
            cut: d.strip_cut,
            clip,
            depth: d.depth,
            targets: d.targets.iter().map(|t| t.format).collect(),
            depth_format: d.depth_format,
            samples: d.samples,
            counted,
            _blend: blend,
        })
    }
}

struct Maker<'a> {
    d: &'a GraphicsDesc,
    words: Vec<u32>,
    counted: u32,
    /// There is room for few vertices at a time.
    few: bool,
}

impl Maker<'_> {
    /// Which elements arrive, in the order the shader wants. Returns the
    /// buffers they come from, and how many there are.
    fn fetch(&mut self, kernel: &Kernel) -> Result<(u32, u32), Error> {
        use vertex_element_state as ves;
        const STORE: u32 = 1;
        const ZERO: u32 = 2;
        const ONE: u32 = 3;
        const ONE_WHOLE: u32 = 4;
        let element = |slot: &u32| self.d.elements.iter().find(|e| e.input == *slot);
        let read: Vec<Option<&Element>> = kernel.inputs.iter().map(element).collect();
        let numbered = kernel.uses & (USES_VERTEX_ID | USES_INSTANCE_ID) != 0;
        // At least one there has to be.
        let count = read.len() + usize::from(numbered || read.is_empty());
        if count > ELEMENTS {
            return Err(Error::Unsupported);
        }
        let mut slots = 0;
        self.words.push(vertex_elements::FORM.head + 2 * (count as u32 - 1));
        for i in 0..count {
            let e = read.get(i).copied().flatten();
            let words: [u32; 2] = state(|f| {
                f.on(&[ves::VALID]);
                let mut control = [ZERO; 4];
                if let Some(e) = e {
                    slots |= 1 << e.slot;
                    f.set(ves::VERTEX_BUFFER_INDEX, e.slot).set(ves::SOURCE_ELEMENT_OFFSET, e.offset).set(ves::SOURCE_ELEMENT_FORMAT, format::number(e.format));
                    control = format::channels(e.format).map(|c| match c {
                        0 => ZERO,
                        1 if format::is_integer(e.format) => ONE_WHOLE,
                        1 => ONE,
                        _ => STORE,
                    });
                }
                for (field, c) in [ves::COMPONENT_0_CONTROL, ves::COMPONENT_1_CONTROL, ves::COMPONENT_2_CONTROL, ves::COMPONENT_3_CONTROL].into_iter().zip(control) {
                    f.set(field, c);
                }
            });
            self.words.extend(words);
        }
        for (i, e) in (0..count).map(|i| (i, read.get(i).copied().flatten())) {
            let every = e.map_or(0, |e| e.instances);
            put(&mut self.words, &vf_instancing::FORM, |f| {
                f.set(vf_instancing::VERTEX_ELEMENT_INDEX, i as u32).set(vf_instancing::INSTANCING_ENABLE, u32::from(every != 0));
                f.set(vf_instancing::INSTANCE_ADVANCEMENT_STATE, every);
            });
        }
        put(&mut self.words, &vf_sgvs::FORM, |f| {
            if numbered {
                let at = read.len() as u32;
                f.on(&[vf_sgvs::VERTEXID_ENABLE, vf_sgvs::INSTANCEID_ENABLE]).set(vf_sgvs::VERTEXID_ELEMENT_OFFSET, at);
                f.set(vf_sgvs::INSTANCEID_ELEMENT_OFFSET, at).set(vf_sgvs::INSTANCEID_COMPONENT_NUMBER, 1u32);
            }
        });
        put(&mut self.words, &vf_statistics::FORM, |f| {
            f.set(vf_statistics::STATISTICS_ENABLE, self.counted);
        });
        let topology = topology(self.d.topology)?;
        put(&mut self.words, &vf_topology::FORM, |f| {
            f.set(vf_topology::PRIMITIVE_TOPOLOGY_TYPE, topology);
        });
        Ok((slots, count as u32))
    }

    /// The vertex shader's threads, and the room their vertices have. `units`:
    /// a vertex on its way out, in 16 bytes.
    fn vertices(&mut self, shared: &Shared, p: &Program, elements: u32, units: u32, clip: u32, cull: u32) {
        let (scratch, size) = p.scratch();
        let (start, payload) = p.start(0).expect("vertices come eight at a time");
        // A vertex takes the room of its elements first, then of its outputs.
        let room = elements.max(units).div_ceil(4);
        // Eight at a time (2d:128).
        let entries = ((shared.urb - VERTICES) * 8192 / (room * 64)).min(MOST_VERTICES) & !7;
        for (form, entries, room) in [(&urb_vs::FORM, entries, room), (&urb_hs::FORM, 0, 1), (&urb_ds::FORM, 0, 1), (&urb_gs::FORM, 0, 1)] {
            put(&mut self.words, form, |f| {
                f.set(urb_vs::VS_NUMBER_OF_URB_ENTRIES, entries).set(urb_vs::VS_URB_ENTRY_ALLOCATION_SIZE, room - 1).set(urb_vs::VS_URB_STARTING_ADDRESS, VERTICES);
            });
        }
        put(&mut self.words, &vs::FORM, |f| {
            f.set(vs::KERNEL_START_POINTER, start).set(vs::SCRATCH_SPACE_BASE_POINTER, scratch).set(vs::PER_THREAD_SCRATCH_SPACE, size);
            f.set(vs::VERTEX_URB_ENTRY_READ_LENGTH, elements.div_ceil(2)).set(vs::DISPATCH_GRF_START_REGISTER_FOR_URB_DATA, payload);
            f.on(&[vs::FUNCTION_ENABLE, vs::SIMD8_DISPATCH_ENABLE]).set(vs::STATISTICS_ENABLE, self.counted);
            f.set(vs::MAXIMUM_NUMBER_OF_THREADS, shared.vertex_threads - 1);
            // The first of these bits are to clip by, those behind them to
            // cull by.
            f.set(vs::USER_CLIP_DISTANCE_CLIP_TEST_ENABLE_BITMASK, (1u32 << clip) - 1);
            f.set(vs::USER_CLIP_DISTANCE_CULL_TEST_ENABLE_BITMASK, (1u32 << (clip + cull)) - (1 << clip));
            // Without the header, in pairs.
            f.set(vs::VERTEX_URB_ENTRY_OUTPUT_READ_OFFSET, 1u32).set(vs::VERTEX_URB_ENTRY_OUTPUT_LENGTH, (units - 2).div_ceil(2).max(1));
        });
        self.few = entries < 192;
    }

    /// `widths`: vertices say how wide their points are.
    fn raster(&mut self, widths: bool) {
        let (d, several) = (self.d, self.d.samples > 1);
        let r = &d.raster;
        put(&mut self.words, &sf::FORM, |f| {
            f.on(&[sf::VIEWPORT_TRANSFORM_ENABLE, sf::AA_LINE_DISTANCE_MODE]).set(sf::STATISTICS_ENABLE, self.counted);
            // Width 0 draws the lines of Direct3D's diamonds (2d:95).
            f.set(sf::LINE_WIDTH, if several { WIDE } else { 0 });
            f.set(sf::DEREF_BLOCK_SIZE, u32::from(self.few)).set(sf::POINT_WIDTH_SOURCE, u32::from(!widths)).set(sf::POINT_WIDTH, 8u32);
            f.set(sf::TRIANGLE_FAN_PROVOKING_VERTEX_SELECT, FAN_FIRST);
        });
        put(&mut self.words, &raster::FORM, |f| {
            f.set(raster::API_MODE, 2u32).on(&[raster::SCISSOR_RECTANGLE_ENABLE]);
            f.set(raster::VIEWPORT_Z_NEAR_CLIP_TEST_ENABLE, u32::from(r.clip_depth)).set(raster::VIEWPORT_Z_FAR_CLIP_TEST_ENABLE, u32::from(r.clip_depth));
            f.set(raster::FRONT_WINDING, u32::from(r.front_ccw));
            f.set(raster::CULL_MODE, match r.cull {
                Cull::None => 1u32,
                Cull::Front => 2,
                Cull::Back => 3,
            });
            f.set(raster::FRONT_FACE_FILL_MODE, u32::from(r.wire)).set(raster::BACK_FACE_FILL_MODE, u32::from(r.wire));
            if several {
                f.on(&[raster::DX_MULTISAMPLE_RASTERIZATION_ENABLE]).set(raster::DX_MULTISAMPLE_RASTERIZATION_MODE, 3u32);
            }
            if r.bias != 0 || r.bias_slope != 0.0 {
                f.on(&[raster::GLOBAL_DEPTH_OFFSET_ENABLE_SOLID, raster::GLOBAL_DEPTH_OFFSET_ENABLE_WIREFRAME]);
                f.float(raster::GLOBAL_DEPTH_OFFSET_CONSTANT, r.bias as f32).float(raster::GLOBAL_DEPTH_OFFSET_SCALE, r.bias_slope);
                f.float(raster::GLOBAL_DEPTH_OFFSET_CLAMP, r.bias_clamp);
            }
        });
        put(&mut self.words, &multisample::FORM, |f| {
            f.set(multisample::NUMBER_OF_MULTISAMPLES, d.samples.ilog2());
        });
        put(&mut self.words, &sample_mask::FORM, |f| {
            f.set(sample_mask::SAMPLE_MASK, d.sample_mask & ((1 << d.samples) - 1));
        });
    }

    /// What of a vertex comes to the pixels. `skip`: units of its distances.
    fn attributes(&mut self, read: &[u32], numbered: bool, skip: u32) -> Result<(), Error> {
        let given = read.len() as u32;
        let count = given + u32::from(numbered);
        if count as usize > ATTRIBUTES {
            return Err(Error::Unsupported);
        }
        let pixel = self.d.pixel.as_ref();
        let flat = |slot: u32| pixel.is_some_and(|p| p.inputs[slot as usize].kind == Interpolate::Flat);
        let mut same = read.iter().enumerate().fold(0u32, |all, (i, &slot)| all | u32::from(flat(slot)) << i);
        if numbered {
            same |= 1 << given;
        }
        let at = put(&mut self.words, &sbe::FORM, |f| {
            f.on(&[sbe::FORCE_VERTEX_URB_ENTRY_READ_OFFSET, sbe::FORCE_VERTEX_URB_ENTRY_READ_LENGTH]);
            f.set(sbe::VERTEX_URB_ENTRY_READ_OFFSET, 1 + skip / 2).set(sbe::VERTEX_URB_ENTRY_READ_LENGTH, given.div_ceil(2).max(1));
            f.set(sbe::NUMBER_OF_SF_OUTPUT_ATTRIBUTES, count).set(sbe::CONSTANT_INTERPOLATION_ENABLE, same);
            if numbered {
                f.set(sbe::PRIMITIVE_ID_OVERRIDE_ATTRIBUTE_SELECT, given).on(&[sbe::PRIMITIVE_ID_OVERRIDE_COMPONENT_X]);
            }
        });
        // All four components of each: two bits an attribute (2d:86).
        let all = (1u64 << (2 * count)).wrapping_sub(1);
        let all = if count == 32 { u64::MAX } else { all };
        self.words[at + 4] = all as u32;
        self.words[at + 5] = (all >> 32) as u32;
        Ok(())
    }

    fn pixels(&mut self, p: Option<&Program>, attributes: bool) {
        let (d, several) = (self.d, self.d.samples > 1);
        let uses = p.map_or(0, |p| p.kernel.uses);
        let has = |what: u32| u32::from(uses & what != 0);
        let shows = d.pixel.is_some() && d.targets.iter().any(|t| t.format != Format::Unknown && t.mask != 0);
        let early = d.pixel.as_ref().is_some_and(|p| p.early);
        put(&mut self.words, &wm::FORM, |f| {
            f.set(wm::STATISTICS_ENABLE, self.counted).set(wm::BARYCENTRIC_INTERPOLATION_MODE, p.map_or(0, |p| p.kernel.barycentrics));
            // At a sample only in a shader that runs for each (2d:151).
            f.set(wm::POSITION_ZW_INTERPOLATION_MODE, 3 * has(USES_SAMPLE_RATE));
            // A shader with effects runs even where depth hides the pixel,
            // unless it wants the test first.
            f.set(wm::EARLY_DEPTH_STENCIL_CONTROL, match (early, has(USES_WRITES)) {
                (true, _) => 2u32,
                (false, 1) => 1,
                _ => 0,
            });
        });
        put(&mut self.words, &ps_extra::FORM, |f| {
            let Some(p) = p else { return };
            f.on(&[ps_extra::PIXEL_SHADER_VALID]).set(ps_extra::ATTRIBUTE_ENABLE, u32::from(attributes));
            f.set(ps_extra::INPUT_COVERAGE_MASK_STATE, has(USES_COVERAGE_IN)).set(ps_extra::PIXEL_SHADER_HAS_UAV, has(USES_WRITES));
            f.set(ps_extra::PIXEL_SHADER_IS_PER_SAMPLE, has(USES_SAMPLE_RATE)).set(ps_extra::PIXEL_SHADER_USES_SOURCE_W, has(USES_W_IN));
            f.set(ps_extra::PIXEL_SHADER_USES_SOURCE_DEPTH, has(USES_DEPTH_IN)).set(ps_extra::PIXEL_SHADER_COMPUTED_DEPTH_MODE, has(USES_DEPTH_OUT));
            f.set(ps_extra::PIXEL_SHADER_KILLS_PIXEL, has(USES_KILL | USES_COVERAGE_OUT)).set(ps_extra::OMASK_PRESENT_TO_RENDER_TARGET, has(USES_COVERAGE_OUT));
            // Such a shader's one write is only its end (2d:68).
            let nothing = !d.targets.iter().any(|t| t.format != Format::Unknown) && p.kernel.uses & (USES_KILL | USES_COVERAGE_OUT | USES_WRITES) == 0;
            f.set(ps_extra::PIXEL_SHADER_DOES_NOT_WRITE_TO_RT, u32::from(nothing));
        });
        // The hardware chooses between both widths, but with a second colour
        // there are only messages of 8 lanes, and with a thread for each
        // sample one width has to do (2d:65).
        let mut starts = [0, 1].map(|width| p.and_then(|p| p.start(width)));
        if second(&d.targets) && starts[0].is_some() {
            starts[1] = None;
        }
        if uses & USES_SAMPLE_RATE != 0 && starts[1].is_some() {
            starts[0] = None;
        }
        put(&mut self.words, &ps::FORM, |f| {
            f.set(ps::MAXIMUM_NUMBER_OF_FUSED_THREADS_PER_PSD, 63u32);
            let Some(p) = p else {
                // One width there has to be (14:1).
                f.on(&[ps::EIGHT_PIXEL_DISPATCH_ENABLE]);
                return;
            };
            let (scratch, size) = p.scratch();
            // Whole quads run, so that slopes can be told.
            f.on(&[ps::VECTOR_MASK_ENABLE]).set(ps::SCRATCH_SPACE_BASE_POINTER, scratch).set(ps::PER_THREAD_SCRATCH_SPACE, size);
            f.set(ps::PUSH_CONSTANT_ENABLE, u32::from(!p.kernel.root.is_empty()));
            f.set(ps::EIGHT_PIXEL_DISPATCH_ENABLE, u32::from(starts[0].is_some())).set(ps::SIXTEEN_PIXEL_DISPATCH_ENABLE, u32::from(starts[1].is_some()));
            // The first pointer is that of the narrowest, 16 lanes beside
            // others have the third (9:266).
            if let Some((start, payload)) = starts[0].or(starts[1]) {
                f.set(ps::KERNEL_START_POINTER_0, start).set(ps::DISPATCH_GRF_START_REGISTER_FOR_CONSTANT_SETUP_DATA_0, payload);
            }
            if let [Some(_), Some((start, payload))] = starts {
                f.set(ps::KERNEL_START_POINTER_2, start).set(ps::DISPATCH_GRF_START_REGISTER_FOR_CONSTANT_SETUP_DATA_2, payload);
            }
        });
        let first = d.targets.first().map(entry);
        put(&mut self.words, &ps_blend::FORM, |f| {
            f.set(ps_blend::HAS_WRITEABLE_RT, u32::from(shows)).set(ps_blend::ALPHA_TO_COVERAGE_ENABLE, u32::from(d.alpha_to_coverage && several));
            if let Some(b) = first.and_then(|e| e.blend) {
                f.on(&[ps_blend::COLOR_BUFFER_BLEND_ENABLE, ps_blend::INDEPENDENT_ALPHA_BLEND_ENABLE]);
                f.set(ps_blend::SOURCE_BLEND_FACTOR, b.color[0]).set(ps_blend::DESTINATION_BLEND_FACTOR, b.color[1]);
                f.set(ps_blend::SOURCE_ALPHA_BLEND_FACTOR, b.alpha[0]).set(ps_blend::DESTINATION_ALPHA_BLEND_FACTOR, b.alpha[1]);
            }
        });
    }
}

/// Fans: a triangle's constant inputs come from its second vertex, the first
/// being the one all share (9:203).
pub const FAN_FIRST: u32 = 1;

/// As the hardware numbers them. The others need stages that are refused.
pub fn topology(t: Topology) -> Result<u32, Error> {
    Ok(match t {
        Topology::Points => 1,
        Topology::Lines => 2,
        Topology::LineStrip => 3,
        Topology::Triangles => 4,
        Topology::TriangleStrip => 5,
        Topology::TriangleFan => 6,
        _ => return Err(Error::Unsupported),
    })
}

/// How a target blends: source, destination, function; colours and alpha.
#[derive(Clone, Copy)]
struct Blending {
    color: [u32; 3],
    alpha: [u32; 3],
}

struct Entry {
    blend: Option<Blending>,
    words: [u32; 2],
}

fn factor(f: Factor, opaque: bool, alpha: bool) -> u32 {
    match f {
        Factor::Zero => 0x11,
        Factor::One => 1,
        Factor::Src => 2,
        Factor::InvSrc => 0x12,
        Factor::SrcAlpha => 3,
        Factor::InvSrcAlpha => 0x13,
        Factor::Dst => 5,
        Factor::InvDst => 0x15,
        // What the memory lacks is 1.
        Factor::DstAlpha if opaque => 1,
        Factor::InvDstAlpha if opaque => 0x11,
        Factor::SrcAlphaSat if alpha => 1,
        Factor::SrcAlphaSat if opaque => 0x11,
        Factor::DstAlpha => 4,
        Factor::InvDstAlpha => 0x14,
        Factor::SrcAlphaSat => 6,
        Factor::Constant => 7,
        Factor::InvConstant => 0x17,
        Factor::Src1 => 9,
        Factor::InvSrc1 => 0x19,
        Factor::Src1Alpha => 0xa,
        Factor::InvSrc1Alpha => 0x1a,
    }
}

/// Direct3D 12's logic operations as the hardware numbers them.
const LOGIC: [u32; 16] = [0x0, 0xf, 0xc, 0x3, 0xa, 0x5, 0x8, 0x7, 0xe, 0x1, 0x6, 0x9, 0x4, 0x2, 0xd, 0xb];

fn entry(t: &Target) -> Entry {
    use blend_state_entry as bse;
    let mask = if t.format == Format::Unknown { 0 } else { t.mask };
    let opaque = t.format != Format::Unknown && format::channels(t.format)[3] == 1;
    let blend = t.blend.filter(|_| mask != 0).map(|b| {
        let op = |o| o as u32;
        Blending {
            color: [factor(b.src, opaque, false), factor(b.dst, opaque, false), op(b.op)],
            alpha: [factor(b.src_alpha, opaque, true), factor(b.dst_alpha, opaque, true), op(b.op_alpha)],
        }
    });
    let words = state(|f| {
        for (bit, field) in [bse::WRITE_DISABLE_RED, bse::WRITE_DISABLE_GREEN, bse::WRITE_DISABLE_BLUE, bse::WRITE_DISABLE_ALPHA].into_iter().enumerate() {
            f.set(field, u32::from(mask >> bit & 1 == 0));
        }
        if let Some(b) = &blend {
            f.on(&[bse::COLOR_BUFFER_BLEND_ENABLE]);
            f.set(bse::SOURCE_BLEND_FACTOR, b.color[0]).set(bse::DESTINATION_BLEND_FACTOR, b.color[1]).set(bse::COLOR_BLEND_FUNCTION, b.color[2]);
            f.set(bse::SOURCE_ALPHA_BLEND_FACTOR, b.alpha[0]).set(bse::DESTINATION_ALPHA_BLEND_FACTOR, b.alpha[1]).set(bse::ALPHA_BLEND_FUNCTION, b.alpha[2]);
        }
        // Held to what the target's format can say.
        f.on(&[bse::PRE_BLEND_COLOR_CLAMP_ENABLE, bse::POST_BLEND_COLOR_CLAMP_ENABLE]).set(bse::COLOR_CLAMP_RANGE, 2u32);
        if let Some(logic) = t.logic {
            f.on(&[bse::LOGIC_OP_ENABLE]).set(bse::LOGIC_OP_FUNCTION, LOGIC[usize::from(logic & 15)]);
        }
    });
    Entry { blend, words }
}

/// BLEND_STATE: a word for all targets and two for each of eight.
fn blending(d: &GraphicsDesc) -> [u32; 17] {
    let none = Target { format: Format::Unknown, blend: None, logic: None, mask: 0 };
    let mut words = [0; 17];
    let blends = d.targets.iter().any(|t| t.blend.is_some());
    words[..1].copy_from_slice(&state::<1>(|f| {
        f.set(blend_state::INDEPENDENT_ALPHA_BLEND_ENABLE, u32::from(blends)).set(blend_state::ALPHA_TO_COVERAGE_ENABLE, u32::from(d.alpha_to_coverage && d.samples > 1));
    }));
    for (i, to) in words[1..].chunks_exact_mut(2).enumerate() {
        to.copy_from_slice(&entry(d.targets.get(i).unwrap_or(&none)).words);
    }
    words
}
