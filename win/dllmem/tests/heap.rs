//! `ProcessHeap` over Windows' own process heap: the TEB and PEB fields and
//! the three calls it uses are the same there.

use opos_dllmem::ProcessHeap;
use std::alloc::{GlobalAlloc, Layout};

/// The byte that block `n` holds at `i`.
fn byte(n: usize, i: usize) -> u8 {
    (n * 31 + i * 7) as u8
}

struct Block {
    at: *mut u8,
    layout: Layout,
    n: usize,
}

impl Block {
    fn new(n: usize, size: usize, align: usize) -> Block {
        let layout = Layout::from_size_align(size, align).unwrap();
        // SAFETY: the size is not 0.
        let at = unsafe { if n % 2 == 0 { ProcessHeap.alloc(layout) } else { ProcessHeap.alloc_zeroed(layout) } };
        let b = Block { at, layout, n };
        b.aligned();
        if n % 2 == 1 {
            assert!(b.bytes().iter().all(|&x| x == 0), "zeroed, {layout:?}");
        }
        b.fill();
        b
    }

    fn aligned(&self) {
        assert!(!self.at.is_null() && self.at.addr() % self.layout.align() == 0, "{:p} for {:?}", self.at, self.layout);
    }

    #[allow(clippy::mut_from_ref)]
    fn bytes(&self) -> &mut [u8] {
        // SAFETY: the block is this long, and one slice lives at a time.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.layout.size()) }
    }

    fn fill(&self) {
        self.bytes().iter_mut().enumerate().for_each(|(i, x)| *x = byte(self.n, i));
    }

    fn holds(&self, count: usize) {
        assert!(self.bytes()[..count].iter().enumerate().all(|(i, &x)| x == byte(self.n, i)), "{:?}", self.layout);
    }

    fn resize(&mut self, size: usize) {
        let kept = size.min(self.layout.size());
        // SAFETY: a block of `ProcessHeap` with its layout; the size is not 0.
        self.at = unsafe { ProcessHeap.realloc(self.at, self.layout, size) };
        self.layout = Layout::from_size_align(size, self.layout.align()).unwrap();
        self.aligned();
        self.holds(kept);
        self.fill();
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: as in `resize`; nobody uses it after this.
        unsafe { ProcessHeap.dealloc(self.at, self.layout) };
    }
}

#[test]
fn blocks_of_any_alignment_keep_their_bytes() {
    let mut blocks = Vec::new();
    for (n, align) in (0..=12).map(|k| 1usize << k).cycle().take(1300).enumerate() {
        blocks.push(Block::new(n, 1 + n * 37 % 700, align));
    }
    // All of them at once: none lies in another, or in front of one.
    blocks.iter().for_each(|b| b.holds(b.layout.size()));
    for (i, b) in blocks.iter_mut().enumerate() {
        b.resize(1 + i * 53 % 1500);
    }
    blocks.iter().for_each(|b| b.holds(b.layout.size()));
    // Every other one goes; the rest stay whole.
    let mut n = 0;
    blocks.retain(|_| {
        n += 1;
        n % 2 == 0
    });
    let more: Vec<Block> = (0..600).map(|n| Block::new(n, 64, 32)).collect();
    blocks.iter().chain(&more).for_each(|b| b.holds(b.layout.size()));
}

#[test]
fn a_block_larger_than_memory_is_refused() {
    let l = Layout::from_size_align(isize::MAX as usize - 64, 64).unwrap();
    // SAFETY: the size is not 0.
    assert!(unsafe { ProcessHeap.alloc(l) }.is_null());
}
