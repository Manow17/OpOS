//! `opos-xe`: everything of Xe-LP's kernel driver that is not the kernel,
//! over the traits [`Mmio`] and [`Frames`]. The kernel joins it to PCI,
//! interrupts and threads (`drivers/xe.rs`, `drivers/xe_display.rs`).
//!
//! * here: the engine as the kernel sees it;
//! * `regs.rs`: the registers, with their places in Intel's manual;
//!   `chip.rs`: waking, resets, and what a reset loses; `kinds.rs`: memory
//!   kinds; `workarounds.rs`: what the chip's faults need;
//! * `engine.rs`: which contexts run, and what becomes of jobs;
//!   `context.rs`: what an engine keeps of a queue; `commands.rs`: the words
//!   around each job;
//! * `table.rs`: the global table; `space.rs`: a device's own;
//! * `display.rs`: the planes the firmware lit.
//!
//! None of it has run on a chip.

#![no_std]

extern crate alloc;
#[cfg(test)]
#[macro_use]
extern crate std;

mod chip;
mod commands;
mod context;
mod display;
mod engine;
mod kinds;
mod lock;
#[cfg(test)]
mod player;
#[cfg(test)]
mod recorder;
mod regs;
mod space;
mod table;
#[cfg(test)]
mod tests;
mod workarounds;

pub use chip::{Figures, is_proven};
pub use display::Planes;
pub use engine::Ticket;
pub use table::GlobalTable;
pub use workarounds::{ALL as WORKAROUNDS, How, Workaround};

use alloc::sync::Arc;
use chip::Chip;
use engine::{Rank, Units};
use lock::Lock;
use opos_gputypes::Error;
use regs::{COPY, RENDER};

pub trait Mmio: Send + Sync {
    fn read(&self, reg: u32) -> u32;
    fn write(&self, reg: u32, value: u32);
}

/// Pages of ordinary memory, and what the driver needs of its surroundings.
pub trait Frames: Send + Sync {
    fn take(&self) -> Option<u64>; // a zeroed page's physical address
    fn give(&self, frame: u64);
    fn read(&self, address: u64) -> u64; // eight bytes, aligned
    fn write(&self, address: u64, value: u64);
    fn flush(&self, address: u64, bytes: u64); // out of the processor's caches
    fn now(&self) -> u64; // units of 100 ns
}

/// The engine. Its calls hold a lock, never for long: a kernel whose threads
/// can be interrupted calls them with interrupts off. `kill`, `unbind` and
/// `reset` wait for the chip between such calls; who wants to sleep there
/// asks with `ask_...` and then calls `settled` now and then.
pub struct Xe {
    chip: Arc<Chip>,
    figures: Figures,
    units: Lock<Units>,
}

impl Xe {
    pub fn start(mmio: Arc<dyn Mmio>, frames: Arc<dyn Frames>, table: Arc<GlobalTable>, device: u32, revision: u32) -> Result<Arc<Xe>, Error> {
        is_proven(device).ok_or(Error::Unsupported)?;
        let _ = revision; // (every workaround is for all of them)
        let chip = Arc::new(Chip::new(mmio, frames));
        chip.wake()?;
        chip.interrupts(false);
        chip.check_sizes()?;
        chip.reset(&[RENDER, COPY], true)?;
        chip.set_up();
        let mut units = Units::new(chip.clone(), table)?;
        chip.interrupts(true);
        let probe = units.probe();
        let xe = Xe { figures: chip.figures(), chip, units: Lock::new(units) };
        // An engine that does not do even nothing is of no use.
        if let Err(e) = xe.wait(probe).and_then(|()| xe.units.lock().learn()) {
            // It may write to its contexts yet.
            core::mem::forget(xe);
            return Err(e);
        }
        Ok(Arc::new(xe))
    }

    pub fn figures(&self) -> Figures {
        self.figures
    }

    /// From the interrupt; true: call `work` on the GPU thread.
    pub fn interrupt(&self) -> bool {
        self.chip.interrupt()
    }

    /// Jobs that have ended: queue, serial, how.
    pub fn work(&self, ended: &mut dyn FnMut(u32, u64, Result<(), XeFault>)) {
        let jobs = {
            let mut units = self.units.lock();
            units.look(self.chip.take_events());
            units.take_ended()
        };
        for (queue, serial, how) in jobs {
            ended(queue, serial, how);
        }
    }

    /// When `work` is to be called even without an interrupt.
    pub fn again(&self) -> Option<u64> {
        let units = self.units.lock();
        if self.chip.has_events() || units.has_ended() { Some(self.chip.frames.now()) } else { units.again() }
    }

    pub fn space(&self) -> Result<u32, Error> {
        self.units.lock().space()
    }
    pub fn free_space(&self, space: u32) {
        self.units.lock().free_space(space);
    }
    pub fn bind(&self, space: u32, address: u64, frames: &[u64], flags: u32) -> Result<(), Error> {
        self.units.lock().spaces.get_mut(&space).ok_or(Error::Invalid("no such space"))?.bind(address, frames, flags)
    }
    pub fn unbind(&self, space: u32, address: u64, pages: u64) {
        let _ = self.wait(self.ask_unbind(space, address, pages));
    }

    pub fn queue(&self, space: u32, copy: bool, high: bool) -> Result<u32, Error> {
        self.units.lock().queue(space, usize::from(copy), if high { Rank::High } else { Rank::Normal })
    }
    /// How many jobs it takes now.
    pub fn room(&self, queue: u32) -> usize {
        self.units.lock().room(queue)
    }
    /// The serial of the last job it has begun; 0 before the first. One that
    /// began while another queue's job waits for memory counts once that is
    /// over.
    pub fn begun(&self, queue: u32) -> u64 {
        self.units.lock().begun(queue)
    }
    pub fn submit(&self, queue: u32, serial: u64, commands: u64, length: u64) -> Result<(), Error> {
        self.units.lock().submit(queue, serial, commands, length)
    }
    /// Its jobs end as killed, told by the next `work`.
    pub fn kill(&self, queue: u32) {
        let _ = self.wait(self.ask_kill(queue));
    }
    pub fn reset(&self) -> Result<(), Error> {
        self.wait(self.ask_reset())
    }

    pub fn ask_unbind(&self, space: u32, address: u64, pages: u64) -> Ticket {
        self.units.lock().unbind(space, address, pages)
    }
    pub fn ask_kill(&self, queue: u32) -> Ticket {
        self.units.lock().kill(queue)
    }
    pub fn ask_reset(&self) -> Ticket {
        self.units.lock().reset()
    }
    /// Whether what was asked for is done; None: ask again. An error: an
    /// engine no longer starts.
    pub fn settled(&self, ticket: &Ticket) -> Option<Result<(), Error>> {
        let mut units = self.units.lock();
        // An engine that meets a fault now need not be waited for.
        units.look(self.chip.take_events());
        units.settled(ticket)
    }

    fn wait(&self, ticket: Ticket) -> Result<(), Error> {
        loop {
            if let Some(done) = self.settled(&ticket) {
                return done;
            }
            core::hint::spin_loop();
        }
    }

    /// Whether no queue has a job.
    pub fn idle(&self) -> bool {
        self.units.lock().idle()
    }

    /// How long each engine had something to do, in 100 ns: the render
    /// engine, the copy engine.
    pub fn busy(&self) -> [u64; 2] {
        self.units.lock().busy()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum XeFault { Page(u64), Hung, Killed }
