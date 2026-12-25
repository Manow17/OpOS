//! The steps of a request that wait their turn, and who is at the request:
//! that it is closed is told once, by the last of them to go, so that
//! nothing is told after it.

use crate::lock::Lock;
use alloc::collections::VecDeque;

struct State<S> {
    waiting: VecDeque<S>,
    /// A thread takes one step after another.
    running: bool,
    /// How many are at the request.
    inside: usize,
    closed: bool,
}

pub struct Queue<S>(Lock<State<S>>);

impl<S> Queue<S> {
    pub const fn new() -> Queue<S> {
        Queue(Lock::new(State { waiting: VecDeque::new(), running: false, inside: 0, closed: false }))
    }

    /// Someone comes to the request; false once it is closed.
    #[must_use]
    pub fn enter(&self) -> bool {
        let mut state = self.0.lock();
        state.inside += usize::from(!state.closed);
        !state.closed
    }

    /// Someone who entered goes; true if that one is to tell the end.
    #[must_use]
    pub fn leave(&self) -> bool {
        let mut state = self.0.lock();
        state.inside -= 1;
        state.closed && state.inside == 0
    }

    /// The request is closed; true if nobody is at it, so that the end is to
    /// be told at once.
    #[must_use]
    pub fn close(&self) -> bool {
        let mut state = self.0.lock();
        state.closed = true;
        state.inside == 0
    }

    /// Enters as the thread that takes the steps; false once it is closed.
    #[must_use]
    pub fn occupy(&self) -> bool {
        let entered = self.enter();
        self.0.lock().running |= entered;
        entered
    }

    /// Lets a step wait; true if there is no thread yet that takes it.
    #[must_use]
    pub fn add(&self, step: S) -> bool {
        let mut state = self.0.lock();
        state.waiting.push_back(step);
        !core::mem::replace(&mut state.running, true)
    }

    /// The next step, for the thread that takes them; it is done if there is
    /// none.
    pub fn next(&self) -> Option<S> {
        let mut state = self.0.lock();
        let step = state.waiting.pop_front();
        state.running = step.is_some();
        step
    }

    /// There is no thread for the steps.
    pub fn clear(&self) {
        let mut state = self.0.lock();
        state.waiting.clear();
        state.running = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_wait() {
        let q = Queue::new();
        assert!(q.enter() && q.add(1) && !q.add(2));
        assert_eq!((q.next(), q.next(), q.next()), (Some(1), Some(2), None));
        assert!(q.add(3), "a new thread is wanted");
        q.clear();
        assert_eq!(q.next(), None);
        assert!(q.occupy() && !q.add(4));
    }

    #[test]
    fn the_last_tells_the_end() {
        let q = Queue::<()>::new();
        assert!(q.close() && !q.enter() && !q.occupy(), "nobody was there, and nobody comes");
        let q = Queue::<()>::new();
        assert!(q.enter() && q.enter() && !q.leave() && !q.close());
        assert!(!q.enter());
        assert!(q.leave());
    }
}
