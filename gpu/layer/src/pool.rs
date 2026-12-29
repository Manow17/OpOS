//! Memory in pieces, so that ten thousand textures need a few hundred handles.
//!
//! A pool asks the system for blocks and gives them out in pieces, first fit.
//! A piece is a memory like any other: lists find it by its address and hold
//! it. Only its handle is 0, for it has none of its own; what needs one
//! (textures for the screen) gets a block for itself, as does what is large.

use crate::base::{Core, PAGE};
use crate::desc::need;
use crate::device::Device;
use crate::sync::Lock;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_gputypes::{Buffer, Error, Memory, Texture, TextureDesc};

const PIECE: u64 = 65536;

/// Memory in pieces of 64 KiB out of blocks. A piece goes back when its last
/// Arc does; like new memory, it is all zeros when it is given out.
#[derive(Clone)]
pub struct Pool {
    inner: Arc<Inner>,
}

struct Inner {
    device: Device,
    /// Bytes of a block.
    block: u64,
    /// Those that are shared, oldest first.
    blocks: Lock<Vec<Arc<Block>>>,
    counts: Arc<Counts>,
}

/// Bytes, for [`Pool::trim`].
#[derive(Default)]
struct Counts {
    used: AtomicU64,
    taken: AtomicU64,
}

impl Pool {
    /// `block`: how many bytes to ask the system for at a time. What takes
    /// more than a quarter of that gets a block for itself.
    pub fn new(device: &Device, block: u64) -> Pool {
        let block = block.max(1).checked_next_multiple_of(PIECE).unwrap_or(u64::MAX - (PIECE - 1));
        Pool { inner: Arc::new(Inner { device: device.clone(), block, blocks: Lock::default(), counts: Arc::default() }) }
    }

    /// (Its offset is 0.)
    pub fn buffer(&self, size: u64) -> Result<Buffer, Error> {
        Ok(Buffer { memory: self.inner.memory(size, 0)?, offset: 0, size })
    }

    pub fn texture(&self, desc: &TextureDesc) -> Result<Texture, Error> {
        self.inner.device.texture_in(desc, |size, flags| self.inner.memory(size, flags))
    }

    /// Gives empty blocks back. (used, taken from the system)
    pub fn trim(&self) -> (u64, u64) {
        self.inner.trim();
        let counts = &self.inner.counts;
        (counts.used.load(Ordering::Relaxed), counts.taken.load(Ordering::Relaxed))
    }
}

impl Inner {
    fn memory(&self, size: u64, flags: u32) -> Result<Arc<Memory>, Error> {
        self.device.inner.make(|| {
            self.take(size, flags).or_else(|e| match e {
                Error::NoMemory => {
                    self.trim();
                    self.take(size, flags)
                }
                e => Err(e),
            })
        })
    }

    fn take(&self, size: u64, flags: u32) -> Result<Arc<Memory>, Error> {
        let core = &self.device.inner.core;
        core.well()?;
        need(size != 0, "memory of no bytes")?;
        if flags != 0 || size > self.block / 4 {
            let size = size.checked_next_multiple_of(PAGE).ok_or(Error::NoMemory)?;
            return Ok(core.piece(&Block::new(core, size, flags, &self.counts)?.whole()));
        }
        let count = size.div_ceil(PIECE);
        // Held while a block is made, so that no two threads make one each.
        let mut blocks = self.blocks.lock();
        let found = blocks.iter().find_map(|block| block.take(count));
        let part = match found {
            Some(part) => part,
            None => {
                let block = Block::new(core, self.block, 0, &self.counts)?;
                let part = block.take(count).ok_or(Error::NoMemory)?;
                blocks.push(block);
                part
            }
        };
        drop(blocks);
        part.clear();
        Ok(core.piece(&part))
    }

    fn trim(&self) {
        let empty: Vec<_> = self.blocks.lock().extract_if(.., |block| block.empty()).collect();
        drop(empty); // given back without the lock
    }
}

/// Memory of the system that a pool gives out in pieces.
pub struct Block {
    memory: Arc<Memory>,
    room: Lock<Room>,
    counts: Arc<Counts>,
}

/// What of a block is free, in pieces.
struct Room {
    /// Where each free range starts, and how long it is. No two touch.
    free: BTreeMap<u64, u64>,
    /// Nothing from here on was ever given out.
    fresh: u64,
}

/// Some of a block that is about to become a memory.
pub struct Piece {
    pub block: Arc<Block>,
    offset: u64,
    size: u64,
    /// How much of it was used before.
    stale: u64,
}

impl Block {
    fn new(core: &Arc<Core>, size: u64, flags: u32, counts: &Arc<Counts>) -> Result<Arc<Block>, Error> {
        let memory = core.block(size, flags)?;
        counts.taken.fetch_add(memory.size, Ordering::Relaxed);
        let room = Room { free: BTreeMap::from([(0, memory.size / PIECE)]), fresh: 0 };
        Ok(Arc::new(Block { memory, room: Lock::new(room), counts: counts.clone() }))
    }

    /// All of it, for one alone.
    fn whole(self: Arc<Block>) -> Piece {
        self.counts.used.fetch_add(self.memory.size, Ordering::Relaxed);
        Piece { offset: 0, size: self.memory.size, stale: 0, block: self }
    }

    fn take(self: &Arc<Block>, count: u64) -> Option<Piece> {
        let mut room = self.room.lock();
        let (first, free) = room.free.iter().find(|(_, free)| **free >= count).map(|(first, free)| (*first, *free))?;
        room.free.remove(&first);
        if free > count {
            room.free.insert(first + count, free - count);
        }
        let stale = room.fresh.saturating_sub(first).min(count);
        room.fresh = room.fresh.max(first + count);
        self.counts.used.fetch_add(count * PIECE, Ordering::Relaxed);
        Some(Piece { block: self.clone(), offset: first * PIECE, size: count * PIECE, stale: stale * PIECE })
    }

    /// Has a piece back, whose memory nobody has any more.
    pub fn give(&self, piece: &Memory) {
        self.counts.used.fetch_sub(piece.size, Ordering::Relaxed);
        let (mut first, mut count) = ((piece.address - self.memory.address) / PIECE, piece.size / PIECE);
        let mut room = self.room.lock();
        if let Some((&before, &free)) = room.free.range(..first).next_back()
            && before + free == first
        {
            (first, count) = (before, free + count);
        }
        if let Some(after) = room.free.remove(&(first + count)) {
            count += after;
        }
        room.free.insert(first, count);
    }

    fn empty(&self) -> bool {
        self.room.lock().free.get(&0) == Some(&(self.memory.size / PIECE))
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        self.counts.taken.fetch_sub(self.memory.size, Ordering::Relaxed);
    }
}

impl Piece {
    fn clear(&self) {
        // SAFETY: inside the block's memory, and nobody else's now.
        unsafe { self.block.memory.cpu.add(self.offset as usize).write_bytes(0, self.stale as usize) };
    }

    /// Still without an owner.
    pub fn memory(&self) -> Memory {
        let all = &self.block.memory;
        let handle = if self.size == all.size { all.handle } else { 0 };
        // SAFETY: inside the block's memory.
        let cpu = unsafe { all.cpu.add(self.offset as usize) };
        Memory { handle, size: self.size, cpu, address: all.address + self.offset, owner: None }
    }
}
