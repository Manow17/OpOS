//! Memory written once and read by the GPU soon after.

use opos_gpu::Pool;
use opos_gputypes::{Buffer, Error};

/// Memory written once and read by the GPU soon after.
pub struct Ring {
    _blocks: (),
}

pub struct Slice {
    pub cpu: *mut u8,
    pub buffer: Buffer,
}

impl Ring {
    pub fn new(_pool: &Pool, _block: u64) -> Ring {
        Ring { _blocks: () }
    }

    pub fn take(&mut self, _size: u64, _align: u64) -> Result<Slice, Error> {
        Err(Error::Unsupported)
    }

    /// What was taken since the last call is free once `done` is reached.
    pub fn close(&mut self, _done: u64) {}

    pub fn reached(&mut self, _value: u64) {}
}
