//! Sharing work among a crew's threads.
//!
//! A [`Crew`] calls a job by its number, on any thread. What a job writes
//! is handed to it by one of these: [`Parts`] gives each job its own piece,
//! [`Grid`] lets jobs write different columns of one picture, and
//! [`Pool`] lends each thread the buffers it works with.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut, Range};
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::Crew;

/// The caller alone.
pub(crate) struct Alone;

impl Crew for Alone {
    fn threads(&self) -> usize {
        1
    }
    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        (0..jobs).for_each(work);
    }
}

/// Pixels that are worth a job of their own: a smaller piece costs more to
/// hand over than to draw. (The tests cut their small pictures finely.)
const GRAIN: u64 = if cfg!(test) { 64 } else { 8192 };
/// Jobs for each thread: pieces differ in cost, and who is done early takes
/// another.
const PER_THREAD: usize = 3;

/// Into how many jobs `pixels` are cut for `crew`.
pub fn jobs(crew: &dyn Crew, pixels: u64) -> usize {
    match crew.threads() {
        0 | 1 => 1,
        n => (pixels / GRAIN).clamp(1, (n * PER_THREAD) as u64) as usize,
    }
}

/// Piece `i` of `n` nearly equal ones of `0..len`.
pub fn piece(len: usize, i: usize, n: usize) -> Range<usize> {
    len * i / n..len * (i + 1) / n
}

/// The parts of `values`, rows of `width`, that `rows` name: one after
/// another, without a gap.
pub fn cut<'a, T>(mut values: &'a mut [T], rows: impl Iterator<Item = Range<usize>>, width: usize) -> impl Iterator<Item = (Range<usize>, &'a mut [T])> {
    rows.map(move |r| {
        let (part, rest) = core::mem::take(&mut values).split_at_mut(r.len() * width);
        values = rest;
        (r, part)
    })
}

/// Things given away once each, by number, from any thread.
pub struct Parts<T>(Vec<(AtomicBool, UnsafeCell<Option<T>>)>);

// SAFETY: a part is touched only by who turned its flag, which one thread
// can.
unsafe impl<T: Send> Sync for Parts<T> {}

impl<T> FromIterator<T> for Parts<T> {
    fn from_iter<I: IntoIterator<Item = T>>(parts: I) -> Parts<T> {
        Parts(parts.into_iter().map(|p| (AtomicBool::new(false), UnsafeCell::new(Some(p)))).collect())
    }
}

impl<T> Parts<T> {
    /// Part `i`; panics when it was given away before.
    pub fn take(&self, i: usize) -> T {
        let (gone, part) = &self.0[i];
        assert!(!gone.swap(true, Ordering::AcqRel), "part {i} given away twice");
        // SAFETY: the flag was ours to turn, so nobody else is here.
        unsafe { (*part.get()).take() }.expect("a part that was not given away")
    }
}

/// Rows of `width` values that jobs write different columns of.
pub struct Grid<'a, T> {
    base: *mut T,
    width: usize,
    height: usize,
    of: PhantomData<&'a mut [T]>,
}

// SAFETY: `span` hands out disjoint pieces (its contract).
unsafe impl<T: Send> Sync for Grid<'_, T> {}

impl<'a, T> Grid<'a, T> {
    pub fn new(values: &'a mut [T], width: usize) -> Grid<'a, T> {
        Grid { base: values.as_mut_ptr(), width, height: values.len().checked_div(width).unwrap_or(0), of: PhantomData }
    }

    /// Columns `x` of row `y`.
    ///
    /// # Safety
    /// No other span with one of these values may be in use.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn span(&self, y: usize, x: Range<usize>) -> &mut [T] {
        assert!(y < self.height && x.start <= x.end && x.end <= self.width);
        // SAFETY: inside the slice; the caller answers for who else has it.
        unsafe { core::slice::from_raw_parts_mut(self.base.add(y * self.width + x.start), x.len()) }
    }
}

/// Buffers lent to whoever works, kept for the next time.
#[derive(Default)]
pub struct Pool<T>(Vec<(AtomicBool, UnsafeCell<T>)>);

// SAFETY: one is touched only by who turned its flag.
unsafe impl<T: Send> Sync for Pool<T> {}

impl<T: Default> Pool<T> {
    /// Room for `threads` borrowers at a time.
    pub fn reserve(&mut self, threads: usize) {
        while self.0.len() < threads.max(1) {
            self.0.push(Default::default());
        }
    }

    /// One nobody has; it waits for one if there are more borrowers than
    /// [`reserve`](Self::reserve) made room for.
    pub fn borrow(&self) -> Lent<'_, T> {
        assert!(!self.0.is_empty());
        loop {
            for (taken, item) in &self.0 {
                if !taken.load(Ordering::Relaxed) && !taken.swap(true, Ordering::Acquire) {
                    return Lent { taken, item };
                }
            }
            core::hint::spin_loop();
        }
    }
}

/// Lent by a [`Pool`]; dropping it gives it back.
pub struct Lent<'a, T> {
    taken: &'a AtomicBool,
    item: &'a UnsafeCell<T>,
}

impl<T> Deref for Lent<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the flag is ours until the drop.
        unsafe { &*self.item.get() }
    }
}

impl<T> DerefMut for Lent<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the flag is ours until the drop.
        unsafe { &mut *self.item.get() }
    }
}

impl<T> Drop for Lent<'_, T> {
    fn drop(&mut self) {
        self.taken.store(false, Ordering::Release);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::vec;

    /// Threads of the host, started for each run: as many as it says, but
    /// never more than eight.
    pub struct Threads(pub usize);

    impl Crew for Threads {
        fn threads(&self) -> usize {
            self.0
        }
        fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
            let next = AtomicUsize::new(0);
            let help = || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= jobs {
                        return;
                    }
                    work(i);
                }
            };
            std::thread::scope(|s| {
                for _ in 1..self.0.min(jobs).min(8) {
                    s.spawn(help);
                }
                help();
            });
        }
    }

    #[test]
    fn pieces_cover_everything_once() {
        for len in [0, 1, 7, 100] {
            for n in 1..9 {
                assert_eq!((0..n).flat_map(|i| piece(len, i, n)).collect::<Vec<_>>(), (0..len).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn a_small_piece_is_not_shared() {
        assert_eq!(jobs(&Threads(8), 100), 1);
        assert_eq!(jobs(&Threads(1), 1 << 30), 1);
        assert_eq!(jobs(&Threads(8), 1 << 30), 24);
        assert_eq!(jobs(&Threads(8), 3 * GRAIN), 3);
    }

    #[test]
    fn parts_and_spans_reach_their_jobs() {
        let mut out = vec![0usize; 40 * 30];
        let parts: Parts<_> = cut(&mut out, (0..7).map(|i| piece(30, i, 7)), 40).collect();
        Threads(4).run(7, &|i| {
            let (rows, part) = parts.take(i);
            part.iter_mut().zip(rows.start * 40..).for_each(|(v, i)| *v = i);
        });
        assert!(out.iter().enumerate().all(|(i, &v)| v == i));
        let grid = Grid::new(&mut out, 40);
        Threads(4).run(8, &|i| {
            for y in 0..30 {
                // SAFETY: each job has columns of its own.
                unsafe { grid.span(y, piece(40, i, 8)) }.fill(i);
            }
        });
        assert!(out.iter().enumerate().all(|(i, &v)| v == i % 40 / 5));
    }

    #[test]
    #[should_panic(expected = "twice")]
    fn a_part_is_given_once() {
        let parts: Parts<u8> = [1].into_iter().collect();
        assert_eq!(parts.take(0), 1);
        parts.take(0);
    }

    #[test]
    fn a_pool_lends_one_to_each() {
        let mut pool: Pool<usize> = Pool::default();
        pool.reserve(3);
        Threads(8).run(1000, &|_| *pool.borrow() += 1);
        assert_eq!((0..3).map(|_| core::mem::ManuallyDrop::new(pool.borrow())).map(|l| **l).sum::<usize>(), 1000);
    }
}
