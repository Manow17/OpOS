//! The events of streams that were stopped.
//!
//! Measured on Windows 11: from the first Start on a client's event is set
//! every period until the client goes, after Stop too. A program whose
//! thread waits for the event without a limit, and only then looks whether
//! it is to end, relies on that. The mixer sets a stream's event only while
//! the stream runs, so for the others one thread does it here; there is one
//! as long as there are any.

use crate::os::{self, Event, Lock};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::ffi::c_void;

/// The mixer's period (ms).
const PERIOD: u32 = 10;

struct Stopped {
    events: Vec<Weak<Event>>,
    /// Whether the thread is there.
    ticking: bool,
}

static STOPPED: Lock<Stopped> = Lock::new(Stopped { events: Vec::new(), ticking: false });

/// The event's stream has stopped: it is set from here on until `leave`, or
/// until its client lets go of it.
pub fn join(event: &Arc<Event>) {
    let mut s = STOPPED.lock();
    s.events.push(Arc::downgrade(event));
    if !s.ticking {
        s.ticking = os::spawn(tick, core::ptr::null_mut());
    }
}

/// The event's stream runs again.
pub fn leave(event: &Arc<Event>) {
    let own = Arc::as_ptr(event);
    STOPPED.lock().events.retain(|e| e.as_ptr() != own);
}

unsafe extern "system" fn tick(_: *mut c_void) -> u32 {
    loop {
        os::sleep(PERIOD);
        let mut s = STOPPED.lock();
        s.events.retain(|e| e.upgrade().map(|e| e.set()).is_some());
        if s.events.is_empty() {
            s.ticking = false;
            return 0;
        }
    }
}
