//! What went wrong while the device ran, and when: the periods whose
//! interrupt came late, those the mixer was late for, and the silence in a
//! stream whose program had not written in time.
//!
//! A pass notes them here without an allocation; the mixer writes them to
//! the log when the device has stopped. The sound tests compare them with
//! what is wrong in a recording: whatever is heard must have been counted.

use crate::memory;
use alloc::boxed::Box;

/// Whose fault it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// An interrupt came late.
    Host,
    /// The mixer came late.
    Own,
    /// The stream with this id had nothing to play.
    Stream(u32),
}

/// `count` periods, or a stream's frames of silence, from period `first` to
/// period `last` of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub by: By,
    pub first: u64,
    pub last: u64,
    pub count: u64,
}

/// How many are kept; the rest are only counted.
const ROOM: usize = 256;

pub struct Faults {
    kept: Box<[Fault]>,
    used: usize,
    more: u64,
}

impl Faults {
    pub(crate) fn new() -> Faults {
        Faults { kept: memory(ROOM, Fault { by: By::Host, first: 0, last: 0, count: 0 }), used: 0, more: 0 }
    }

    pub(crate) fn clear(&mut self) {
        (self.used, self.more) = (0, 0);
    }

    /// `count` more in periods `first` to `last`; what goes on from the
    /// period before is one fault with it.
    pub(crate) fn add(&mut self, by: By, first: u64, last: u64, count: u64) {
        if count == 0 {
            return;
        }
        if let Some(f) = self.kept[..self.used].iter_mut().rev().find(|f| f.by == by && first <= f.last + 1) {
            f.last = f.last.max(last);
            f.count += count;
        } else if self.used < ROOM {
            self.kept[self.used] = Fault { by, first, last, count };
            self.used += 1;
        } else {
            self.more += 1;
        }
    }

    /// The faults since the device was opened, in the order they were
    /// noticed, and how many more there were.
    pub fn all(&self) -> (&[Fault], u64) {
        (&self.kept[..self.used], self.more)
    }
}
