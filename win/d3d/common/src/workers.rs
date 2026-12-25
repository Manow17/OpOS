//! Threads for translating and compiling.

use crate::sync::{Condition, Lock, Thread, processors};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// However many processors there are. A program has threads of its own, too.
const MOST: usize = 16;

type Work = Box<dyn FnOnce() + Send>;

/// Threads for translating and compiling, below the program's own. They are
/// started when there is work for them, and sleep without it. The last clone
/// that goes ends them after the piece of work they are at; what waits is dropped.
#[derive(Clone, Default)]
pub struct Workers {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    shared: Arc<Shared>,
    threads: Lock<Vec<Thread>>,
}

#[derive(Default)]
struct Shared {
    list: Lock<List>,
    /// There is work, or the end.
    changed: Condition,
}

#[derive(Default)]
struct List {
    waiting: VecDeque<Work>,
    /// Threads that sleep, or were just woken.
    idle: usize,
    end: bool,
}

impl Workers {
    /// Runs `work` soon, on another thread; here if there is none to be had.
    pub fn run(&self, work: Box<dyn FnOnce() + Send>) {
        let Inner { shared, threads } = &*self.inner;
        let mut list = shared.list.lock();
        list.waiting.push_back(work);
        if list.idle >= list.waiting.len() {
            drop(list);
            shared.changed.wake_one();
            return;
        }
        drop(list);
        let mut threads = threads.lock();
        if threads.len() < processors().min(MOST) {
            let shared = shared.clone();
            threads.extend(Thread::start_below(move || shared.work()));
        }
        let none = threads.is_empty();
        drop(threads);
        if none {
            let work = shared.list.lock().waiting.pop_front();
            work.into_iter().for_each(|w| w());
        }
    }
}

impl Shared {
    fn work(&self) {
        let mut list = self.list.lock();
        while !list.end {
            match list.waiting.pop_front() {
                Some(work) => {
                    drop(list);
                    work();
                    list = self.list.lock();
                }
                None => {
                    list.idle += 1;
                    self.changed.sleep(&mut list);
                    list.idle -= 1;
                }
            }
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let waiting = {
            let mut list = self.shared.list.lock();
            list.end = true;
            core::mem::take(&mut list.waiting)
        };
        self.shared.changed.wake_all();
        drop(waiting);
        // They are waited for one by one, without the lock's help.
        self.threads.lock().clear();
    }
}
