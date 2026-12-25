//! What a draw's state means, worked out once before the threads start.

use crate::blend::Writer;
use crate::cover::{SAMPLES, offsets};
use crate::depth::Tester;
use crate::elsewhere;
use crate::math::{clamp, floor32, round32};
use crate::texel;
use crate::{Drawing, Stream};
use alloc::vec::Vec;
use opos_gputypes::shader::{Interpolate, Io, Op, Shader, Sys};
use opos_gputypes::{Compare, Format};
use opos_shader::run::Help;

/// Targets are at most this wide and high; vertices are clipped to a band
/// around them that keeps the edges' numbers in 32 bits.
pub const SIDE: i32 = 16384;
pub const BAND: [f32; 2] = [-16384.0, 32767.0];

/// WARP's runtime refuses a viewport with a border farther out: from here on
/// floats no longer tell half pixels apart.
const FAR: f32 = 8388608.0;

/// One element of the vertex layout with the buffer it reads.
pub struct Fetch {
    pub stream: Option<Stream>,
    pub format: Format,
    pub bytes: usize,
    pub offset: u32,
    /// 0: a vertex's.
    pub instances: u32,
    /// The first of its four components among the shader's inputs.
    pub input: usize,
}

/// One component a pixel shader reads.
pub struct Input {
    pub to: usize,
    /// A number of the vertices; none: it reads 0.
    pub from: Option<usize>,
}

/// Where in the pixel the inputs of a group are worked out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At {
    Centre,
    Centroid,
    Sample,
}

/// Where a slot's inputs are worked out, and whether with perspective; none:
/// they are flat.
pub fn way(kind: Interpolate) -> Option<(At, bool)> {
    match kind {
        Interpolate::Flat => None,
        Interpolate::Smooth => Some((At::Centre, true)),
        Interpolate::Linear => Some((At::Centre, false)),
        Interpolate::Centroid => Some((At::Centroid, true)),
        Interpolate::LinearCentroid => Some((At::Centroid, false)),
        Interpolate::Sample => Some((At::Sample, true)),
        Interpolate::LinearSample => Some((At::Sample, false)),
    }
}

/// Inputs that are interpolated the same way.
pub struct Group {
    pub at: At,
    pub perspective: bool,
    pub inputs: Vec<Input>,
}

/// When depth and stencil are tested.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Early {
    /// Before the pixel shader, and that is all.
    Whole,
    /// Before it to save its work, and once more, with the writes, after it.
    Look,
    /// After it.
    No,
}

/// A viewport with its scissor.
pub struct View {
    /// Screen = `scale * ndc + offset`, for x, y and z.
    pub scale: [f32; 3],
    pub offset: [f32; 3],
    /// The band's borders in normalized coordinates: x0, x1, y0, y1.
    pub band: [f32; 4],
    /// Depth never leaves this range.
    pub depth: [f32; 2],
    /// The pixels it may reach: x0, y0, x1, y1.
    pub area: [i32; 4],
    /// The first pixel whose sample lies in the viewport, for each sample,
    /// where a border cuts through pixels.
    pub first: Option<[[i32; 2]; 8]>,
}

pub struct Plan<'a> {
    pub d: &'a Drawing<'a>,
    pub samples: usize,
    pub mask: u8,
    pub layers: u32,
    pub views: Vec<View>,

    pub fetch: Vec<Fetch>,
    pub vertex_inputs: usize,
    /// 32-bit numbers of one shaded vertex: the shader's outputs, then maybe
    /// its weights.
    pub stride: usize,
    /// For a pixel shader that reads barycentrics: how much of the corners 0,
    /// 1, 2 a vertex is, three numbers with perspective and three without.
    pub weights: Option<usize>,
    pub position: usize,
    pub clip: Vec<usize>,
    pub cull: Vec<usize>,
    pub size: Option<usize>,
    pub layer: Option<usize>,
    pub viewport: Option<usize>,
    /// Outputs interpolated without perspective.
    pub linear: Vec<usize>,

    pub pixel_inputs: usize,
    pub pixel_outputs: usize,
    /// How many of them the shader declares; the others stay 0.
    pub declared: usize,
    pub flat: Vec<Input>,
    pub groups: Vec<Group>,
    pub per_sample: bool,
    pub early: Early,
    /// The shader has something to do at all: a target or a side effect.
    pub shade: bool,
    /// The system values it reads, a bit each.
    pub asks: u32,
    pub depth_out: Option<usize>,
    pub coverage_out: Option<usize>,
    /// The stencil's reference, pixel by pixel.
    pub reference_out: Option<usize>,
    pub tester: Option<Tester>,
    pub writers: Vec<(usize, Writer)>,
    /// One of them blends with the shader's second colour.
    pub dual: bool,
    /// The drawing's, but for what this crate alone can answer.
    pub help: Help,
    /// The shader has an `Op::InputAt`.
    pub elsewhere: bool,
}

// SAFETY: the pointers are those of the drawing, which is `Sync`.
unsafe impl Sync for Plan<'_> {}

/// The components a shader's slots make: at least one slot, so that a shader
/// always gets a pointer to something.
fn components(slots: usize) -> usize {
    slots.max(1) * 4
}

fn has(shader: &Shader, what: impl Fn(&Op) -> bool) -> bool {
    shader.blocks.iter().flatten().any(|i| what(&i.op))
}

fn view(d: &Drawing, index: usize, width: i32, height: i32) -> View {
    let v = &d.viewports[index];
    let (sx, sy) = (v.width * 0.5, -v.height * 0.5);
    let (ox, oy) = (v.x + sx, v.y - sy);
    let mut area = [floor32(v.x).max(0), floor32(v.y).max(0), floor32(v.x + v.width).min(width), floor32(v.y + v.height).min(height)];
    let s = d.scissors.get(index).copied().unwrap_or([0; 4]);
    area = [area[0].max(s[0]), area[1].max(s[1]), area[2].min(s[2]), area[3].min(s[3])];
    // Not-a-number, turned viewports and those Direct3D refuses show nothing.
    let known = |from: f32, size: f32| size > 0.0 && from >= -FAR && from + size < FAR;
    if !(known(v.x, v.width) && known(v.y, v.height)) {
        area = [0; 4];
    }
    let samples = d.state.samples.clamp(1, 8);
    let whole = |a: f32| floor32(a) as f32 == a;
    let first = (!(whole(v.x) && whole(v.y))).then(|| {
        // A border before the target's cuts no pixel of it, and one behind it
        // leaves none: moved to the target's it says the same, on the grid.
        let border = |a: f32| round32(clamp(a, 0.0, SIDE as f32) * 256.0);
        let (left, top) = (border(v.x), border(v.y));
        let o = offsets(samples);
        core::array::from_fn(|s| {
            let o = o[s.min(samples as usize - 1)];
            [-(o[0] - left).div_euclid(256), -(o[1] - top).div_euclid(256)]
        })
    });
    View {
        scale: [sx, sy, v.far - v.near],
        offset: [ox, oy, v.near],
        band: [(BAND[0] - ox) / sx, (BAND[1] - ox) / sx, (BAND[1] - oy) / sy, (BAND[0] - oy) / sy],
        depth: [v.near.min(v.far), v.near.max(v.far)],
        area,
        first,
    }
}

impl<'a> Plan<'a> {
    /// None: the draw cannot leave anything behind.
    pub fn new(d: &'a Drawing<'a>) -> Option<Plan<'a>> {
        let state = d.state;
        let samples = state.samples.clamp(1, 8);
        if !samples.is_power_of_two() {
            return None;
        }
        let mask = (state.sample_mask & ((1 << samples) - 1)) as u8;
        let (mut width, mut height, mut layers) = (SIDE, SIDE, u32::MAX);
        for p in d.color.iter().flatten().chain(&d.depth) {
            // A plane that does not fit the pipeline is not touched.
            if p.samples.max(1) != samples || texel::bytes(p.format) == 0 {
                return None;
            }
            width = width.min(p.width.min(SIDE as u32) as i32);
            height = height.min(p.height.min(SIDE as u32) as i32);
            layers = layers.min(p.layers.max(1));
        }
        let vertex = &*state.vertex;
        let mut position = None;
        let (mut clip, mut cull, mut size, mut layer, mut viewport) = (Vec::new(), Vec::new(), None, None, None);
        for (slot, io) in vertex.outputs.iter().enumerate() {
            let used = (0..4).filter(|c| io.mask & 1 << c != 0).map(|c| slot * 4 + c);
            match io.system {
                Some(Sys::Position) => position = Some(slot * 4),
                Some(Sys::ClipDistance) => clip.extend(used),
                Some(Sys::CullDistance) => cull.extend(used),
                Some(Sys::PointSize) => size = Some(slot * 4),
                Some(Sys::Layer) => layer = Some(slot * 4),
                Some(Sys::ViewportIndex) => viewport = Some(slot * 4),
                Some(Sys::EdgeFactor | Sys::InsideFactor | Sys::Barycentric) | None => {}
            }
        }
        let position = position?;
        // As many as Direct3D has; a bit each while clipping.
        clip.truncate(8);
        let fetch = state
            .elements
            .iter()
            .filter(|e| (e.input as usize) < vertex.inputs.len())
            .map(|e| Fetch {
                stream: d.streams.get(e.slot as usize).copied().flatten(),
                format: e.format,
                bytes: texel::bytes(e.format),
                offset: e.offset,
                instances: e.instances,
                input: e.input as usize * 4,
            })
            .collect();

        let mut plan = Plan {
            d,
            samples: samples as usize,
            mask,
            layers,
            views: (0..d.viewports.len()).map(|i| view(d, i, width, height)).collect(),
            fetch,
            vertex_inputs: components(vertex.inputs.len()),
            stride: components(vertex.outputs.len()),
            weights: None,
            position,
            clip,
            cull,
            size,
            layer,
            viewport,
            linear: Vec::new(),
            pixel_inputs: components(0),
            pixel_outputs: components(11),
            declared: 0,
            flat: Vec::new(),
            groups: Vec::new(),
            per_sample: false,
            early: Early::Whole,
            shade: false,
            asks: 0,
            depth_out: None,
            coverage_out: None,
            reference_out: None,
            tester: d.depth.as_ref().and_then(|p| Tester::new(&state.depth, p)),
            writers: Vec::new(),
            dual: false,
            help: Help { samples: elsewhere::samples, ..*d.help },
            elsewhere: false,
        };
        if let (Some(pixel), Some(_)) = (&state.pixel, d.pixel) {
            plan.pixel(pixel);
        }
        Some(plan)
    }

    fn pixel(&mut self, shader: &Shader) {
        let state = self.d.state;
        self.pixel_inputs = components(shader.inputs.len());
        self.pixel_outputs = components(shader.outputs.len().max(11));
        self.declared = shader.outputs.len() * 4;
        self.per_sample = shader.per_sample && self.samples > 1;
        if shader.inputs.iter().any(|io| io.system == Some(Sys::Barycentric)) {
            self.weights = Some(self.stride);
            self.stride += 6;
        }
        for (slot, io) in shader.inputs.iter().enumerate() {
            let group = way(io.kind);
            if matches!(group, Some((At::Sample, _))) && self.samples > 1 {
                self.per_sample = true;
            }
            // One sample: everything is worked out at the centre.
            let group = group.map(|(at, p)| (if self.samples == 1 { At::Centre } else { at }, p));
            for c in (0..4).filter(|c| io.mask & 1 << c != 0) {
                let to = slot * 4 + c;
                let from = self.from(io, slot, c);
                let list = match group {
                    None => &mut self.flat,
                    Some((at, perspective)) => {
                        if let (false, Some(from)) = (perspective, from) {
                            self.linear.push(from);
                        }
                        let i = self.groups.iter().position(|g| (g.at, g.perspective) == (at, perspective)).unwrap_or_else(|| {
                            self.groups.push(Group { at, perspective, inputs: Vec::new() });
                            self.groups.len() - 1
                        });
                        &mut self.groups[i].inputs
                    }
                };
                list.push(Input { to, from });
            }
        }
        self.asks = shader.blocks.iter().flatten().fold(0, |m, i| if let Op::System(v) = i.op { m | 1 << v as u32 } else { m });
        let writes = |slot: usize| shader.outputs.get(slot).is_some_and(|io| io.mask != 0);
        self.depth_out = writes(8).then_some(8 * 4);
        self.coverage_out = writes(9).then_some(9 * 4);
        // Tested before the shader, the stencil has the drawing's reference.
        let stencil = self.tester.as_ref().is_some_and(|t| t.stencil());
        self.reference_out = (writes(10) && stencil && !shader.early).then_some(10 * 4);
        self.elsewhere = has(shader, |op| matches!(op, Op::InputAt { .. }));
        if self.elsewhere {
            self.help.at = elsewhere::at;
        }
        for (i, target) in state.targets.iter().enumerate().take(8) {
            if let (Some(plane), true) = (&self.d.color[i], writes(i))
                && let Some(w) = Writer::new(target, plane, self.d.blend)
            {
                self.writers.push((i, w));
            }
        }
        self.dual = self.writers.iter().any(|(_, w)| w.dual());
        let effects = has(shader, |op| matches!(op, Op::Store { .. } | Op::Atomic { .. } | Op::Write { .. } | Op::AtomicTexel { .. } | Op::Counter { .. }));
        let drops = self.coverage_out.is_some() || state.alpha_to_coverage || has(shader, |op| matches!(op, Op::Discard(_)));
        let writes_depth = self.tester.is_some() && self.depth_out.is_some();
        let refers = self.reference_out.is_some();
        self.shade = effects || !self.writers.is_empty() || drops || writes_depth || refers;
        self.early = if shader.early || !(effects || drops || writes_depth || refers) {
            Early::Whole
        } else if effects || writes_depth || stencil || self.tester.as_ref().is_none_or(|t| t.compare() == Compare::NotEqual) {
            Early::No
        } else {
            Early::Look
        };
    }

    /// Which number of the vertices a component of a pixel shader's slot is;
    /// none: it reads 0.
    pub fn from(&self, io: &Io, slot: usize, component: usize) -> Option<usize> {
        if io.system == Some(Sys::Barycentric) {
            let kind = if way(io.kind).is_some_and(|(_, perspective)| !perspective) { 3 } else { 0 };
            return self.weights.filter(|_| component < 3).map(|w| w + kind + component);
        }
        Some(slot * 4 + component).filter(|&f| f < self.weights.unwrap_or(self.stride))
    }

    /// The sample at which an input is worked out in a pixel with the coverage
    /// `whole`, `sample` being the shader's own; none: at the centre.
    #[inline(always)]
    pub fn spot(&self, at: At, whole: u8, sample: usize) -> Option<usize> {
        match at {
            At::Centre => None,
            At::Sample => Some(sample),
            // Every sample covered: the centre; else the first one that is.
            At::Centroid if whole as u32 == (1 << self.samples) - 1 || whole == 0 => None,
            At::Centroid => Some(whole.trailing_zeros() as usize),
        }
    }

    /// The sample that a shader's number means. Direct3D leaves open which one
    /// it is beyond the last; these are WARP's.
    pub fn existing(&self, sample: u32) -> usize {
        match self.samples {
            n if (sample as usize) < n => sample as usize,
            2 => 1,
            8 => 7,
            _ => 0,
        }
    }

    /// The samples of a pixel in the targets; without any it is 1.
    pub fn target_samples(&self) -> u32 {
        let bound = self.d.color.iter().flatten().chain(&self.d.depth).next().is_some();
        if bound { self.samples as u32 } else { 1 }
    }

    /// The sample positions as fractions of a pixel from its centre.
    pub fn sample(&self, s: usize) -> [f32; 2] {
        let [x, y] = SAMPLES[self.samples.trailing_zeros() as usize][s];
        [x as f32 / 16.0, y as f32 / 16.0]
    }
}
