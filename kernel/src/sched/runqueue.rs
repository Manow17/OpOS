//! Per-CPU run queue: one FIFO per priority level plus a bitmap of the
//! non-empty levels, so picking the next thread is O(1).

use super::thread::{NOWHERE, Thread};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::sync::atomic::Ordering;

pub const LEVELS: usize = 32;

pub struct RunQueue {
    levels: [VecDeque<Arc<Thread>>; LEVELS],
    bitmap: u32,
    len: usize,
}

impl RunQueue {
    pub const fn new() -> Self {
        Self { levels: [const { VecDeque::new() }; LEVELS], bitmap: 0, len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    /// Queues `t` on this queue, that of CPU `cpu`; returns its priority.
    pub fn push(&mut self, t: Arc<Thread>, cpu: usize) -> u8 {
        // First where it is, then its priority: see `priority`.
        t.queued_on.store(cpu, Ordering::SeqCst);
        let priority = t.priority();
        t.queued_level.store(priority, Ordering::Relaxed);
        let p = usize::from(priority);
        self.levels[p].push_back(t);
        self.bitmap |= 1 << p;
        self.len += 1;
        priority
    }

    pub fn highest_priority(&self) -> Option<u8> {
        (self.bitmap != 0).then(|| 31 - self.bitmap.leading_zeros() as u8)
    }

    pub fn pop_highest(&mut self) -> Option<Arc<Thread>> {
        let p = usize::from(self.highest_priority()?);
        Some(self.take(p, 0))
    }

    /// Removes `t`, which is on this queue.
    pub fn remove(&mut self, t: &Thread) -> Arc<Thread> {
        let p = usize::from(t.queued_level.load(Ordering::Relaxed));
        let i = self.levels[p].iter().position(|q| core::ptr::eq(Arc::as_ptr(q), t)).expect("thread not on its queue");
        self.take(p, i)
    }

    /// The threads below priority `p`.
    pub fn below(&self, p: u8) -> impl Iterator<Item = &Arc<Thread>> {
        self.levels[..usize::from(p)].iter().flatten()
    }

    /// Those of priority `p` and above that are not pinned to a CPU.
    pub fn unpinned_from(&self, p: u8) -> impl Iterator<Item = &Arc<Thread>> {
        self.levels[usize::from(p)..].iter().flatten().filter(|t| t.affinity.is_none())
    }

    /// Removes the highest-priority thread that is not pinned to a CPU,
    /// has at least priority `min` and satisfies `ok`.
    pub fn take_unpinned(&mut self, min: u8, ok: impl Fn(&Thread) -> bool) -> Option<Arc<Thread>> {
        for p in (usize::from(min)..LEVELS).rev() {
            if self.bitmap & (1 << p) == 0 {
                continue;
            }
            if let Some(i) = self.levels[p].iter().position(|t| t.affinity.is_none() && ok(t)) {
                return Some(self.take(p, i));
            }
        }
        None
    }

    fn take(&mut self, p: usize, i: usize) -> Arc<Thread> {
        let t = self.levels[p].remove(i).expect("no such entry");
        t.queued_on.store(NOWHERE, Ordering::SeqCst);
        self.len -= 1;
        if self.levels[p].is_empty() {
            self.bitmap &= !(1 << p);
        }
        t
    }
}
