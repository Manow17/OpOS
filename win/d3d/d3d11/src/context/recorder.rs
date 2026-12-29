//! The immediate context's lists: one after another, each with its barriers,
//! and what they use kept until the GPU has passed them.
//!
//! Points are values of one fence. Everything recorded now belongs to
//! [`Recorder::point`], which its list will signal.

use super::bind::Set;
use super::heap::Tables;
use super::query::Open;
use super::state::part;
use crate::device::Device;
use crate::memory::{Hold, Picture};
use crate::resource::Upload;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_common::{Blit, Gpu, Ring, Tracker};
use opos_gpu::{Checks, Fence, List};
use opos_gputypes::backend::Purpose;
use opos_gputypes::*;
use opos_winabi::gpu::QUEUE_GRAPHICS;

/// Of the tables of views, and of samplers.
const VIEWS: u32 = 16 << 10;
const SAMPLERS: u32 = 2 << 10;
/// Blocks for what the processor writes for one list.
const BLOCK: u64 = 1 << 20;
/// A list with so many commands is submitted, however busy the GPU is; and
/// whether it is idle is asked once in so many.
const MOST: u32 = 4096;
const LOOK: u32 = 256;
/// Unit tests hold the lists to every rule.
const CHECKS: Checks = if cfg!(test) { Checks::Full } else { Checks::Safe };

/// What only lists refer to.
#[expect(dead_code, reason = "held, not read")]
pub enum Kept {
    Pipeline(Arc<dyn Pipeline>),
    Shader(Arc<opos_d3d_common::Ready>),
}

pub struct Recorder {
    pub device: Held<Device>,
    pub list: List,
    pub tracker: Tracker,
    pub blit: Blit,
    pub ring: Ring,
    pub views: Tables<VIEW_BYTES>,
    pub samplers: Tables<SAMPLER_BYTES>,
    fence: Fence,
    point: u64,
    /// Since the last list.
    commands: u32,
    kept: Vec<Kept>,
    waits: VecDeque<(u64, Vec<Kept>)>,
    /// What draws and dispatches have set in the list.
    pub set: Set,
    /// Parts of the state that the list does not have, or no longer.
    pub dirty: u64,
    /// A command list runs, whose places are used again when it runs again.
    pub playing: bool,
    /// Queries that have begun.
    pub open: Vec<Open>,
    /// What the list leaves out things by: a predicate, which end of it, and
    /// the answer to do so for.
    pub condition: Option<(usize, u64, bool)>,
    /// Something else used resources since the last draw, and since the last
    /// dispatch: what those read and write is looked at again.
    pub between: [bool; 2],
}

/// Within its memory, as the processor sees it.
pub fn pointer(buffer: &Buffer) -> *mut u8 {
    // SAFETY: a buffer lies inside its memory.
    unsafe { buffer.memory.cpu.add(buffer.offset as usize) }
}

fn new_list(gpu: &Gpu) -> List {
    gpu.device.list_with(QUEUE_GRAPHICS, opos_gpu::Hold::Nothing, CHECKS)
}

impl Recorder {
    pub fn new(device: &Device) -> Result<Recorder, Error> {
        let gpu = &device.gpu;
        Ok(Recorder {
            device: Held::of(device),
            list: new_list(gpu),
            tracker: Tracker::default(),
            blit: Blit::new(gpu),
            ring: Ring::new(&gpu.pool, BLOCK),
            views: Tables::new(Purpose::Views, VIEWS),
            samplers: Tables::new(Purpose::Samplers, SAMPLERS),
            fence: gpu.device.fence(0)?,
            point: 1,
            commands: 0,
            kept: Vec::new(),
            waits: VecDeque::new(),
            set: Set::new(gpu)?,
            dirty: part::ALL,
            playing: false,
            open: Vec::new(),
            condition: None,
            between: [true; 2],
        })
    }

    // -------------------------------------------- what lists use ----

    /// The list names this memory.
    pub fn uses(&self, hold: &Hold) {
        hold.uses(self.point);
    }

    pub fn keep(&mut self, kept: Kept) {
        self.kept.push(kept);
    }

    pub fn push(&mut self, command: Command) {
        self.commands += 1;
        self.list.push(command);
    }

    /// Something other than a draw or a dispatch is about to use resources.
    pub fn interrupt(&mut self) {
        self.commands += 1;
        self.between = [true; 2];
    }

    /// The list, its barriers and who blits. What a blit set is not the
    /// state's, so all of that is set again.
    pub fn blits(&mut self) -> (&mut Blit, &mut List, &mut Tracker) {
        self.pause_queries();
        self.interrupt();
        self.dirty = part::ALL;
        self.set.forget();
        (&mut self.blit, &mut self.list, &mut self.tracker)
    }

    /// As [`Recorder::blits`], for copies, which set nothing.
    pub fn copies(&mut self) -> (&mut Blit, &mut List, &mut Tracker) {
        self.interrupt();
        (&mut self.blit, &mut self.list, &mut self.tracker)
    }

    /// Before a command that only names a picture's parts.
    pub fn picture(&mut self, picture: &Picture, mips: [u32; 2], layers: [u32; 2], to: Use) {
        self.uses(&picture.hold);
        // A volume's slices are one.
        let layers = if picture.texture.desc.dimension == Dimension::D3 { [0, 1] } else { layers };
        self.tracker.texture(&mut self.list, &picture.texture, mips, layers, to);
    }

    pub fn bytes(&mut self, buffer: &Buffer, hold: &Hold, to: Use) {
        self.uses(hold);
        self.tracker.buffer(&mut self.list, buffer, to);
    }

    // -------------------------------------------------- the GPU ----

    /// Submits the list if there is something in it. `last`: another one
    /// behind it, that holds what it uses itself. The point after all that.
    pub fn submit(&mut self, last: Option<&mut dyn FnMut(&mut List)>) -> Result<u64, Error> {
        let uploads = core::mem::take(&mut *self.device.uploads.lock());
        if self.commands == 0 && uploads.is_empty() && last.is_none() {
            return Ok(self.point - 1);
        }
        self.pause_queries();
        self.condition = None;
        let gpu = self.device.gpu.clone();
        let first = (!uploads.is_empty()).then(|| self.first(&gpu, &uploads));
        let main = core::mem::replace(&mut self.list, new_list(&gpu));
        let last = last.map(|fill| {
            let mut list = gpu.device.list(QUEUE_GRAPHICS, opos_gpu::Hold::Everything);
            fill(&mut list);
            list
        });
        let mut wrong = None;
        let lists: Vec<_> = [first, Some(main), last].into_iter().flatten().filter_map(|list| list.finish().map_err(|e| wrong = Some(e)).ok()).collect();
        if cfg!(test) {
            assert_eq!(wrong, None, "a list against the rules");
        }
        let lists: Vec<_> = lists.iter().collect();
        let point = self.point;
        let give = |lists: &[&_]| gpu.direct.submit(lists, &[], &[(&self.fence, point)]);
        // A full queue has room once it is empty.
        let done = give(&lists).or_else(|_| {
            _ = self.fence.wait(point - 1, -1);
            give(&lists).or_else(|e| give(&[]).and(Err(e)))
        });
        self.ring.close(point);
        self.blit.close(point);
        self.views.close(point);
        self.samplers.close(point);
        self.waits.push_back((point, core::mem::take(&mut self.kept)));
        self.tracker.submitted();
        self.point += 1;
        self.commands = 0;
        self.dirty = part::ALL;
        self.between = [true; 2];
        self.set.begin();
        self.passed();
        done.and(wrong.map_or(Ok(()), Err)).map(|()| point)
    }

    /// New textures' contents, in front of all that uses them.
    fn first(&self, gpu: &Gpu, uploads: &[Upload]) -> List {
        let mut list = new_list(gpu);
        for Upload { from, to, parts } in uploads {
            self.uses(&from.hold);
            self.uses(&to.hold);
            let desc = &to.texture.desc;
            for (plane, subresource, rows) in parts {
                let (mip, layer) = (subresource % desc.mips, subresource / desc.mips);
                let [width, height, depth] = [desc.width, desc.height, desc.depth].map(|s| (s >> mip).max(1));
                let buffer = Buffer { offset: from.buffer.offset + rows.offset, size: from.buffer.size - rows.offset, ..from.buffer.clone() };
                let area = Area { x0: 0, y0: 0, z0: 0, x1: width, y1: height, z1: depth };
                list.push(Command::Upload { from: buffer, row: rows.row, slice: rows.slice, to: Part { texture: to.texture.clone(), mip, layer, plane: *plane }, area });
            }
        }
        list
    }

    /// Takes back what lists used that are over; the last such point.
    pub fn passed(&mut self) -> u64 {
        let value = self.fence.value();
        self.device.memory.reached(value);
        self.ring.reached(value);
        self.blit.reached(value);
        self.views.reached(value);
        self.samplers.reached(value);
        let over = self.waits.partition_point(|(point, _)| *point <= value);
        self.waits.drain(..over);
        value
    }

    /// After a draw or a dispatch: a list that has become long goes, and any
    /// one if the GPU has nothing to do.
    pub fn pace(&mut self) {
        if self.commands >= MOST || self.commands.is_multiple_of(LOOK) && self.fence.value() + 1 == self.point {
            _ = self.submit(None);
        }
    }

    /// Until the GPU has passed `point`; false: not yet, and the caller does
    /// not want to wait. What was not submitted is.
    pub fn over(&mut self, point: u64, wait: bool) -> Result<bool, Error> {
        if self.fence.value() >= point {
            return Ok(true);
        }
        if point >= self.point {
            self.submit(None)?;
        }
        let over = self.fence.wait(point, if wait { -1 } else { 0 })?;
        self.passed();
        Ok(over)
    }

    /// Whether some list still uses it, one that is not submitted included.
    pub fn busy(&self, hold: &Hold) -> bool {
        hold.used() > self.fence.value()
    }

    /// The list has something in it, though no command says so.
    pub fn count_one(&mut self) {
        self.commands += 1;
    }

    /// The point of the list that is being recorded.
    pub fn point(&self) -> u64 {
        self.point
    }

    pub fn fence(&self) -> &Fence {
        &self.fence
    }
}
