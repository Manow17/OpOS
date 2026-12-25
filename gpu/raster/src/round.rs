//! A draw in rounds: chunks of primitives side by side, then bins of pixels
//! side by side.

use crate::cover::BIN;
use crate::fetch::Assembly;
use crate::pixel::Painter;
use crate::plan::Plan;
use crate::vertex::Chunk;
use crate::{Counts, Drawing, stat};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::backend::Crew;

/// Primitives of a chunk, and chunks of a round: what bounds a draw's memory.
const CHUNK: u64 = 1024;
const CHUNKS: usize = 64;

/// Things that threads take one of each.
struct Slots<T>(Vec<(AtomicBool, UnsafeCell<T>)>);

// SAFETY: a cell is only reached by the thread that set its flag, or that got
// its number from the crew, which gives each number once.
unsafe impl<T: Send> Sync for Slots<T> {}

impl<T> Slots<T> {
    fn new(count: usize, make: impl Fn() -> T) -> Slots<T> {
        Slots((0..count).map(|_| (AtomicBool::new(false), UnsafeCell::new(make()))).collect())
    }

    /// The cell of a number that one thread alone holds.
    fn cell(&self, i: usize) -> *mut T {
        self.0[i].1.get()
    }

    /// Runs `f` with a free one, waiting for it if the crew has more threads
    /// than it said.
    fn borrow(&self, f: impl FnOnce(&mut T)) {
        loop {
            for (taken, cell) in &self.0 {
                if !taken.swap(true, Ordering::Acquire) {
                    // SAFETY: the flag was ours to set.
                    f(unsafe { &mut *cell.get() });
                    taken.store(false, Ordering::Release);
                    return;
                }
            }
            core::hint::spin_loop();
        }
    }
}

/// # Safety
/// As for [`crate::draw`].
pub unsafe fn draw(d: &Drawing, crew: &dyn Crew) -> Counts {
    let mut counts = Counts::default();
    let Some(p) = Plan::new(d) else { return counts };
    // SAFETY: the caller's promise.
    let asm = unsafe { Assembly::new(&p) };
    let total = asm.primitives as u64 * d.instances as u64;
    counts.statistics[stat::VERTICES] = d.count as u64 * d.instances as u64;
    counts.statistics[stat::PRIMITIVES] = total;
    if total == 0 {
        return counts;
    }
    // The grid covers what the viewports show.
    let reach = |i: usize| p.views.iter().filter(|v| v.area[0] < v.area[2] && v.area[1] < v.area[3]).map(|v| v.area[i]).max().unwrap_or(0);
    let grid = [reach(2), reach(3)].map(|v| (v + BIN - 1) / BIN);

    let chunks = total.div_ceil(CHUNK).min(CHUNKS as u64) as usize;
    let mut work = Slots::new(chunks, Chunk::default);
    let mut painters: Option<Slots<Painter>> = None;
    let mut bins = Vec::new();
    // Shaders without loops do not look themselves.
    let stopped = || d.stop.load(Ordering::Relaxed) != 0;
    let mut first = 0;
    while first < total && !stopped() {
        let count = (total - first).div_ceil(CHUNK).min(chunks as u64) as usize;
        crew.run(count, &|i| {
            if stopped() {
                return;
            }
            let from = first + i as u64 * CHUNK;
            // SAFETY: chunk `i` is this job's; the rest is the caller's promise.
            unsafe { (*work.cell(i)).run(&p, &asm, from..(from + CHUNK).min(total), grid) };
        });
        // Some chunks may still be of the round before.
        if stopped() {
            break;
        }
        bins.clear();
        for i in 0..(grid[0] * grid[1]) as usize {
            if work.0[..count].iter_mut().any(|(_, c)| c.get_mut().starts[i] != c.get_mut().starts[i + 1]) {
                bins.push(i);
            }
        }
        if !bins.is_empty() {
            let painters = painters.get_or_insert_with(|| Slots::new(crew.threads().max(1), || Painter::new(&p)));
            crew.run(bins.len(), &|i| {
                let bin = bins[i];
                let (x, y) = (bin as i32 % grid[0] * BIN, bin as i32 / grid[0] * BIN);
                painters.borrow(|painter| {
                    for c in 0..count {
                        // SAFETY: nobody writes chunks now, and this job alone draws the bin.
                        unsafe {
                            let chunk = &*work.cell(c);
                            for &prim in &chunk.items[chunk.starts[bin] as usize..chunk.starts[bin + 1] as usize] {
                                if stopped() {
                                    break;
                                }
                                painter.primitive(&p, chunk, &chunk.prims[prim as usize], x, y);
                            }
                        }
                    }
                    // SAFETY: as above.
                    unsafe { painter.flush(&p) };
                });
            });
        }
        for (_, c) in &mut work.0[..count] {
            counts.add(&c.get_mut().counts);
        }
        first += count as u64 * CHUNK;
    }
    for (_, painter) in painters.iter_mut().flat_map(|p| &mut p.0) {
        counts.add(&painter.get_mut().counts);
    }
    counts
}
