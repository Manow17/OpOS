//! `\KernelObjects\LowMemoryCondition` and `HighMemoryCondition`: events that
//! are signaled while little, or much, memory is free.
//!
//! The limits are the ones Microsoft documents: low is 32 MiB for each 4 GiB
//! of memory, at most 64 MiB; high is three times that. Everyone who opens
//! one gets an event of its own, so that no program can signal another's. A
//! thread looks at the free memory while there are any.

use crate::mm::pmm;
use crate::proc::event::Event;
use crate::sched;
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

const DIRECTORY: &str = "\\KernelObjects\\";
const MIB: u64 = 1 << 20;
const LOOK_EVERY_MS: u64 = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Low,
    High,
}

impl Condition {
    /// The condition whose event has the NT path `path`.
    pub fn named(path: &str) -> Option<Condition> {
        let name = path.get(DIRECTORY.len()..)?;
        if !path[..DIRECTORY.len()].eq_ignore_ascii_case(DIRECTORY) {
            return None;
        }
        match name {
            n if n.eq_ignore_ascii_case("LowMemoryCondition") => Some(Condition::Low),
            n if n.eq_ignore_ascii_case("HighMemoryCondition") => Some(Condition::High),
            _ => None,
        }
    }

    fn holds(self) -> bool {
        let memory = pmm::stats();
        let low = (memory.managed / 128).min(64 * MIB);
        match self {
            Condition::Low => memory.free < low,
            Condition::High => memory.free >= 3 * low,
        }
    }
}

struct Watched {
    events: Vec<(Weak<Event>, Condition)>,
    /// The thread is there.
    looking: bool,
}

static WATCHED: SpinLock<Watched> = SpinLock::new(Watched { events: Vec::new(), looking: false });

/// The event that follows `condition` for as long as someone has it; None
/// without memory for it.
pub fn event(condition: Condition) -> Option<Arc<Event>> {
    let new = Arc::new(Event::new(true, condition.holds()));
    let (event, start) = {
        let mut w = WATCHED.lock();
        let known = w.events.iter().find(|(_, c)| *c == condition).and_then(|(e, _)| e.upgrade());
        if let Some(event) = known {
            return Some(event);
        }
        w.events.retain(|(_, c)| *c != condition);
        w.events.try_reserve(1).ok()?;
        w.events.push((Arc::downgrade(&new), condition));
        (new, !core::mem::replace(&mut w.looking, true))
    };
    if start {
        sched::spawn("memory-condition", look);
    }
    Some(event)
}

/// Whether `event` is one of those, which programs may not change.
pub fn follows(event: &Arc<Event>) -> bool {
    WATCHED.lock().events.iter().any(|(e, _)| core::ptr::eq(e.as_ptr(), Arc::as_ptr(event)))
}

fn look() {
    loop {
        sched::sleep_ms(LOOK_EVERY_MS);
        let (low, high) = (Condition::Low.holds(), Condition::High.holds());
        let mut at = 0;
        loop {
            // One at a time: an event may go with this reference to it, which
            // must not be under the lock.
            let next = {
                let mut w = WATCHED.lock();
                w.events.retain(|(e, _)| e.strong_count() != 0);
                if w.events.is_empty() {
                    w.looking = false;
                    return;
                }
                w.events.get(at).map(|(e, c)| (e.upgrade(), *c))
            };
            let Some((event, condition)) = next else { break };
            if let Some(event) = event {
                let holds = if condition == Condition::Low { low } else { high };
                if holds { event.set() } else { event.reset() };
            }
            at += 1;
        }
    }
}
