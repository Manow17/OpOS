//! `opos-xe`: everything of Xe-LP's kernel driver that is not the kernel,
//! over the traits [`Mmio`] and [`Frames`]. The kernel joins it to PCI,
//! interrupts and threads (`drivers/xe.rs`, `drivers/xe_display.rs`).
//!
//! * here: the engine; `table.rs`: the global table; `display.rs`: the
//!   planes the firmware lit.

#![no_std]

extern crate alloc;

mod display;
mod table;

pub use display::Planes;
pub use table::GlobalTable;

use alloc::sync::Arc;
use opos_gputypes::Error;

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

pub struct Xe(());
impl Xe {
    pub fn start(mmio: Arc<dyn Mmio>, frames: Arc<dyn Frames>, table: Arc<GlobalTable>, device: u32, revision: u32) -> Result<Arc<Xe>, Error> {
        let _ = (mmio, frames, table, device, revision);
        Err(Error::Unsupported)
    }
    /// From the interrupt; true: call `work` on the GPU thread.
    pub fn interrupt(&self) -> bool {
        unimplemented!("Phase 8 piece 20")
    }
    /// Jobs that have ended: queue, serial, how.
    pub fn work(&self, ended: &mut dyn FnMut(u32, u64, Result<(), XeFault>)) {
        let _ = ended;
        unimplemented!("Phase 8 piece 20")
    }
    pub fn space(&self) -> Result<u32, Error> {
        Err(Error::Unsupported)
    }
    pub fn free_space(&self, space: u32) {
        let _ = space;
        unimplemented!("Phase 8 piece 20")
    }
    pub fn bind(&self, space: u32, address: u64, frames: &[u64], flags: u32) -> Result<(), Error> {
        let _ = (space, address, frames, flags);
        Err(Error::Unsupported)
    }
    pub fn unbind(&self, space: u32, address: u64, pages: u64) {
        let _ = (space, address, pages);
        unimplemented!("Phase 8 piece 20")
    }
    pub fn queue(&self, space: u32, copy: bool, high: bool) -> Result<u32, Error> {
        let _ = (space, copy, high);
        Err(Error::Unsupported)
    }
    pub fn submit(&self, queue: u32, serial: u64, commands: u64, length: u64) -> Result<(), Error> {
        let _ = (queue, serial, commands, length);
        Err(Error::Unsupported)
    }
    pub fn kill(&self, queue: u32) {
        let _ = queue;
        unimplemented!("Phase 8 piece 20")
    }
    pub fn reset(&self) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum XeFault { Page(u64), Hung, Killed }
