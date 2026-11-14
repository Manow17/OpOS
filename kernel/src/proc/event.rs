//! NT event objects: notification (manual-reset) and synchronization
//! (auto-reset) events. Their state is dispatcher state (see
//! [`super::dispatcher`]).

use super::dispatcher::{self, DCell, Header, Waitable};
use alloc::sync::Arc;

pub struct Event {
    pub(crate) manual: bool,
    pub(crate) header: DCell<Header>,
}

impl Event {
    pub fn new(manual_reset: bool, signaled: bool) -> Self {
        Self { manual: manual_reset, header: DCell::new(Header::new(i32::from(signaled))) }
    }

    /// Signals the event and satisfies the waits it allows; returns the
    /// previous state.
    pub fn set(self: &Arc<Self>) -> bool {
        self.set_locked(&mut dispatcher::lock())
    }

    /// [`set`](Self::set) with the dispatcher lock held.
    pub fn set_locked(self: &Arc<Self>, g: &mut dispatcher::Guard) -> bool {
        let h = self.header.get(g);
        let previous = h.signal > 0;
        h.signal = 1;
        dispatcher::wake_waiters(g, &Waitable::Event(self.clone()));
        previous
    }

    /// Clears the event; returns the previous state.
    pub fn reset(&self) -> bool {
        let mut g = dispatcher::lock();
        let h = self.header.get(&mut g);
        core::mem::replace(&mut h.signal, 0) > 0
    }

    /// Satisfies the waits a signaled event would, then clears it
    /// (NtPulseEvent); returns the previous state.
    pub fn pulse(self: &Arc<Self>) -> bool {
        let mut g = dispatcher::lock();
        let previous = core::mem::replace(&mut self.header.get(&mut g).signal, 1) > 0;
        dispatcher::wake_waiters(&mut g, &Waitable::Event(self.clone()));
        self.header.get(&mut g).signal = 0;
        previous
    }

    pub fn is_set(&self) -> bool {
        let mut g = dispatcher::lock();
        self.header.get(&mut g).signal > 0
    }
}
