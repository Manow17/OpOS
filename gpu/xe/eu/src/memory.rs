//! Memory in bytes and words, over the eight bytes at a time of [`Frames`].

use crate::lock::Lock;
use opos_xe::Frames;

const LOCKS: usize = 64;

/// Bytes that a copy of a picture may have here: what a batch says of its
/// pictures may be anything.
pub const MOST: u64 = 1 << 30;

/// A batch's memory by the engine's addresses. Several threads may use it: a
/// change of less than eight bytes keeps the bytes beside it.
pub struct Memory<'a> {
    frames: &'a dyn Frames,
    locks: [Lock<()>; LOCKS],
}

/// The engine's addresses have 48 bits; the ones above repeat the last.
const fn plain(address: u64) -> u64 {
    address & ((1 << 48) - 1)
}

impl<'a> Memory<'a> {
    pub fn new(frames: &'a dyn Frames) -> Memory<'a> {
        Memory { frames, locks: [const { Lock::new(()) }; LOCKS] }
    }

    /// Changes the eight bytes at `address`, a multiple of eight, all at once.
    fn change(&self, address: u64, change: impl FnOnce(u64) -> u64) {
        let lock = &self.locks[(address / 8) as usize % LOCKS];
        lock.with(|()| self.frames.write(address, change(self.frames.read(address))));
    }

    pub fn read(&self, address: u64, out: &mut [u8]) {
        let mut at = plain(address);
        let mut out = out;
        while !out.is_empty() {
            let skip = (at % 8) as usize;
            let count = out.len().min(8 - skip);
            let (now, rest) = out.split_at_mut(count);
            now.copy_from_slice(&self.frames.read(at - skip as u64).to_le_bytes()[skip..skip + count]);
            at += count as u64;
            out = rest;
        }
    }

    pub fn write(&self, address: u64, bytes: &[u8]) {
        let mut at = plain(address);
        let mut bytes = bytes;
        while !bytes.is_empty() {
            let skip = (at % 8) as usize;
            let (now, rest) = bytes.split_at(bytes.len().min(8 - skip));
            match now.try_into() {
                Ok(whole) => self.change(at, |_| u64::from_le_bytes(whole)),
                Err(_) => self.change(at - skip as u64, |old| {
                    let mut old = old.to_le_bytes();
                    old[skip..skip + now.len()].copy_from_slice(now);
                    u64::from_le_bytes(old)
                }),
            }
            at += now.len() as u64;
            bytes = rest;
        }
    }

    pub fn words<const N: usize>(&self, address: u64) -> [u32; N] {
        core::array::from_fn(|n| self.word(address + n as u64 * 4))
    }

    pub fn word(&self, address: u64) -> u32 {
        let mut bytes = [0; 4];
        self.read(address, &mut bytes);
        u32::from_le_bytes(bytes)
    }

    pub fn long(&self, address: u64) -> u64 {
        let mut bytes = [0; 8];
        self.read(address, &mut bytes);
        u64::from_le_bytes(bytes)
    }

    /// Changes the number of `size` bytes (2, 4 or 8) at `address`, a multiple
    /// of its size, with nobody in between; gives what it was.
    pub fn swap(&self, address: u64, size: usize, new: impl FnOnce(u64) -> u64) -> u64 {
        let at = plain(address);
        let (shift, mask) = (at % 8 * 8, u64::MAX >> (64 - 8 * size));
        let mut was = 0;
        self.change(at & !7, |all| {
            was = all >> shift & mask;
            all & !(mask << shift) | (new(was) & mask) << shift
        });
        was
    }
}
