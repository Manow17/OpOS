//! A stream's section: a page with two counters, then the ring of samples.
//!
//! A program writes this memory while the mixer reads it, so every access
//! is atomic (relaxed, eight bytes at a time): the samples may be nonsense,
//! but reading them is never undefined behaviour.

use alloc::boxed::Box;
use core::any::Any;
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use opos_winabi::audio::{RING_DATA, Ring};

pub struct Shared {
    base: *mut u8,
    ring_bytes: usize,
    /// What keeps the memory there, dropped with this.
    _owner: Box<dyn Any + Send + Sync>,
}

// SAFETY: every access to the memory is atomic.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Shared {
    /// The section at `base`, whose ring is `ring_bytes` long.
    ///
    /// # Safety
    /// `base` is page-aligned and `RING_DATA + ring_bytes` bytes from it stay
    /// readable and writable until `owner` is dropped.
    pub unsafe fn new(base: *mut u8, ring_bytes: usize, owner: Box<dyn Any + Send + Sync>) -> Shared {
        Shared { base, ring_bytes, _owner: owner }
    }

    pub fn ring_bytes(&self) -> usize {
        self.ring_bytes
    }

    pub fn counters(&self) -> &Ring {
        // SAFETY: the first page is ours to read, aligned, and `Ring` is
        // made of atomics.
        unsafe { &*self.base.cast::<Ring>() }
    }

    /// Reads a byte of every page, so that all are there before a pass.
    pub fn touch(&self) {
        for at in (0..self.ring_bytes).step_by(4096) {
            let mut byte = [0];
            self.load(at, &mut byte);
            core::hint::black_box(byte); // so that the load is not left out
        }
    }

    /// Copies the ring from byte `at` on, over the wrap, into `out`.
    pub fn read(&self, at: usize, out: &mut [u8]) {
        let first = out.len().min(self.ring_bytes - at);
        let (a, b) = out.split_at_mut(first);
        self.load(at, a);
        self.load(0, b);
    }

    /// Copies `data` into the ring from byte `at` on, over the wrap.
    pub fn write(&self, at: usize, data: &[u8]) {
        let (a, b) = data.split_at(data.len().min(self.ring_bytes - at));
        self.store(at, a);
        self.store(0, b);
    }

    fn bytes(&self, at: usize, len: usize) -> (&[AtomicU8], &[AtomicU64], &[AtomicU8]) {
        assert!(at <= self.ring_bytes && len <= self.ring_bytes - at);
        // SAFETY: inside the section (checked above). Atomics may alias
        // other writers, and any bytes are a valid atomic.
        unsafe { core::slice::from_raw_parts(self.base.add(RING_DATA + at).cast::<AtomicU8>(), len).align_to::<AtomicU64>() }
    }

    fn load(&self, at: usize, out: &mut [u8]) {
        let (head, words, tail) = self.bytes(at, out.len());
        let (h, rest) = out.split_at_mut(head.len());
        let (w, t) = rest.split_at_mut(words.len() * 8);
        head.iter().zip(h).for_each(|(a, o)| *o = a.load(Relaxed));
        words.iter().zip(w.chunks_exact_mut(8)).for_each(|(a, o)| o.copy_from_slice(&a.load(Relaxed).to_ne_bytes()));
        tail.iter().zip(t).for_each(|(a, o)| *o = a.load(Relaxed));
    }

    fn store(&self, at: usize, data: &[u8]) {
        let (head, words, tail) = self.bytes(at, data.len());
        let (h, rest) = data.split_at(head.len());
        let (w, t) = rest.split_at(words.len() * 8);
        head.iter().zip(h).for_each(|(a, d)| a.store(*d, Relaxed));
        words.iter().zip(w.chunks_exact(8)).for_each(|(a, d)| a.store(u64::from_ne_bytes(d.try_into().unwrap_or_default()), Relaxed));
        tail.iter().zip(t).for_each(|(a, d)| a.store(*d, Relaxed));
    }
}
