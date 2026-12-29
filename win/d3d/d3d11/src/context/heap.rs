//! Tables of views and samplers for the lists of a context: slots of heaps
//! that are only memory, written once and read until the list is over.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gpu::{Device, Purpose};
use opos_gputypes::{Error, Memory};

/// `N`: bytes of an entry.
pub struct Tables<const N: usize> {
    purpose: Purpose,
    /// Entries of a heap.
    size: u32,
    now: Option<(Arc<Memory>, u32)>,
    full: Vec<Arc<Memory>>,
    /// Until a point is reached.
    waits: VecDeque<(u64, Arc<Memory>)>,
    free: Vec<Arc<Memory>>,
}

impl<const N: usize> Tables<N> {
    pub fn new(purpose: Purpose, size: u32) -> Tables<N> {
        Tables { purpose, size, now: None, full: Vec::new(), waits: VecDeque::new(), free: Vec::new() }
    }

    /// The heap of the tables taken last; 0: none.
    pub fn address(&self) -> u64 {
        self.now.as_ref().map_or(0, |(heap, _)| heap.address)
    }

    /// Has the next `count` entries lie in one heap. True: it is a new one,
    /// and tables from before are not in it.
    pub fn room(&mut self, device: &Device, count: usize) -> Result<bool, Error> {
        if self.now.as_ref().is_some_and(|(_, taken)| (*taken as usize) + count <= self.size as usize) {
            return Ok(false);
        }
        let new = match self.free.pop() {
            Some(heap) => heap,
            None => device.plain_heap(self.purpose, u64::from(self.size) * N as u64)?,
        };
        let old = self.now.replace((new, 0));
        self.full.extend(old.map(|(heap, _)| heap));
        Ok(true)
    }

    /// Writes a table, which [`Tables::room`] made room for; its first entry.
    pub fn write(&mut self, entries: impl ExactSizeIterator<Item = [u8; N]>) -> u32 {
        let Some((heap, taken)) = &mut self.now else { return 0 };
        let first = *taken;
        for entry in entries.take((self.size - first) as usize) {
            // SAFETY: inside the heap, where nobody reads yet.
            unsafe { heap.cpu.add(*taken as usize * N).cast::<[u8; N]>().write(entry) };
            *taken += 1;
        }
        first
    }

    /// What was taken since the last call is free once `done` is reached.
    pub fn close(&mut self, done: u64) {
        self.waits.extend(self.full.drain(..).map(|heap| (done, heap)));
    }

    pub fn reached(&mut self, value: u64) {
        let over = self.waits.partition_point(|(done, _)| *done <= value);
        self.free.extend(self.waits.drain(..over).map(|(_, heap)| heap));
    }
}
