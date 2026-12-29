//! Draws and dispatches.

use super::recorder::Recorder;
use super::state::{State, part};
use crate::resource::Buffer as Bytes;
use alloc::sync::Arc;
use opos_d3d_abi::Held;
use opos_d3d_abi::d3d11::*;
use opos_gputypes::shader::Stage;
use opos_gputypes::{Buffer, Command, IndirectArg, Use};

/// Parts that only a dispatch looks at.
const COMPUTE: u64 = part::of(Stage::Compute, part::SHADER | part::CONSTANTS | part::VIEWS | part::SAMPLERS) | part::COMPUTE_ACCESS;
/// Groups on a side of one dispatch.
const GROUPS: u32 = 65535;

/// What a draw takes its vertices from, and how many.
#[derive(Clone)]
pub enum Draw {
    Vertices { count: u32, instances: u32, first: u32, first_instance: u32 },
    Indexed { count: u32, instances: u32, first: u32, base: i32, first_instance: u32 },
    /// The numbers are in a buffer.
    Indirect { args: Held<Bytes>, offset: u32, indexed: bool },
}

impl Recorder {
    /// The arguments of an indirect command; None: they are not there.
    fn arguments(&mut self, args: &Bytes, offset: u32, words: u64) -> Option<Buffer> {
        let there = args.desc.MiscFlags & D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS != 0 && offset.is_multiple_of(4) && u64::from(offset) + words * 4 <= u64::from(args.desc.ByteWidth);
        there.then(|| {
            let place = self.read(args, Use::Indirect).buffer;
            Buffer { offset: place.offset + u64::from(offset), size: words * 4, ..place }
        })
    }

    pub fn draw(&mut self, state: &mut State, draw: &Draw) {
        match draw {
            Draw::Vertices { count: 0, .. } | Draw::Vertices { instances: 0, .. } | Draw::Indexed { count: 0, .. } | Draw::Indexed { instances: 0, .. } => return,
            _ if state.viewports.is_empty() => return,
            _ => {}
        }
        // Even the pipeline is another one without targets of its own.
        let changed = (state.changed | self.dirty) & !COMPUTE;
        (state.changed, self.dirty) = (state.changed & COMPUTE, self.dirty & COMPUTE);
        if self.prepared(state, draw, changed).is_none() {
            self.dirty |= changed;
        }
    }

    /// None: nothing is drawn, and what changed still is to be set.
    fn prepared(&mut self, state: &State, draw: &Draw, changed: u64) -> Option<()> {
        self.predicated(state);
        let changed = changed | self.dirty & !COMPUTE;
        self.dirty &= COMPUTE;
        let drawn = self.graphics(state, changed)?;
        let shaders: alloc::vec::Vec<_> = super::bind::DRAWING.into_iter().zip(&drawn.ready).filter_map(|(stage, ready)| Some((&**state.stage(stage).shader.as_ref()?, ready.as_ref()?))).collect();
        let again = self.between[super::hazard::GRAPHICS];
        self.shaders(state, &shaders, changed).ok()?;
        let indexed = matches!(draw, Draw::Indexed { .. } | Draw::Indirect { indexed: true, .. });
        // Without indices these stay to be set.
        let left = changed & if indexed { 0 } else { part::INDICES };
        self.assembler(state, drawn.slots, indexed, changed, again);
        let command = match *draw {
            Draw::Vertices { count, instances, first, first_instance } => Command::Draw { vertices: count, instances, first, first_instance },
            Draw::Indexed { count, instances, first, base, first_instance } => Command::DrawIndexed { indices: count, instances, first, base, first_instance },
            Draw::Indirect { ref args, offset, indexed } => {
                let (last, words) = if indexed { (IndirectArg::DrawIndexed, 5) } else { (IndirectArg::Draw, 4) };
                Command::Indirect { layout: Arc::new([last]), args: self.arguments(args, offset, words)?, stride: 0, most: 1, counter: None }
            }
        };
        self.output(state, changed, again);
        self.dirty |= left;
        self.resume_queries();
        self.push(command);
        self.pace();
        Some(())
    }

    pub fn dispatch(&mut self, state: &mut State, groups: [u32; 3]) {
        if groups.iter().all(|g| (1..=GROUPS).contains(g)) {
            self.dispatched(state, |_| Some(Command::Dispatch { groups }));
        }
    }

    pub fn dispatch_indirect(&mut self, state: &mut State, args: &Bytes, offset: u32) {
        self.dispatched(state, |rec| Some(Command::Indirect { layout: Arc::new([IndirectArg::Dispatch]), args: rec.arguments(args, offset, 3)?, stride: 0, most: 1, counter: None }));
    }

    fn dispatched(&mut self, state: &mut State, command: impl FnOnce(&mut Recorder) -> Option<Command>) {
        self.predicated(state);
        let changed = (state.changed | self.dirty) & COMPUTE;
        (state.changed, self.dirty) = (state.changed & !COMPUTE, self.dirty & !COMPUTE);
        let run = || {
            let ready = self.compute(state, changed)?;
            let shader = state.stage(Stage::Compute).shader.as_ref()?;
            self.shaders(state, &[(shader, &ready)], changed).ok()?;
            let command = command(self)?;
            self.resume_queries();
            self.push(command);
            Some(())
        };
        if run().is_none() {
            self.dirty |= changed;
            return;
        }
        // What it stored to may be what a draw reads.
        self.between[super::hazard::GRAPHICS] = true;
        self.pace();
    }
}
