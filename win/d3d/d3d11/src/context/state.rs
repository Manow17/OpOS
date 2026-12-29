//! Everything that is bound to a context: what `Get` shows, what a draw takes,
//! what a command list ends and begins with.
//!
//! Whoever changes something sets its bit in [`State::changed`]. The immediate
//! context writes those parts again before a draw, a deferred one copies them
//! into its stream.

use super::slots::{Same, Slots};
use crate::layout::InputLayout;
use crate::query::Query;
use crate::resource::{Buffer, Resource};
use crate::shader::Shader;
use crate::state::{BlendState, DepthState, RasterState, SamplerState};
use crate::view::{AccessView, DepthView, RenderView, ShaderView};
use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::windows::RECT;
use opos_d3d_abi::{Held, Object};
use opos_gputypes::shader::Stage;

/// Bits of [`State::changed`].
pub mod part {
    use opos_gputypes::shader::Stage;

    /// These four are a stage's, and come with [`of`].
    pub const SHADER: u64 = 1;
    pub const CONSTANTS: u64 = 2;
    pub const VIEWS: u64 = 4;
    pub const SAMPLERS: u64 = 8;
    pub const fn of(stage: Stage, parts: u64) -> u64 {
        parts << (4 * stage as u32)
    }
    /// The same of all stages.
    pub const fn each(parts: u64) -> u64 {
        parts * 0x11_1111
    }
    pub const LAYOUT: u64 = 1 << 24;
    pub const VERTICES: u64 = 1 << 25;
    pub const INDICES: u64 = 1 << 26;
    pub const TOPOLOGY: u64 = 1 << 27;
    pub const RASTER: u64 = 1 << 28;
    pub const VIEWPORTS: u64 = 1 << 29;
    pub const SCISSORS: u64 = 1 << 30;
    pub const BLEND: u64 = 1 << 31;
    /// The blend factors.
    pub const FACTOR: u64 = 1 << 32;
    pub const DEPTH: u64 = 1 << 33;
    /// The stencil reference.
    pub const REFERENCE: u64 = 1 << 34;
    pub const TARGETS: u64 = 1 << 35;
    /// Storage views of the pixel shader (of all graphics), and of compute.
    pub const ACCESS: u64 = 1 << 36;
    pub const COMPUTE_ACCESS: u64 = 1 << 37;
    pub const STREAMS: u64 = 1 << 38;
    pub const PREDICATE: u64 = 1 << 39;
    pub const ALL: u64 = (1 << 40) - 1;
}

/// A constant buffer, or a window of one: in constants of 16 bytes.
#[derive(Clone)]
pub struct Constants {
    pub buffer: Held<Buffer>,
    pub first: u32,
    pub count: u32,
}

impl Same for Constants {
    fn same(&self, other: &Constants) -> bool {
        self.buffer.same(&other.buffer) && (self.first, self.count) == (other.first, other.count)
    }
}

/// A place for vertices. Numbers stay without a buffer, and `Get` shows them.
#[derive(Clone)]
pub struct Vertices {
    pub buffer: Option<Held<Buffer>>,
    pub stride: u32,
    pub offset: u32,
}

impl Same for Vertices {
    fn same(&self, other: &Vertices) -> bool {
        self.buffer.same(&other.buffer) && (self.stride, self.offset) == (other.stride, other.offset)
    }
}

#[derive(Clone, Default)]
pub struct Indices {
    pub buffer: Option<Held<Buffer>>,
    /// DXGI's number, whatever the program said.
    pub format: u32,
    pub offset: u32,
}

/// What is bound to one stage.
#[derive(Clone, Default)]
pub struct Bound {
    pub shader: Option<Held<Shader>>,
    pub constants: Slots<Constants, { D3D11_COMMONSHADER_CONSTANT_BUFFER_API_SLOT_COUNT as usize }>,
    pub views: Slots<Held<ShaderView>, { D3D11_COMMONSHADER_INPUT_RESOURCE_SLOT_COUNT as usize }>,
    pub samplers: Slots<Held<SamplerState>, { D3D11_COMMONSHADER_SAMPLER_SLOT_COUNT as usize }>,
}

pub type Accesses = Slots<Held<AccessView>, { D3D11_1_UAV_SLOT_COUNT as usize }>;

#[derive(Clone)]
pub struct State {
    pub changed: u64,
    /// By `Stage`'s numbers.
    stages: [Bound; 6],
    pub layout: Option<Held<InputLayout>>,
    pub vertices: Slots<Vertices, { D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT as usize }>,
    pub indices: Indices,
    pub topology: D3D_PRIMITIVE_TOPOLOGY,
    pub raster: Option<Held<RasterState>>,
    pub viewports: Vec<D3D11_VIEWPORT>,
    pub scissors: Vec<RECT>,
    pub blend: Option<Held<BlendState>>,
    pub factor: [f32; 4],
    pub mask: u32,
    pub depth: Option<Held<DepthState>>,
    pub reference: u32,
    pub targets: Slots<Held<RenderView>, { D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT as usize }>,
    pub target_depth: Option<Held<DepthView>>,
    /// Of graphics and of compute.
    pub access: [Accesses; 2],
    /// Where stream output goes. From which byte on is the buffer's matter.
    pub streams: [Option<Held<Buffer>>; D3D11_SO_BUFFER_SLOT_COUNT as usize],
    pub predicate: Option<Held<Query>>,
    pub predicate_value: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            changed: part::ALL,
            stages: Default::default(),
            layout: None,
            vertices: Slots::default(),
            indices: Indices::default(),
            topology: D3D_PRIMITIVE_TOPOLOGY_UNDEFINED,
            raster: None,
            viewports: Vec::new(),
            scissors: Vec::new(),
            blend: None,
            factor: [1.0; 4],
            mask: u32::MAX,
            depth: None,
            reference: 0,
            targets: Slots::default(),
            target_depth: None,
            access: Default::default(),
            streams: Default::default(),
            predicate: None,
            predicate_value: false,
        }
    }
}

/// Things for a row of slots, as a program or a command list gives them.
pub type Given<'a, T> = &'a mut dyn Iterator<Item = Option<T>>;

impl State {
    /// Another state takes this one's place, which comes back. As in Windows,
    /// slots for vertices behind the last buffer of both keep their numbers.
    pub fn replace(&mut self, mut new: State) -> State {
        let last = |state: &State| state.vertices.iter().filter(|(_, v)| v.buffer.is_some()).last().map_or(0, |(at, _)| at + 1);
        for at in last(self).max(last(&new))..D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT {
            new.vertices.set(at, self.vertices.get(at).cloned());
        }
        new.changed = part::ALL;
        core::mem::replace(self, new)
    }

    /// ClearState.
    pub fn clear(&mut self) {
        self.replace(State::default());
    }

    pub fn stage(&self, stage: Stage) -> &Bound {
        &self.stages[stage as usize]
    }

    pub(super) fn stages_mut(&mut self) -> &mut [Bound; 6] {
        &mut self.stages
    }

    /// Something was bound to a stage.
    fn mark(&mut self, stage: Stage, any: bool, parts: u64) {
        self.changed |= if any { part::of(stage, parts) } else { 0 };
    }

    pub fn set_shader(&mut self, stage: Stage, shader: Option<Held<Shader>>) {
        let there = &mut self.stages[stage as usize].shader;
        let other = !there.same(&shader);
        if other {
            *there = shader;
        }
        self.mark(stage, other, part::SHADER);
    }

    pub fn set_constants(&mut self, stage: Stage, first: u32, new: Given<Constants>) {
        let slots = &mut self.stages[stage as usize].constants;
        let any = (first..).zip(new).fold(false, |any, (at, new)| slots.set(at, new) | any);
        self.mark(stage, any, part::CONSTANTS);
    }

    pub fn set_samplers(&mut self, stage: Stage, first: u32, new: Given<Held<SamplerState>>) {
        let slots = &mut self.stages[stage as usize].samplers;
        let any = (first..).zip(new).fold(false, |any, (at, new)| slots.set(at, new) | any);
        self.mark(stage, any, part::SAMPLERS);
    }

    /// What is an output already stays one, and its view is not bound.
    pub fn set_views(&mut self, stage: Stage, first: u32, new: Given<Held<ShaderView>>) {
        let mut any = false;
        for (at, new) in (first..).zip(new) {
            let new = new.filter(|view| !self.writes(&view.resource, &view.look.parts()));
            any |= self.stages[stage as usize].views.set(at, new);
        }
        self.mark(stage, any, part::VIEWS);
    }

    pub fn set_vertices(&mut self, first: u32, new: Given<Vertices>) {
        for (at, new) in (first..).zip(new) {
            let new = new.map(|v| Vertices { buffer: v.buffer.filter(|b| !self.writes_buffer(b)), ..v });
            if self.vertices.set(at, new) {
                self.changed |= part::VERTICES;
            }
        }
    }

    pub fn set_indices(&mut self, new: Indices) {
        self.indices = Indices { buffer: new.buffer.filter(|b| !self.writes_buffer(b)), ..new };
        self.changed |= part::INDICES;
    }

    /// A buffer that shaders or the assembler read lies somewhere else now.
    /// `bind`: how it may be bound.
    pub fn moved(&mut self, bind: u32) {
        const READERS: [(u32, u64); 4] = [(D3D11_BIND_CONSTANT_BUFFER, part::each(part::CONSTANTS)), (D3D11_BIND_VERTEX_BUFFER, part::VERTICES), (D3D11_BIND_INDEX_BUFFER, part::INDICES), (D3D11_BIND_SHADER_RESOURCE, part::each(part::VIEWS))];
        self.changed |= READERS.iter().filter(|(bit, _)| bind & bit != 0).fold(0, |all, (_, parts)| all | parts);
    }

    /// How many views of a resource live only because they are bound here.
    pub fn views_of(&self, own: impl Fn(&Resource) -> bool) -> u32 {
        fn alone<T: Object>(view: &Held<T>) -> Option<usize> {
            (view.counts().refs.load(Ordering::Acquire) == 0).then_some(&raw const **view as usize)
        }
        let read = self.stages.iter().flat_map(|s| s.views.iter()).filter(|(_, v)| own(&v.resource)).filter_map(|(_, v)| alone(v));
        let stored = self.access.iter().flat_map(|a| a.iter()).filter(|(_, v)| own(&v.resource)).filter_map(|(_, v)| alone(v));
        let drawn = self.targets.iter().filter(|(_, v)| own(&v.resource)).filter_map(|(_, v)| alone(v));
        read.chain(stored).chain(drawn).collect::<BTreeSet<_>>().len() as u32
    }
}
