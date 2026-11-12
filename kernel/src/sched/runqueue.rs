//! Per-CPU run queue: one FIFO per priority level plus a bitmap of the
//! non-empty levels, so picking the next thread is O(1).

use super::thread::Thread;
use alloc::collections::VecDeque;
use alloc::sync::Arc;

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

    pub fn push(&mut self, t: Arc<Thread>) {
        let p = usize::from(t.priority);
        self.levels[p].push_back(t);
        self.bitmap |= 1 << p;
        self.len += 1;
    }

    pub fn highest_priority(&self) -> Option<u8> {
        (self.bitmap != 0).then(|| 31 - self.bitmap.leading_zeros() as u8)
    }

    pub fn pop_highest(&mut self) -> Option<Arc<Thread>> {
        let p = usize::from(self.highest_priority()?);
        let t = self.levels[p].pop_front();
        self.after_remove(p);
        t
    }

    /// Removes the highest-priority thread that is not pinned to a CPU and
    /// satisfies `ok`.
    pub fn take_unpinned(&mut self, ok: impl Fn(&Thread) -> bool) -> Option<Arc<Thread>> {
        for p in (0..LEVELS).rev() {
            if self.bitmap & (1 << p) == 0 {
                continue;
            }
            if let Some(i) = self.levels[p].iter().position(|t| t.affinity.is_none() && ok(t)) {
                let t = self.levels[p].remove(i);
                self.after_remove(p);
                return t;
            }
        }
        None
    }

    fn after_remove(&mut self, p: usize) {
        self.len -= 1;
        if self.levels[p].is_empty() {
            self.bitmap &= !(1 << p);
        }
    }
}
