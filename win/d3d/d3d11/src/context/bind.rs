//! From what is bound to root words and tables (`binding.rs`), and to the
//! commands for vertices, targets and the like. Only what changed is written.

use super::hazard::{COMPUTE, GRAPHICS};
use super::pipeline::Drawn;
use super::recorder::Recorder;
use super::state::{Bound, Constants, State, part};
use crate::binding::{NEAR, WORDS, base, word, zero};
use crate::memory::Place;
use crate::resource::{Buffer as Bytes, Resource};
use crate::shader::Shader;
use crate::view::{Look, Parts};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_abi::d3d11::*;
use opos_d3d_common::{Gpu, Ready};
use opos_gputypes::front::{Class, Kind};
use opos_gputypes::shader::Stage;
use opos_gputypes::*;

/// Behind the last word that a pipeline's shaders have.
const ROOT: usize = zero(Stage::Pixel) as usize + 1;
/// What a constant buffer can have at most.
const CONSTANTS: u64 = D3D11_REQ_CONSTANT_BUFFER_ELEMENT_COUNT as u64 * 16;
/// As far as a scissor goes that is not there.
const FAR: i32 = 1 << 15;

const DIMENSIONS: [Dimension; 4] = [Dimension::D1, Dimension::D2, Dimension::D3, Dimension::Cube];
/// The stages in front of a rasterizer, and the one behind.
pub const DRAWING: [Stage; 5] = [Stage::Vertex, Stage::Hull, Stage::Domain, Stage::Geometry, Stage::Pixel];

/// What the list has been told, and what stands in for what is not bound.
pub struct Set {
    /// Of graphics and of compute.
    root: [[u32; ROOT]; 2],
    /// The root's words are somebody else's.
    foreign: [bool; 2],
    heaps: [u64; 2],
    pub drawn: Option<Drawn>,
    pub computes: Option<Arc<Ready>>,
    /// Nothing but zeros, as many as a shader can read.
    zeros: Buffer,
    nulls: [[u8; VIEW_BYTES]; 4],
    usual: [u8; SAMPLER_BYTES],
}

impl Set {
    pub fn new(gpu: &Gpu) -> Result<Set, Error> {
        let linear = Filter::Linear;
        let usual = SamplerDesc { min: linear, mag: linear, mip: linear, anisotropy: 1, wrap: [Wrap::Clamp; 3], bias: 0.0, min_lod: -1000.0, max_lod: 1000.0, compare: None, border: [0.0; 4] };
        let mut nulls = [[0; VIEW_BYTES]; 4];
        for (null, dimension) in nulls.iter_mut().zip(DIMENSIONS) {
            *null = gpu.device.pack_view(&ViewDesc::Null(dimension))?;
        }
        Ok(Set { root: [[0; ROOT]; 2], foreign: [false; 2], heaps: [0; 2], drawn: None, computes: None, zeros: gpu.pool.buffer(CONSTANTS)?, nulls, usual: gpu.device.pack_sampler(&usual)? })
    }

    /// A new list has zeros in its roots, and nothing else.
    pub fn begin(&mut self) {
        self.forget();
        self.foreign = [false; 2];
    }

    /// Somebody else has set what we would.
    pub fn forget(&mut self) {
        (self.root, self.foreign, self.heaps) = ([[0; ROOT]; 2], [true; 2], [0; 2]);
        (self.drawn, self.computes) = (None, None);
    }
}

/// A buffer's address in the GPU's memory.
pub fn address(b: &Buffer) -> u64 {
    b.memory.address + b.offset
}

/// The dimension that a shader sees a register as.
fn dimension(shader: &Shader, register: u32) -> Dimension {
    let declared = shader.facts().resources.iter().find(|r| r.class == Class::View && (r.first..r.first.saturating_add(r.count)).contains(&register));
    match declared.map(|r| r.kind) {
        Some(Kind::Texture { dimension, .. }) => dimension,
        _ => Dimension::D1,
    }
}

/// Only what the processor writes into has no barriers: a copy into it brings
/// its own ([`Recorder::fed`]).
fn tracked(buffer: &Bytes) -> bool {
    !matches!(buffer.desc.Usage, D3D11_USAGE_DYNAMIC | D3D11_USAGE_IMMUTABLE)
}

impl Recorder {
    /// Writes root words that differ from what the list has.
    fn words(&mut self, compute: bool, first: u32, words: &[u32]) {
        let which = usize::from(compute);
        if core::mem::take(&mut self.set.foreign[which]) {
            // All of them once: the word that is always 0 too.
            self.list.root(compute, 0, &[0; ROOT]);
        }
        let there = &mut self.set.root[which][first as usize..][..words.len()];
        if *there != *words {
            there.copy_from_slice(words);
            self.list.root(compute, first, words);
        }
    }

    /// A buffer of a program's as this command reads it.
    pub fn read(&mut self, buffer: &Bytes, to: Use) -> Place {
        let (_, place) = buffer.now();
        self.uses(&place.hold);
        if tracked(buffer) {
            self.tracker.buffer(&mut self.list, &place.buffer, to);
        }
        place
    }

    /// Where a shader finds `bytes` bytes of constants; behind the end of what
    /// is bound they are 0.
    fn constants(&mut self, bound: Option<&Constants>, bytes: u32) -> Buffer {
        let Some(c) = bound else { return self.set.zeros.clone() };
        let place = self.read(&c.buffer, Use::Constant);
        let first = u64::from(c.first) * 16;
        let there = place.buffer.size.saturating_sub(first).min(u64::from(c.count) * 16);
        if there == 0 {
            return self.set.zeros.clone();
        }
        let own = Buffer { offset: place.buffer.offset + first, size: there, ..place.buffer };
        let bytes = u64::from(bytes).min(CONSTANTS);
        if there >= bytes {
            return own;
        }
        // Zeros behind a copy: what lies there in truth is somebody else's.
        let Ok(slice) = self.ring.take(bytes, 256) else { return self.set.zeros.clone() };
        // SAFETY: new memory of that size.
        unsafe { slice.cpu.write_bytes(0, bytes as usize) };
        let head = Buffer { size: there, ..slice.buffer.clone() };
        let (_, list, tracker) = self.copies();
        tracker.buffer(list, &own, Use::CopyFrom);
        tracker.buffer(list, &head, Use::CopyTo);
        list.push(Command::CopyBuffer { from: own, to: head.clone() });
        tracker.buffer(list, &head, Use::Constant);
        slice.buffer
    }

    /// Barriers for what a view shows, and its memory kept.
    pub fn look(&mut self, resource: &Resource, look: &Look, to: Use) {
        match resource {
            Resource::Buffer(b) if to == Use::Storage => {
                let (_, place) = b.now();
                self.bytes(&place.buffer, &place.hold, to);
            }
            Resource::Buffer(b) => _ = self.read(b, to),
            Resource::Texture(t) => {
                let Parts { mips, layers, .. } = look.parts();
                if let Some(picture) = t.now().picture {
                    self.picture(&picture, mips, layers, to);
                }
            }
        }
    }

    /// Room for the tables of these shaders, and the heaps in the list. True:
    /// all tables have to be written again.
    fn heaps(&mut self, shaders: &[&Shader], storage: usize) -> Result<bool, Error> {
        let sum = |of: fn(&Shader) -> usize| shaders.iter().map(|s| of(s)).sum::<usize>();
        let gpu = self.device.gpu.clone();
        let new = self.views.room(&gpu.device, sum(|s| s.registers.views.len() + s.registers.far.len()) + storage)?;
        let other = self.samplers.room(&gpu.device, sum(|s| s.registers.samplers.len()))?;
        let heaps = [self.views.address(), self.samplers.address()];
        if self.set.heaps != heaps {
            self.set.heaps = heaps;
            self.push(Command::Heaps { views: heaps[0], samplers: heaps[1] });
        }
        Ok(new || other)
    }

    /// Has a stage's shader find what is bound. `changed`: of the four parts.
    fn stage(&mut self, bound: &Bound, shader: &Shader, ready: &Ready, changed: u64) -> Result<(), Error> {
        let compute = shader.stage == Stage::Compute;
        let first = base(shader.stage);
        let r = &shader.registers;
        let mut words: [u32; WORDS as usize] = self.set.root[usize::from(compute)][first as usize..][..WORDS as usize].try_into().expect("so many");
        let mut put = |at: u32, address: u64| words[at as usize..][..2].copy_from_slice(&[address as u32, (address >> 32) as u32]);
        put(word::DATA, ready.data.as_ref().map_or_else(|| address(&self.set.zeros), address));
        if changed & part::CONSTANTS != 0 {
            for at in 0..NEAR {
                let bytes = r.near[at as usize];
                let buffer = if bytes == 0 { self.set.zeros.clone() } else { self.constants(bound.constants.get(at), bytes) };
                put(word::CONSTANTS + 2 * at, address(&buffer));
            }
        }
        if changed & part::VIEWS != 0 || changed & part::CONSTANTS != 0 && !r.far.is_empty() {
            let mut table = Vec::with_capacity(r.views.len() + r.far.len());
            for &register in &r.views {
                table.push(match bound.views.get(register) {
                    Some(view) => view.bytes()?,
                    None => self.set.nulls[dimension(shader, register) as usize],
                });
            }
            for &(register, bytes) in &r.far {
                let buffer = self.constants(bound.constants.get(register), bytes);
                table.push(self.device.gpu.device.pack_view(&ViewDesc::Buffer { buffer, stride: 0, format: Format::Unknown, write: false, counter: None })?);
            }
            words[word::VIEWS as usize] = self.views.write(table.into_iter());
        }
        if changed & part::SAMPLERS != 0 {
            let entry = |&register| bound.samplers.get(register).map_or(Ok(self.set.usual), |s| s.bytes());
            let table = r.samplers.iter().map(entry).collect::<Result<Vec<_>, _>>()?;
            words[word::SAMPLERS as usize] = self.samplers.write(table.into_iter());
        }
        self.words(compute, first, &words);
        Ok(())
    }

    /// The barriers of what a stage reads.
    fn stage_reads(&mut self, bound: &Bound, shader: &Shader) {
        for view in shader.registers.views.iter().filter_map(|&at| bound.views.get(at)) {
            self.look(&view.resource, &view.look, Use::Sampled);
        }
        let near = (0..NEAR).filter(|&at| shader.registers.near[at as usize] != 0);
        for c in near.chain(shader.registers.far.iter().map(|(at, _)| *at)).filter_map(|at| bound.constants.get(at)) {
            self.read(&c.buffer, Use::Constant);
        }
    }

    /// The table of the storage that a shader names, and its barriers.
    fn storage(&mut self, state: &State, which: usize, shader: &Shader, changed: bool) -> Result<(), Error> {
        let views: Vec<_> = shader.registers.access.iter().map(|&at| state.access[which].get(at)).collect();
        if changed {
            let bytes = |view: &Option<&Held<_>>| view.map_or(Ok(self.set.nulls[Dimension::D2 as usize]), |v: &Held<crate::view::AccessView>| v.bytes());
            let table = views.iter().map(bytes).collect::<Result<Vec<_>, _>>()?;
            let at = self.views.write(table.into_iter());
            self.words(shader.stage == Stage::Compute, base(shader.stage) + word::ACCESS, &[at]);
        }
        for view in views.into_iter().flatten() {
            self.look(&view.resource, &view.look, Use::Storage);
            if let Some(counter) = &view.counter {
                self.bytes(&counter.buffer, &counter.hold, Use::Storage);
            }
        }
        Ok(())
    }

    /// Everything that `shaders` find through the root. Storage first, then
    /// what is read: the order that the barriers want.
    pub fn shaders(&mut self, state: &State, shaders: &[(&Shader, &Arc<Ready>)], mut changed: u64) -> Result<(), Error> {
        let compute = shaders.iter().any(|(s, _)| s.stage == Stage::Compute);
        let (which, bit) = if compute { (COMPUTE, part::COMPUTE_ACCESS) } else { (GRAPHICS, part::ACCESS) };
        let storage: usize = shaders.iter().map(|(s, _)| s.registers.access.len()).sum();
        let all: Vec<&Shader> = shaders.iter().map(|(s, _)| *s).collect();
        if self.heaps(&all, storage)? {
            changed |= part::ALL;
        }
        let between = core::mem::take(&mut self.between[which]);
        if storage > 0 {
            self.tracker.storage(&mut self.list);
        }
        for (shader, _) in shaders.iter().filter(|(s, _)| !s.registers.access.is_empty()) {
            self.storage(state, which, shader, changed & bit != 0)?;
        }
        for (shader, ready) in shaders {
            let own = changed >> (4 * shader.stage as u32) & 15;
            // Another shader has its tables in another order.
            let own = if own & part::SHADER != 0 { 15 } else { own };
            let bound = state.stage(shader.stage);
            if own != 0 {
                self.stage(bound, shader, ready, own)?;
            }
            // Storage may be anything that was read before.
            if own & (part::VIEWS | part::CONSTANTS) != 0 || between || storage > 0 {
                self.stage_reads(bound, shader);
            }
        }
        // A copy that padded constants is over before the draw.
        self.between[which] = false;
        Ok(())
    }

    /// Vertices and indices.
    pub fn assembler(&mut self, state: &State, slots: u32, indexed: bool, changed: u64, again: bool) {
        if changed & part::VERTICES != 0 || again {
            for at in (0..32).filter(|at| slots >> at & 1 != 0) {
                let command = match state.vertices.get(at) {
                    Some(v) => match &v.buffer {
                        Some(buffer) => {
                            let place = self.read(buffer, Use::Vertex).buffer;
                            let size = place.size.saturating_sub(v.offset.into()) as u32;
                            let from = if size == 0 { 0 } else { address(&place) + u64::from(v.offset) };
                            Command::Vertices { slot: at, address: from, size, stride: v.stride }
                        }
                        None => Command::Vertices { slot: at, address: 0, size: 0, stride: 0 },
                    },
                    None => Command::Vertices { slot: at, address: 0, size: 0, stride: 0 },
                };
                if changed & part::VERTICES != 0 {
                    self.push(command);
                }
            }
        }
        if indexed && (changed & part::INDICES != 0 || again) {
            let i = &state.indices;
            let wide = i.format == opos_d3d_abi::dxgi::DXGI_FORMAT_R32_UINT;
            let bytes = if wide { 4 } else { 2 };
            let (mut from, mut size) = (0, 0);
            if let Some(buffer) = &i.buffer {
                let place = self.read(buffer, Use::Index).buffer;
                size = place.size.saturating_sub(i.offset.into()) / bytes * bytes;
                from = if size == 0 { 0 } else { address(&place) + u64::from(i.offset) };
            }
            if changed & part::INDICES != 0 {
                self.push(Command::Indices { address: from, size: size as u32, wide });
            }
        }
    }

    /// What is drawn into, and where.
    pub fn output(&mut self, state: &State, changed: u64, again: bool) {
        let drawn = self.set.drawn.as_ref().map(|d| (d.targets, d.depth));
        let (targets, depth_use) = drawn.unwrap_or_default();
        if changed & part::TARGETS != 0 || again {
            let mut color = vec![None; targets];
            for (at, view) in state.targets.iter().filter(|(at, _)| (*at as usize) < targets) {
                self.look(&view.resource, &view.look, Use::Target);
                color[at as usize] = view.look.attachment(&view.resource);
            }
            let depth = state.target_depth.as_ref().and_then(|view| view.look.attachment(&view.resource));
            if changed & part::TARGETS != 0 {
                self.push(Command::Targets { color, depth });
            }
        }
        // Whether depth is written changes with the pipeline.
        if let (Some(view), Some(to)) = (&state.target_depth, depth_use)
            && (changed & (part::TARGETS | part::DEPTH) != 0 || again)
        {
            self.look(&view.resource, &view.look, to);
        }
        if changed & part::VIEWPORTS != 0 {
            let of = |v: &D3D11_VIEWPORT| Viewport { x: v.TopLeftX, y: v.TopLeftY, width: v.Width, height: v.Height, near: v.MinDepth, far: v.MaxDepth };
            self.push(Command::Viewports(state.viewports.iter().map(of).collect()));
        }
        if changed & (part::VIEWPORTS | part::SCISSORS | part::RASTER) != 0 {
            let cuts = state.raster.as_ref().is_some_and(|r| r.scissor);
            let of = |at: usize| match state.scissors.get(at) {
                _ if !cuts => [0, 0, FAR, FAR],
                // Turned inside out, it lets nothing through.
                Some(r) => [r.left, r.top, r.right.max(r.left), r.bottom.max(r.top)],
                None => [0; 4],
            };
            self.push(Command::Scissors((0..state.viewports.len()).map(of).collect()));
        }
        if changed & part::FACTOR != 0 {
            self.push(Command::BlendConstant(state.factor));
        }
        if changed & part::REFERENCE != 0 {
            self.push(Command::StencilRef(state.reference as u8));
        }
    }
}
