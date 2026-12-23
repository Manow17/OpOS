//! `opos-xe-model`: the engine as Intel's manuals describe it, on the other
//! side of the driver's [`Mmio`]. Host tests run the driver on it, and the
//! kernel does with `opos.xe=model` (built with the feature `xe-model`).

#![no_std]

extern crate alloc;

use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_xe::{Frames, Mmio};

pub struct Model(());
impl Model {
    /// `lit`: a firmware left a picture of this size on pipe A.
    /// Implements Mmio.
    pub fn new(frames: Arc<dyn Frames>, device: u32, lit: Option<(u32, u32)>) -> Arc<Model> {
        let _ = (frames, device, lit);
        unimplemented!("Phase 8 piece 19")
    }
    /// Registers as the probe stick recorded them: a line `xe <device> <revision>`, then `<offset> <value>` a line, in hex.
    pub fn recorded(frames: Arc<dyn Frames>, text: &str) -> Result<Arc<Model>, Error> {
        let _ = (frames, text);
        Err(Error::Unsupported)
    }
    /// Lets the engines work for `time`; the batches run are given to `seen`, decoded.
    pub fn step(&self, time: u64, seen: &mut dyn FnMut(&[Packet])) {
        let _ = (time, seen);
        unimplemented!("Phase 8 piece 19")
    }
    pub fn irq(&self) -> bool {
        unimplemented!("Phase 8 piece 19")
    }
    pub fn hang(&self, on: bool) {
        let _ = on;
        unimplemented!("Phase 8 piece 19")
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Packet { pub name: &'static str, pub address: u64, pub words: Vec<u32>, pub fields: Vec<(&'static str, u64)> } // fields: as the manual names them

impl Mmio for Model {
    fn read(&self, reg: u32) -> u32 {
        let _ = reg;
        unimplemented!("Phase 8 piece 19")
    }
    fn write(&self, reg: u32, value: u32) {
        let _ = (reg, value);
        unimplemented!("Phase 8 piece 19")
    }
}
