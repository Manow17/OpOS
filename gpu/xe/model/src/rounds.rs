//! Loops that change nothing. A batch that jumps to itself, or polls a word
//! that nobody writes, stands for seconds of the chip's time: once a round
//! has left all as it was, the rounds after it are taken off the time left
//! instead of run.
//!
//! This is right because the model is locked while an engine runs: no other
//! engine and no register's write comes between two rounds. A processor that
//! writes memory meanwhile is seen at the engine's next turn.

use crate::decode::order::Order;
use crate::engine::{Level, Running};
use crate::Packet;
use alloc::vec::Vec;

/// Whether a command at most reads memory, and changes nothing but what a
/// [`Mark`] holds. A poll of a register is not among them: it may be a clock.
pub fn quiet(packet: &Packet) -> bool {
    match packet.name {
        // Bit 22 writes a register.
        "MI_NOOP" => packet.words[0] & 1 << 22 == 0,
        "MI_SEMAPHORE_WAIT" => !packet.fields.iter().any(|f| f.0 == "Register Poll Mode" && f.1 != 0),
        "MI_ARB_CHECK" | "MI_ARB_ON_OFF" | "MI_SET_PREDICATE" | "MI_BATCH_BUFFER_START" | "MI_BATCH_BUFFER_END" | "MI_CONDITIONAL_BATCH_BUFFER_END" => true,
        _ => false,
    }
}

/// Where a context was, and all that quiet commands change.
struct Mark {
    /// The place in the ring, and in each batch.
    head: u32,
    batches: Vec<Level>,
    order: Order,
    skip: bool,
    arbitrate: bool,
    /// The changes of the engine's cache of addresses.
    cache: u64,
    /// Commands left to run.
    left: u64,
}

/// What an engine did since the last command that changed something.
#[derive(Default)]
pub struct Rounds {
    mark: Option<Mark>,
    jumps: u32,
}

impl Rounds {
    /// Something changed, or may have.
    pub fn forget(&mut self) {
        *self = Rounds::default();
    }

    /// At a place an engine may come back to: if it was here before, as many
    /// whole rounds as fit are taken from `left`.
    pub fn pass(&mut self, running: &Running, head: u32, cache: u64, left: &mut u64) {
        let same = |m: &&Mark| {
            (m.head, m.cache, m.skip, m.arbitrate) == (head, cache, running.skip, running.arbitrate) && m.batches == running.batches && m.order == running.order
        };
        if let Some(mark) = self.mark.as_ref().filter(same) {
            *left %= mark.left - *left;
            return self.forget();
        }
        // A mark that moves on at 1, 2, 4... jumps meets a round of any
        // number of them.
        self.jumps = self.jumps.wrapping_add(1);
        if self.jumps.is_power_of_two() {
            self.mark = Some(Mark {
                head,
                batches: running.batches.clone(),
                order: running.order.clone(),
                skip: running.skip,
                arbitrate: running.arbitrate,
                cache,
                left: *left,
            });
        }
    }
}
