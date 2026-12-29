//! Memory written once and read by the GPU soon after.

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use opos_gpu::Pool;
use opos_gputypes::{Buffer, Error};

/// The most a slice can be aligned to: what a buffer of the pool is.
const PAGE: u64 = 4096;

/// Memory written once and read by the GPU soon after: constants, uploads,
/// vertices of a program's own memory. Slices come from blocks one after
/// another; a block is used again when the GPU has passed all of it.
pub struct Ring {
    pool: Pool,
    size: u64,
    /// The block slices come from, and how much of it is taken.
    now: Option<(Buffer, u64)>,
    /// Full since the last `close`.
    full: Vec<Buffer>,
    /// Full, until a value is reached; the values grow.
    waits: VecDeque<(u64, Buffer)>,
    free: Vec<Buffer>,
    /// The most blocks that were in use at once lately, so many are kept.
    keep: usize,
    /// Calls of `close` since `keep` last changed.
    calm: u32,
}

pub struct Slice {
    pub cpu: *mut u8,
    pub buffer: Buffer,
}

impl Ring {
    /// Blocks of `block` bytes. What does not fit into one gets its own.
    pub fn new(pool: &Pool, block: u64) -> Ring {
        let size = block.clamp(PAGE, 1 << 30).next_multiple_of(PAGE);
        Ring { pool: pool.clone(), size, now: None, full: Vec::new(), waits: VecDeque::new(), free: Vec::new(), keep: 1, calm: 0 }
    }

    /// `align`: a power of two up to 4096, of the GPU's address too. What the
    /// slice holds is what was there before.
    pub fn take(&mut self, size: u64, align: u64) -> Result<Slice, Error> {
        if size == 0 || !align.is_power_of_two() || align > PAGE {
            return Err(Error::Invalid("a slice of nothing, or aligned to no power of two"));
        }
        if size > self.size {
            let buffer = self.pool.buffer(size)?;
            self.full.push(buffer.clone());
            return Ok(slice(&buffer, 0, size));
        }
        if let Some((block, taken)) = &mut self.now {
            let at = taken.next_multiple_of(align);
            if at + size <= block.size {
                *taken = at + size;
                return Ok(slice(block, at, size));
            }
        }
        let block = match self.free.pop() {
            Some(block) => block,
            None => self.pool.buffer(self.size)?,
        };
        let first = slice(&block, 0, size);
        let old = self.now.replace((block, size));
        self.full.extend(old.map(|(block, _)| block));
        Ok(first)
    }

    /// What was taken since the last call is free once `done` is reached.
    /// `done` never goes down from call to call.
    pub fn close(&mut self, done: u64) {
        self.waits.extend(self.full.drain(..).map(|block| (done, block)));
        self.calm += 1;
        if self.waits.len() >= self.keep {
            (self.keep, self.calm) = (self.waits.len(), 0);
        } else if self.calm >= 256 {
            (self.keep, self.calm) = ((self.keep - 1).max(1), 0);
        }
    }

    pub fn reached(&mut self, value: u64) {
        let over = self.waits.partition_point(|(done, _)| *done <= value);
        let size = self.size;
        self.free.extend(self.waits.drain(..over).map(|(_, block)| block).filter(|b| b.size == size));
        self.free.truncate(self.keep);
    }
}

fn slice(block: &Buffer, at: u64, size: u64) -> Slice {
    let offset = block.offset + at;
    // SAFETY: inside the block, which lies inside its memory.
    let cpu = unsafe { block.memory.cpu.add(offset as usize) };
    Slice { cpu, buffer: Buffer { memory: block.memory.clone(), offset, size } }
}

#[cfg(test)]
mod tests;
