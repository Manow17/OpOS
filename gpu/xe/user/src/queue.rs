//! Lists that are ready, and the queues of the kernel's driver they run on.

use crate::batch::{Batch, Block};
use crate::device::Shared;
use crate::forms::*;
use crate::place::Piece;
use crate::sync::Lock;
use crate::{blit, list};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::backend::{BackQueue, Point, Ready};
use opos_gputypes::{Command, Error, Pipeline};
use opos_winabi::gpu::QUEUE_COPY;

/// How long a queue that goes waits for its work, in 100 ns.
const PATIENCE: i64 = 20_000_000;

/// A list in memory, with the shaders it runs.
pub struct List {
    block: Block,
    copies: bool,
    _pipelines: Vec<Arc<dyn Pipeline>>,
}

impl Ready for List {
    fn any(&self) -> &dyn core::any::Any {
        self
    }
}

impl List {
    pub fn new(shared: &Shared, queue: u32, commands: &[Command]) -> Result<List, Error> {
        let copies = queue == QUEUE_COPY;
        let (block, pipelines) = if copies { (blit::translate(shared, commands)?, Vec::new()) } else { list::translate(shared, commands)? };
        Ok(List { block, copies, _pipelines: pipelines })
    }
}

/// A batch that calls others; the engine writes a word when it is through.
struct Calls {
    _block: Block,
    done: Piece,
}

impl Calls {
    fn new(shared: &Shared, lists: &[&List], copies: bool) -> Result<Calls, Error> {
        let done = shared.states.take(64, 64)?;
        done.write_words(0, &[0; 16]);
        let mut batch = Batch::new(shared);
        for list in lists {
            batch.put(&mi_batch_buffer_start::FORM, |f| {
                use mi_batch_buffer_start as s;
                f.on(&[s::ADDRESS_SPACE_INDICATOR, s::SECOND_LEVEL_BATCH_BUFFER]).set(s::BATCH_BUFFER_START_ADDRESS, list.block.address);
            });
        }
        if copies {
            batch.put(&mi_flush_dw::FORM, |f| {
                f.set(mi_flush_dw::POST_SYNC_OPERATION, 1u32).set(mi_flush_dw::DESTINATION_ADDRESS, done.address()).set(mi_flush_dw::IMMEDIATE_DATA, 1u32);
            });
        } else {
            batch.put(&pipe_control::FORM, |f| {
                f.on(&[pipe_control::COMMAND_STREAMER_STALL_ENABLE]).set(pipe_control::POST_SYNC_OPERATION, 1u32);
                f.set(pipe_control::ADDRESS, done.address()).set(pipe_control::IMMEDIATE_DATA, 1u32);
            });
        }
        Ok(Calls { _block: batch.finish()?, done })
    }
}

pub struct Queue {
    shared: Arc<Shared>,
    kind: u32,
    number: u32,
    /// Reached when the queue has nothing left; asked for when it goes.
    over: u64,
    calls: Lock<Vec<Calls>>,
}

impl Queue {
    pub fn new(shared: &Arc<Shared>, kind: u32) -> Result<Queue, Error> {
        let system = &shared.space.system;
        // The kernel's stay until the device goes: one that is done with
        // serves again.
        let idle = {
            let mut idle = shared.idle.lock();
            idle.iter().position(|q| q.0 == kind).map(|i| idle.swap_remove(i))
        };
        let over = system.fence(0)?;
        let number = match idle {
            Some((_, number)) => number,
            None => system.queue(kind).inspect_err(|_| system.close_fence(over))?,
        };
        Ok(Queue { shared: shared.clone(), kind, number, over, calls: Lock::default() })
    }
}

impl BackQueue for Queue {
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        let copies = self.kind == QUEUE_COPY;
        let ours = |l| <dyn Ready>::any(l).downcast_ref::<List>().filter(|l| l.copies == copies);
        let lists = lists.iter().map(|l| ours(&**l).ok_or(Error::Invalid("a list of another back end or queue"))).collect::<Result<Vec<_>, _>>()?;
        let mut calls = self.calls.lock();
        calls.retain(|c| c.done.read(0) == 0);
        let system = &self.shared.space.system;
        match lists[..] {
            [] => system.submit(self.number, 0, 0, wait, signal),
            [one] => system.submit(self.number, one.block.address, one.block.bytes, wait, signal),
            _ => {
                let all = Calls::new(&self.shared, &lists, copies)?;
                system.submit(self.number, all._block.address, all._block.bytes, wait, signal)?;
                calls.push(all);
                Ok(())
            }
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        let system = &self.shared.space.system;
        let over = Point { fence: self.over, value: 1 };
        let asked = system.submit(self.number, 0, 0, &[], &[over]);
        if asked.is_ok() && system.wait(&[over], true, PATIENCE) == Ok(true) && system.state().is_none() {
            self.shared.idle.lock().push((self.kind, self.number));
        } else {
            // It hangs, or waits for what never comes. What it may still
            // read stays until the device goes.
            self.calls.lock().drain(..).for_each(core::mem::forget);
        }
        system.close_fence(self.over);
    }
}
