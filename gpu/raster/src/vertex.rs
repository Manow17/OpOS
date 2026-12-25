//! One chunk of a draw's primitives: its vertices shaded eight at a time,
//! each once, clipped, set up and sorted into bins. Chunks run side by side
//! and know nothing of each other.

use crate::clip::{self, Corner, Left};
use crate::cover;
use crate::fetch::{Assembly, index};
use crate::pixel::bins;
use crate::plan::Plan;
use crate::setup::{self, Facing, Origin, Prim};
use crate::{Counts, stat};
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;
use opos_gputypes::shader::SysValue;
use opos_gputypes::Topology;
use opos_shader::SYSTEM_VALUES;
use opos_shader::run::{Call, LANES, Lanes};

/// Eight lanes where AVX likes them.
#[derive(Clone, Copy, Default)]
#[repr(C, align(32))]
pub struct Aligned(pub Lanes);

impl Aligned {
    /// The four lanes of the first (0) or the second (1) quad.
    #[inline(always)]
    pub fn half(&self, i: usize) -> [u32; 4] {
        let (a, b) = self.0.split_at(4);
        (if i == 0 { a } else { b }).try_into().expect("four of eight")
    }

    #[inline(always)]
    pub fn half_mut(&mut self, i: usize) -> &mut [u32; 4] {
        let (a, b) = self.0.split_at_mut(4);
        (if i == 0 { a } else { b }).try_into().expect("four of eight")
    }
}

/// Vertices remembered at most.
const REMEMBERED: usize = 1024;

/// What a chunk made. Its memory serves the next round again.
#[derive(Default)]
pub struct Chunk {
    /// The shaded vertices, `Plan::stride` numbers each, and what clipping
    /// added.
    pub out: Vec<u32>,
    pub prims: Vec<Prim>,
    /// Primitives by bin: those of bin `i` are `items[starts[i]..starts[i + 1]]`.
    pub starts: Vec<u32>,
    pub items: Vec<u32>,
    pub counts: Counts,
    /// The vertices of each primitive as the program gave them.
    pub corners: Vec<[u32; 3]>,
    /// The work's own.
    vertices: Vec<(u32, u32)>,
    pairs: Vec<(u32, u32)>,
}

/// What a thread needs to shade vertices.
struct Shading {
    inputs: Vec<Aligned>,
    outputs: Vec<Aligned>,
    system: Vec<Aligned>,
    scratch: Vec<u8>,
}

impl Chunk {
    /// Primitives `range` of the draw, counted over all its instances, for a
    /// grid of `grid` columns and rows.
    ///
    /// # Safety
    /// The buffers of the drawing are valid.
    pub unsafe fn run(&mut self, p: &Plan, asm: &Assembly, range: Range<u64>, grid: [i32; 2]) {
        self.out.clear();
        self.prims.clear();
        self.vertices.clear();
        self.corners.clear();
        self.pairs.clear();
        self.counts = Counts::default();
        let per = asm.primitives as u64;
        // SAFETY: the caller's promise.
        unsafe {
            self.collect(p, asm, range.clone());
            self.shade(p);
        }
        let mut poly = Vec::new();
        let mut next = Vec::new();
        for (i, n) in range.enumerate() {
            let id = (n % per) as u32;
            self.build(p, id, i, &mut poly, &mut next);
        }
        self.sort(p, grid);
    }

    /// One number of a vertex; from nowhere it is 0.
    #[inline(always)]
    pub fn word(&self, p: &Plan, vertex: u32, from: Option<usize>) -> u32 {
        from.map_or(0, |c| self.out[vertex as usize * p.stride + c])
    }

    /// Finds the vertices the primitives use, each once.
    unsafe fn collect(&mut self, p: &Plan, asm: &Assembly, range: Range<u64>) {
        let per = asm.primitives as u64;
        // A vertex, its instance and its place; a place beyond the list: empty.
        let size = ((range.end - range.start) as usize * 3).next_power_of_two().min(REMEMBERED);
        let mut seen = vec![(0, 0, u32::MAX); size];
        for n in range {
            let (instance, primitive) = ((n / per) as u32, (n % per) as u32);
            let places = asm.places(primitive);
            let [a, b, c] = places.map(|place| {
                // SAFETY: the caller's promise.
                let vertex = unsafe { index(p, place) };
                let memory = &mut seen[vertex as usize & (size - 1)];
                if (memory.0, memory.1) != (vertex, instance) || memory.2 == u32::MAX {
                    *memory = (vertex, instance, self.vertices.len() as u32);
                    self.vertices.push((vertex, instance));
                }
                memory.2
            });
            let line = matches!(p.d.state.topology, Topology::Lines | Topology::LineStrip);
            self.corners.push([a, b, if line { a } else { c }]);
        }
        self.counts.statistics[stat::VERTEX_RUNS] = self.vertices.len() as u64;
    }

    unsafe fn shade(&mut self, p: &Plan) {
        let shader = &p.d.state.vertex;
        let mut s = Shading {
            inputs: vec![Aligned::default(); p.vertex_inputs],
            outputs: vec![Aligned::default(); p.stride],
            system: vec![Aligned::default(); SYSTEM_VALUES],
            scratch: vec![0; shader.scratch as usize * LANES],
        };
        self.out.resize(self.vertices.len() * p.stride, 0);
        for (group, out) in self.vertices.chunks(LANES).zip(self.out.chunks_mut(LANES * p.stride)) {
            for (l, &(vertex, instance)) in group.iter().enumerate() {
                for f in &p.fetch {
                    // SAFETY: the caller's promise.
                    let v = unsafe { f.load(p, vertex, instance) };
                    for (c, v) in v.into_iter().enumerate() {
                        s.inputs[f.input + c].0[l] = v;
                    }
                }
                s.system[SysValue::VertexId as usize].0[l] = vertex;
                s.system[SysValue::InstanceId as usize].0[l] = instance;
                s.system[SysValue::LaneAlive as usize].0[l] = u32::MAX;
            }
            for o in &mut s.outputs {
                o.0 = [0; LANES];
            }
            let mut call = Call {
                live: (1 << group.len()) - 1,
                helpers: 0,
                killed: 0,
                reserved: 0,
                inputs: s.inputs.as_ptr().cast(),
                outputs: s.outputs.as_mut_ptr().cast(),
                system: s.system.as_ptr().cast(),
                root: p.d.root.as_ptr(),
                views: p.d.views,
                samplers: p.d.samplers,
                shared: core::ptr::null_mut(),
                scratch: s.scratch.as_mut_ptr(),
                stop: p.d.stop,
                ..Call::new(p.d.help)
            };
            // SAFETY: the buffers have the sizes the shader declares.
            unsafe { p.d.vertex.run(&mut call) };
            for (l, vertex) in out.chunks_mut(p.stride).enumerate() {
                for (to, from) in vertex.iter_mut().zip(&s.outputs) {
                    *to = from.0[l];
                }
            }
        }
    }

    /// Gives a primitive vertices of its own that say, at `weights`, how much
    /// of each corner they are: all of one. Cutting and setting up treat that
    /// like any other output.
    fn own(&mut self, p: &Plan, source: usize, weights: usize) {
        for (i, corner) in self.corners[source].iter_mut().enumerate() {
            let from = *corner as usize * p.stride;
            *corner = (self.out.len() / p.stride) as u32;
            self.out.extend_from_within(from..from + p.stride);
            let new = self.out.len() - p.stride + weights;
            self.out[new + i] = 1f32.to_bits();
            self.out[new + 3 + i] = 1f32.to_bits();
        }
    }

    /// Clips primitive `source` of the chunk and sets up what is left of it.
    fn build(&mut self, p: &Plan, id: u32, source: usize, poly: &mut Vec<Corner>, next: &mut Vec<Corner>) {
        let state = p.d.state;
        let mut corners = self.corners[source];
        let word = |from: Option<usize>| self.word(p, corners[0], from);
        // A layer or a viewport that does not exist: the first.
        let within = |v: u32, n: u32| if v < n { v } else { 0 };
        let view_index = within(word(p.viewport), p.views.len() as u32);
        let layer = within(word(p.layer), p.layers);
        let Some(view) = p.views.get(view_index as usize) else { return };
        let sides = match state.topology {
            Topology::Points => 1,
            Topology::Lines | Topology::LineStrip => 2,
            _ => 3,
        };
        self.counts.statistics[stat::CLIP_IN] += 1;
        let left = clip::check(p, state, view, &self.out, &corners[..sides]);
        let planes = match left {
            Left::Nothing => return,
            Left::Whole => 0,
            Left::Cut(planes) => planes,
        };
        if let Some(weights) = p.weights {
            self.own(p, source, weights);
            corners = self.corners[source];
        }
        let o = Origin { view: view_index, layer, id, flat: corners[0], source: source as u32 };
        let plain = Facing { front: true, bias: 0.0 };
        match sides {
            1 => {
                // A point is not cut: it is there or it is not.
                if planes == 0 {
                    self.counts.statistics[stat::CLIP_OUT] += 1;
                    self.prims.extend(setup::square(p, view, &self.out, corners[0], o));
                }
            }
            2 => {
                if let Some(ends) = clip::line(p, view, &mut self.out, planes, [corners[0], corners[1]]) {
                    self.counts.statistics[stat::CLIP_OUT] += 1;
                    self.line(p, ends, o, plain);
                }
            }
            _ => {
                poly.clear();
                poly.extend(corners.map(|vertex| Corner { vertex, edge: true }));
                clip::polygon(p, view, &mut self.out, planes, poly, next);
                let mut face = None;
                for i in 1..poly.len().max(1) - 1 {
                    self.counts.statistics[stat::CLIP_OUT] += 1;
                    let t = [poly[0].vertex, poly[i].vertex, poly[i + 1].vertex];
                    let Some(f) = setup::facing(p, view, &self.out, t) else { continue };
                    face = face.or(Some(f));
                    if !state.raster.wire {
                        self.prims.extend(setup::triangle(p, view, &self.out, t, o, f));
                    }
                }
                if let (true, Some(f)) = (state.raster.wire, face) {
                    for i in 0..poly.len() {
                        if poly[i].edge {
                            self.line(p, [poly[i].vertex, poly[(i + 1) % poly.len()].vertex], o, f);
                        }
                    }
                }
            }
        }
    }

    fn line(&mut self, p: &Plan, ends: [u32; 2], o: Origin, f: Facing) {
        let view = &p.views[o.view as usize];
        if p.samples == 1 {
            self.prims.extend(setup::line(p, view, &self.out, ends, o, f));
        } else if let Some([a, b, c, d]) = setup::thick(p, view, &mut self.out, ends) {
            self.prims.extend(setup::triangle(p, view, &self.out, [a, b, c], o, f));
            self.prims.extend(setup::triangle(p, view, &self.out, [a, c, d], o, f));
        }
    }

    /// Sorts the primitives into bins, keeping their order in each.
    fn sort(&mut self, p: &Plan, [columns, rows]: [i32; 2]) {
        for (i, prim) in self.prims.iter().enumerate() {
            let [x0, y0, x1, y1] = bins(prim);
            let many = (x1 - x0) > 1 || (y1 - y0) > 1;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if !many || cover::touches(p, prim, x * cover::BIN, y * cover::BIN) {
                        self.pairs.push(((y * columns + x) as u32, i as u32));
                    }
                }
            }
        }
        let count = (columns * rows) as usize;
        self.starts.clear();
        self.starts.resize(count + 1, 0);
        for &(bin, _) in &self.pairs {
            self.starts[bin as usize + 1] += 1;
        }
        for i in 0..count {
            self.starts[i + 1] += self.starts[i];
        }
        self.items.clear();
        self.items.resize(self.pairs.len(), 0);
        // `starts[i]` walks to the end of its bin, which is where the next
        // one began; moved up by one place it is right again.
        for &(bin, prim) in &self.pairs {
            let at = &mut self.starts[bin as usize];
            self.items[*at as usize] = prim;
            *at += 1;
        }
        self.starts.rotate_right(1);
        self.starts[0] = 0;
    }
}
