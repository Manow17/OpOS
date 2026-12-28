//! What a list binds for draws, and the commands that bring it into the engine.
//! Only what changed since the last draw is sent again.

use crate::caches;
use crate::engine::Engine;
use crate::format;
use crate::forms::*;
use crate::graphics::Graphics;
use crate::layout::{Plane, mip_size, qpitch};
use crate::place::offset;
use crate::surface::{Look, kind, null, plane, start};
use crate::words::state;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::*;
use opos_xe_compiler::{ROOT_SAMPLERS, ROOT_VIEWS};

/// What may have changed since the last draw.
pub mod dirty {
    pub const PIPELINE: u32 = 1;
    pub const ROOT: u32 = 2;
    pub const VERTICES: u32 = 4;
    pub const INDICES: u32 = 8;
    pub const VIEWPORTS: u32 = 16;
    pub const SCISSORS: u32 = 32;
    pub const CONSTANT: u32 = 64;
    pub const STENCIL: u32 = 128;
    pub const TARGETS: u32 = 256;
    pub const TOPOLOGY: u32 = 512;
    pub const ALL: u32 = 1023;
}

/// The band around the middle of the coordinates in which nothing is clipped,
/// in pixels. The manual gives the hardware 32,768 to each side, and says too
/// that nothing may be larger than 8,192 (9:209): to be measured on the chip.
const BAND: [f32; 2] = [-16384.0, 32767.0];
/// The largest coordinate of a pixel.
const FAR: u32 = 16383;

/// The words shaders are given, with the two that name the heaps.
#[derive(Clone)]
pub struct Root(pub [u32; ROOT_WORDS + 2]);

impl Default for Root {
    fn default() -> Root {
        Root([0; ROOT_WORDS + 2])
    }
}

impl Root {
    pub fn set(&mut self, first: u8, words: &[u32]) {
        let first = usize::from(first);
        self.0[first..first + words.len()].copy_from_slice(words);
    }

    pub fn heaps(&mut self, views: u64, samplers: u64) {
        let place = |at: u64, size: u32| if at == 0 { 0 } else { offset(at) / size };
        self.0[ROOT_VIEWS as usize] = place(views, VIEW_BYTES as u32);
        self.0[ROOT_SAMPLERS as usize] = place(samplers, SAMPLER_BYTES as u32);
    }

    pub fn word(&self, n: u32) -> u32 {
        self.0[n as usize]
    }
}

#[derive(Clone, Copy, Default)]
pub struct Range {
    pub address: u64,
    pub size: u32,
}

#[derive(Clone, Default)]
pub struct Drawing {
    pub pipeline: Option<Arc<dyn Pipeline>>,
    /// In place of the pipeline's, as the hardware numbers them.
    pub topology: Option<u32>,
    pub root: Root,
    /// With the stride.
    pub vertices: [(Range, u32); 32],
    /// With whether they have 32 bits.
    pub indices: Option<(Range, bool)>,
    pub viewports: Vec<Viewport>,
    pub scissors: Vec<[i32; 4]>,
    pub constant: Option<[f32; 4]>,
    pub reference: u8,
    pub color: Vec<Option<Attachment>>,
    pub depth: Option<Attachment>,
    pub dirty: u32,
    /// The constants of both stages in memory, where they are not the root's.
    pub given: Option<[u64; 2]>,
    /// Where the binding table is, as the stages' pointers say it.
    pub table: u32,
}

impl Drawing {
    /// Sends what changed. False: there is nothing to draw with.
    pub fn send(&mut self, e: &mut Engine) -> Result<bool, Error> {
        let Some(made) = self.pipeline.clone() else { return Ok(false) };
        let Some(p) = made.any().downcast_ref::<Graphics>() else { return Ok(false) };
        if self.viewports.is_empty() {
            return Ok(false);
        }
        let new = core::mem::take(&mut self.dirty);
        let any = |bits: u32| new & bits != 0;
        if any(dirty::PIPELINE) {
            e.batch.words.extend(&p.words);
        }
        if let Some(topology) = self.topology.filter(|_| any(dirty::PIPELINE | dirty::TOPOLOGY)) {
            e.batch.put(&vf_topology::FORM, |f| {
                f.set(vf_topology::PRIMITIVE_TOPOLOGY_TYPE, topology);
            });
        }
        if any(dirty::PIPELINE | dirty::TARGETS) {
            // Another surface under the same number (2a:1127), another depth.
            e.wait(caches::TARGET | caches::DEPTH);
            e.settle();
            self.targets(e, p)?;
        }
        if any(dirty::PIPELINE | dirty::VERTICES) {
            self.fetch(e, p.slots);
        }
        if any(dirty::PIPELINE | dirty::INDICES) {
            self.indexed(e, p.cut);
        }
        if any(dirty::PIPELINE | dirty::VIEWPORTS) {
            self.clip(e, p);
        }
        if any(dirty::VIEWPORTS) {
            self.views(e)?;
        }
        if any(dirty::VIEWPORTS | dirty::SCISSORS) {
            self.scissor(e)?;
        }
        if any(dirty::CONSTANT) {
            let [r, g, b, a] = self.constant.unwrap_or([1.0; 4]);
            let words: [u32; 6] = state(|f| {
                use color_calc_state as cc;
                f.float(cc::BLEND_CONSTANT_COLOR_RED, r).float(cc::BLEND_CONSTANT_COLOR_GREEN, g);
                f.float(cc::BLEND_CONSTANT_COLOR_BLUE, b).float(cc::BLEND_CONSTANT_COLOR_ALPHA, a);
            });
            let at = e.batch.states.write(&words, 64)?;
            e.batch.put(&cc_state_pointers::FORM, |f| {
                f.on(&[cc_state_pointers::COLOR_CALC_STATE_POINTER_VALID]).set(cc_state_pointers::COLOR_CALC_STATE_POINTER, offset(at));
            });
        }
        if any(dirty::PIPELINE | dirty::STENCIL | dirty::TARGETS) {
            self.tests(e, p);
        }
        if any(dirty::PIPELINE | dirty::ROOT | dirty::TARGETS) {
            self.constants(e, p)?;
        }
        Ok(true)
    }

    /// Writes the root's words for both stages; 0: a stage that asks for none.
    pub fn blocks(&self, e: &mut Engine, p: &Graphics) -> Result<[u64; 2], Error> {
        let (mut blocks, mut words) = ([0; 2], Vec::new());
        for (to, program) in blocks.iter_mut().zip([Some(&p.vertex), p.pixel.as_ref()]) {
            let Some(program) = program else { continue };
            program.constants(|n| self.root.word(n), &mut words);
            if !words.is_empty() {
                *to = e.batch.states.write(&words, 64)?;
            }
        }
        Ok(blocks)
    }

    /// The root's words, and after them the tables, which make the hardware
    /// take them (2a:35).
    fn constants(&self, e: &mut Engine, p: &Graphics) -> Result<(), Error> {
        let blocks = match self.given {
            Some(blocks) => blocks,
            None => self.blocks(e, p)?,
        };
        for ((form, program), at) in [(&constant_vs::FORM, Some(&p.vertex)), (&constant_ps::FORM, p.pixel.as_ref())].into_iter().zip(blocks) {
            let count = program.map_or(0, |p| p.kernel.root.len().div_ceil(8) as u32);
            e.batch.put(form, |f| {
                use constant_vs as c;
                f.set(c::CONSTANT_BUFFER_OBJECT_CONTROL_STATE, kind(mocs::CACHED));
                f.set(c::CONSTANT_BUFFER_3_READ_LENGTH, count).set(c::POINTER_TO_CONSTANT_BUFFER_3, at);
            });
        }
        for form in [&binding_table_pointers_vs::FORM, &binding_table_pointers_ps::FORM] {
            e.batch.put(form, |f| {
                f.set(binding_table_pointers_vs::POINTER_TO_BINDING_TABLE, self.table);
            });
        }
        Ok(())
    }

    fn targets(&mut self, e: &mut Engine, p: &Graphics) -> Result<(), Error> {
        let fits = |a: &&Attachment| a.part.texture.desc.samples == p.samples;
        let mut size = [FAR + 1; 2];
        let mut smaller = |a: &Attachment| {
            let d = &a.part.texture.desc;
            size = [size[0].min(mip_size(d.width, a.part.mip)), size[1].min(mip_size(d.height, a.part.mip))];
        };
        let nothing = e.batch.states.write(&null(), 64)?;
        let mut states = [nothing; 8];
        for (i, to) in states.iter_mut().enumerate() {
            let known = p.targets.get(i).is_some_and(|&f| f != Format::Unknown);
            if let Some(a) = self.color.get(i).and_then(Option::as_ref).filter(|_| known).filter(fits) {
                smaller(a);
                *to = e.batch.states.write(&target(a), 64)?;
            }
        }
        self.table = e.table(&states)?;
        let depth = self.depth.as_ref().filter(|_| p.depth_format != Format::Unknown).filter(fits);
        if let Some(a) = depth {
            smaller(a);
        }
        deep(e, depth);
        e.batch.put(&drawing_rectangle::FORM, |f| {
            use drawing_rectangle as r;
            f.set(r::CLIPPED_DRAWING_RECTANGLE_X_MAX, size[0] - 1).set(r::CLIPPED_DRAWING_RECTANGLE_Y_MAX, size[1] - 1);
        });
        Ok(())
    }

    fn fetch(&self, e: &mut Engine, slots: u32) {
        if slots == 0 {
            return;
        }
        let words = &mut e.batch.words;
        words.push(vertex_buffers::FORM.head + 4 * (slots.count_ones() - 1));
        for slot in (0..32u32).filter(|s| slots >> s & 1 != 0) {
            let (range, stride) = self.vertices[slot as usize];
            words.extend(vertex_buffer(slot, range, stride, range.size == 0));
        }
    }

    fn indexed(&self, e: &mut Engine, cut: bool) {
        // Without a buffer each index is one behind its end: 0 (2d:49).
        let (range, wide) = self.indices.unwrap_or_default();
        e.batch.put(&vf::FORM, |f| {
            f.set(vf::INDEXED_DRAW_CUT_INDEX_ENABLE, u32::from(cut)).set(vf::CUT_INDEX, if wide { u32::MAX } else { 0xffff });
        });
        e.batch.put(&index_buffer::FORM, |f| {
            use index_buffer as i;
            f.set(i::MEMORY_OBJECT_CONTROL_STATE, kind(mocs::CACHED)).set(i::INDEX_FORMAT, if wide { 2u32 } else { 1 });
            f.set(i::BUFFER_STARTING_ADDRESS, range.address).set(i::BUFFER_SIZE, range.size);
        });
    }

    fn clip(&self, e: &mut Engine, p: &Graphics) {
        e.batch.put(&clip::FORM, |f| {
            // "API Mode" stays 0, which is all that is told of it: the near
            // plane is where depth is 0 (2d:7). To be measured on the chip.
            f.set(clip::CLIPPER_STATISTICS_ENABLE, u32::from(p.counted)).on(&[clip::CLIP_ENABLE]);
            f.on(&[clip::GUARDBAND_CLIP_TEST_ENABLE, clip::VIEWPORT_XY_CLIP_TEST_ENABLE]);
            f.set(clip::NON_PERSPECTIVE_BARYCENTRIC_ENABLE, u32::from(p.clip.linear)).set(clip::TRIANGLE_FAN_PROVOKING_VERTEX_SELECT, crate::graphics::FAN_FIRST);
            // A higher number than there are viewports means the first.
            f.set(clip::MAXIMUM_VP_INDEX, if p.clip.one_viewport { 0 } else { self.viewports.len() as u32 - 1 });
            f.set(clip::FORCE_ZERO_RTA_INDEX_ENABLE, u32::from(p.clip.one_layer));
            f.set(clip::MINIMUM_POINT_WIDTH, 1u32).set(clip::MAXIMUM_POINT_WIDTH, 0x7ffu32);
        });
    }

    fn views(&self, e: &mut Engine) -> Result<(), Error> {
        let (mut screen, mut depth) = (Vec::new(), Vec::new());
        for v in &self.viewports {
            use sf_clip_viewport as s;
            let scale = [v.width / 2.0, -v.height / 2.0];
            let middle = [v.x + v.width / 2.0, v.y + v.height / 2.0];
            // The band as the vertices see it, before they are scaled.
            let band = |axis: usize| {
                let ends = BAND.map(|b| (b - middle[axis]) / scale[axis]);
                if scale[axis] == 0.0 { [-1.0, 1.0] } else { [ends[0].min(ends[1]), ends[0].max(ends[1])] }
            };
            let ends = |from: f32, size: f32| [from.min(from + size).max(0.0), (from.max(from + size) - 1.0).min(FAR as f32)];
            let words: [u32; 16] = state(|f| {
                f.float(s::VIEWPORT_MATRIX_ELEMENT_M00, scale[0]).float(s::VIEWPORT_MATRIX_ELEMENT_M11, scale[1]);
                f.float(s::VIEWPORT_MATRIX_ELEMENT_M22, v.far - v.near);
                f.float(s::VIEWPORT_MATRIX_ELEMENT_M30, middle[0]).float(s::VIEWPORT_MATRIX_ELEMENT_M31, middle[1]).float(s::VIEWPORT_MATRIX_ELEMENT_M32, v.near);
                let ([x0, x1], [y0, y1]) = (band(0), band(1));
                f.float(s::X_MIN_CLIP_GUARDBAND, x0).float(s::X_MAX_CLIP_GUARDBAND, x1).float(s::Y_MIN_CLIP_GUARDBAND, y0).float(s::Y_MAX_CLIP_GUARDBAND, y1);
                let ([x0, x1], [y0, y1]) = (ends(v.x, v.width), ends(v.y, v.height));
                f.float(s::X_MIN_VIEWPORT, x0).float(s::X_MAX_VIEWPORT, x1).float(s::Y_MIN_VIEWPORT, y0).float(s::Y_MAX_VIEWPORT, y1);
            });
            screen.extend(words);
            // Without a minus before 0 (2d:236).
            let held = |z: f32| z.clamp(0.0, 1.0) + 0.0;
            depth.extend([held(v.near.min(v.far)).to_bits(), held(v.near.max(v.far)).to_bits()]);
        }
        let at = e.batch.states.write(&screen, 64)?;
        e.batch.put(&viewport_state_pointers_sf_clip::FORM, |f| {
            f.set(viewport_state_pointers_sf_clip::SF_CLIP_VIEWPORT_POINTER, offset(at));
        });
        let at = e.batch.states.write(&depth, 64)?;
        e.batch.put(&viewport_state_pointers_cc::FORM, |f| {
            f.set(viewport_state_pointers_cc::CC_VIEWPORT_POINTER, offset(at));
        });
        Ok(())
    }

    fn scissor(&self, e: &mut Engine) -> Result<(), Error> {
        let mut words = Vec::new();
        for i in 0..self.viewports.len() {
            let [x0, y0, x1, y1] = self.scissors.get(i).map_or([0, 0, FAR + 1, FAR + 1], |s| s.map(|v| v.clamp(0, FAR as i32 + 1) as u32));
            // Both ends belong to it: an empty one ends before it begins.
            let [x0, y0, x1, y1] = if x0 < x1 && y0 < y1 { [x0, y0, x1 - 1, y1 - 1] } else { [1, 1, 0, 0] };
            words.extend([x0 | y0 << 16, x1 | y1 << 16]);
        }
        let at = e.batch.states.write(&words, 64)?;
        e.batch.put(&scissor_state_pointers::FORM, |f| {
            f.set(scissor_state_pointers::SCISSOR_RECT_POINTER, offset(at));
        });
        Ok(())
    }

    fn tests(&self, e: &mut Engine, p: &Graphics) {
        use wm_depth_stencil as w;
        let d = &p.depth;
        let bound = self.depth.as_ref().filter(|a| p.depth_format != Format::Unknown && a.part.texture.desc.samples == p.samples);
        let stencil = d.stencil && bound.is_some_and(|a| format::has_stencil(a.part.texture.desc.format));
        e.batch.put(&w::FORM, |f| {
            if let (Some(_), Some(test)) = (bound, d.test) {
                f.on(&[w::DEPTH_TEST_ENABLE]).set(w::DEPTH_TEST_FUNCTION, compare(test)).set(w::DEPTH_BUFFER_WRITE_ENABLE, u32::from(d.write));
            }
            if stencil {
                f.on(&[w::STENCIL_TEST_ENABLE, w::DOUBLE_SIDED_STENCIL_ENABLE]).set(w::STENCIL_BUFFER_WRITE_ENABLE, u32::from(d.write_mask != 0));
                f.set(w::STENCIL_TEST_FUNCTION, compare(d.front.test)).set(w::BACKFACE_STENCIL_TEST_FUNCTION, compare(d.back.test));
                f.set(w::STENCIL_FAIL_OP, stencil_op(d.front.fail)).set(w::BACKFACE_STENCIL_FAIL_OP, stencil_op(d.back.fail));
                f.set(w::STENCIL_PASS_DEPTH_FAIL_OP, stencil_op(d.front.depth_fail)).set(w::BACKFACE_STENCIL_PASS_DEPTH_FAIL_OP, stencil_op(d.back.depth_fail));
                f.set(w::STENCIL_PASS_DEPTH_PASS_OP, stencil_op(d.front.pass)).set(w::BACKFACE_STENCIL_PASS_DEPTH_PASS_OP, stencil_op(d.back.pass));
                f.set(w::STENCIL_TEST_MASK, d.read_mask).set(w::BACKFACE_STENCIL_TEST_MASK, d.read_mask);
                f.set(w::STENCIL_WRITE_MASK, d.write_mask).set(w::BACKFACE_STENCIL_WRITE_MASK, d.write_mask);
                f.set(w::STENCIL_REFERENCE_VALUE, self.reference).set(w::BACKFACE_STENCIL_REFERENCE_VALUE, self.reference);
            }
        });
    }
}

/// A slot's part of 3DSTATE_VERTEX_BUFFERS.
pub fn vertex_buffer(slot: u32, range: Range, stride: u32, none: bool) -> [u32; 4] {
    state(|f| {
        use vertex_buffer_state as v;
        f.set(v::VERTEX_BUFFER_INDEX, slot).set(v::BUFFER_PITCH, stride).on(&[v::ADDRESS_MODIFY_ENABLE]);
        f.set(v::NULL_VERTEX_BUFFER, u32::from(none)).set(v::MEMORY_OBJECT_CONTROL_STATE, kind(mocs::CACHED));
        f.set(v::BUFFER_STARTING_ADDRESS, range.address).set(v::BUFFER_SIZE, range.size);
    })
}

/// The surface of a colour target. Volumes and cubes are looked at as layers.
fn target(a: &Attachment) -> [u32; 16] {
    let t = &a.part.texture;
    let dimension = if t.desc.dimension == Dimension::D1 { Dimension::D1 } else { Dimension::D2 };
    let look = Look { format: a.format, dimension, mip: a.part.mip, mips: 1, layer: a.part.layer, layers: a.layers, target: true, swizzle: [0, 1, 2, 3] };
    plane(&Plane::new(&t.desc, 0), start(t, 0), &look)
}

/// The depth and stencil buffers, or none.
fn deep(e: &mut Engine, a: Option<&Attachment>) {
    const FLAT: u32 = 1;
    const NONE: u32 = 7;
    let has = a.map(|a| &a.part.texture.desc.format).is_some_and(|&f| format::has_stencil(f));
    e.batch.put(&depth_buffer::FORM, |f| {
        use depth_buffer as d;
        let Some(a) = a else {
            f.set(d::SURFACE_TYPE, NONE).set(d::SURFACE_FORMAT, 1u32);
            return;
        };
        let t = &a.part.texture;
        let p = Plane::new(&t.desc, 0);
        f.set(d::SURFACE_TYPE, FLAT).set(d::SURFACE_FORMAT, format::depth(t.desc.format).unwrap_or(1)).on(&[d::DEPTH_WRITE_ENABLE]);
        f.set(d::SURFACE_PITCH, p.row - 1).set(d::SURFACE_BASE_ADDRESS, start(t, 0)).set(d::WIDTH, p.size[0] - 1).set(d::HEIGHT, p.size[1] - 1);
        f.set(d::DEPTH_BUFFER_OBJECT_CONTROL_STATE, kind(mocs::CACHED)).set(d::MINIMUM_ARRAY_ELEMENT, a.part.layer).set(d::DEPTH, a.layers - 1);
        f.set(d::SURFACE_QPITCH, qpitch(p.qpitch)).set(d::SURF_LOD, a.part.mip).set(d::RENDER_TARGET_VIEW_EXTENT, a.layers - 1);
    });
    e.batch.put(&stencil_buffer::FORM, |f| {
        use stencil_buffer as s;
        let Some(a) = a.filter(|_| has) else {
            f.set(s::SURFACE_TYPE, NONE);
            return;
        };
        let t = &a.part.texture;
        let p = Plane::new(&t.desc, 1);
        f.set(s::SURFACE_TYPE, FLAT).on(&[s::STENCIL_WRITE_ENABLE]);
        f.set(s::SURFACE_PITCH, p.row - 1).set(s::SURFACE_BASE_ADDRESS, start(t, 1)).set(s::WIDTH, p.size[0] - 1).set(s::HEIGHT, p.size[1] - 1);
        f.set(s::STENCIL_BUFFER_OBJECT_CONTROL_STATE, kind(mocs::CACHED)).set(s::MINIMUM_ARRAY_ELEMENT, a.part.layer).set(s::DEPTH, a.layers - 1);
        f.set(s::SURFACE_QPITCH, qpitch(p.qpitch)).set(s::SURF_LOD, a.part.mip).set(s::RENDER_TARGET_VIEW_EXTENT, a.layers - 1);
    });
    // The manual asks for one that writes after another stencil (14:7).
    caches::flush(&mut e.batch, e.scrap, caches::WAIT);
}

fn compare(c: Compare) -> u32 {
    match c {
        Compare::Always => 0,
        Compare::Never => 1,
        Compare::Less => 2,
        Compare::Equal => 3,
        Compare::LessEqual => 4,
        Compare::Greater => 5,
        Compare::NotEqual => 6,
        Compare::GreaterEqual => 7,
    }
}

fn stencil_op(op: StencilOp) -> u32 {
    match op {
        StencilOp::Keep => 0,
        StencilOp::Zero => 1,
        StencilOp::Replace => 2,
        StencilOp::IncClamp => 3,
        StencilOp::DecClamp => 4,
        StencilOp::IncWrap => 5,
        StencilOp::DecWrap => 6,
        StencilOp::Invert => 7,
    }
}
