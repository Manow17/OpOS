//! The software scoreboard: which registers' values are still on their way, and
//! what an instruction's marks wait for. Gen12's hardware watches nothing itself.
//!
//! What the manual leaves open is taken the strict way, so that marks good
//! enough here are good enough under each way to read it:
//!
//! * A distance counts only the instructions that compute in order: not Send,
//!   Math, Sync, Nop, nor flow.
//! * A value stays unsafe however long ago it was computed, until a mark waits
//!   for it or for something later. A distance of 7 waits for all older ones.
//! * Giving a token anew does not wait for what had it before.
//!
//! Flags, accumulators, address registers and ip have no marks in the manual;
//! nothing is said about them here.

use super::region::{REGISTER, REGISTERS};
use opos_gputypes::Error;
use opos_xe_isa::{Depend, TokenUse};

const BYTES: usize = REGISTERS * REGISTER;

/// A bit for each byte of the registers.
#[derive(Clone, Copy)]
struct Bytes([u32; REGISTERS]);

impl Bytes {
    const NONE: Bytes = Bytes([0; REGISTERS]);

    fn add(&mut self, from: usize, to: usize) {
        (from..to).for_each(|b| self.0[b / REGISTER] |= 1 << (b % REGISTER));
    }

    fn any(&self, from: usize, to: usize) -> bool {
        (from..to).any(|b| self.0[b / REGISTER] >> (b % REGISTER) & 1 == 1)
    }

    fn join(&mut self, other: &Bytes) {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a |= b);
    }
}

/// What an instruction out of order still has to write and to read.
#[derive(Clone, Copy)]
struct Pending {
    busy: bool,
    writes: Bytes,
    reads: Bytes,
}

impl Pending {
    const NONE: Pending = Pending { busy: false, writes: Bytes::NONE, reads: Bytes::NONE };
}

pub struct Waits {
    written: [u32; BYTES], // the number of the instruction in order that wrote it last
    count: u32,            // of instructions in order so far
    done: u32,             // up to this one they have been waited for
    tokens: [Pending; 16],
    lost: Pending, // what no token stands for any more
}

const READ_EARLY: Error = Error::Invalid("a value read before it was waited for");
const WRITE_EARLY: Error = Error::Invalid("a register written before its last use was waited for");

impl Waits {
    pub fn new() -> Waits {
        Waits { written: [0; BYTES], count: 0, done: 0, tokens: [Pending::NONE; 16], lost: Pending::NONE }
    }

    /// Waits as the marks of an instruction say.
    pub fn wait(&mut self, depend: &Depend) -> Result<(), Error> {
        if depend.distance > 7 || depend.pipe != 0 {
            return Err(Error::Invalid("a distance the marks do not have"));
        }
        if depend.distance > 0 {
            self.done = self.done.max((self.count + 1).saturating_sub(depend.distance.into()));
        }
        match depend.token {
            Some((token, _)) if token > 15 => Err(Error::Invalid("a token the marks do not have")),
            Some((token, TokenUse::WaitWrite)) => Ok(self.finish(1 << token, true)),
            Some((token, TokenUse::WaitRead)) => Ok(self.finish(1 << token, false)),
            _ => Ok(()),
        }
    }

    /// Waits until these tokens' sources are read, or their results `written` too.
    pub fn finish(&mut self, tokens: u16, written: bool) {
        for (_, p) in self.tokens.iter_mut().enumerate().filter(|(i, p)| p.busy && tokens >> i & 1 == 1) {
            p.reads = Bytes::NONE;
            if written {
                *p = Pending::NONE;
            }
        }
    }

    fn pending(&self) -> impl Iterator<Item = &Pending> {
        self.tokens.iter().chain([&self.lost]).filter(|p| p.busy)
    }

    pub fn reads(&self, from: usize, to: usize) -> Result<(), Error> {
        let late = self.written[from..to].iter().any(|w| *w > self.done) || self.pending().any(|p| p.writes.any(from, to));
        if late { Err(READ_EARLY) } else { Ok(()) }
    }

    /// `ordered`: by an instruction in order, which cannot overtake the ones before it.
    pub fn writes(&self, from: usize, to: usize, ordered: bool) -> Result<(), Error> {
        let late = !ordered && self.written[from..to].iter().any(|w| *w > self.done)
            || self.pending().any(|p| p.writes.any(from, to) || p.reads.any(from, to));
        if late { Err(WRITE_EARLY) } else { Ok(()) }
    }

    /// An instruction in order wrote these.
    pub fn ordered(&mut self, wrote: impl Iterator<Item = (usize, usize)>) {
        self.count += 1;
        wrote.for_each(|(from, to)| self.written[from..to].fill(self.count));
    }

    /// An instruction out of order began.
    pub fn begin(&mut self, depend: &Depend, reads: &[(usize, usize)], writes: &[(usize, usize)]) {
        let mut new = Pending { busy: true, ..Pending::NONE };
        reads.iter().for_each(|r| new.reads.add(r.0, r.1));
        writes.iter().for_each(|w| new.writes.add(w.0, w.1));
        let place = match depend.token {
            Some((token, TokenUse::Set)) => {
                let before = core::mem::replace(&mut self.tokens[token as usize], Pending::NONE);
                if before.busy {
                    self.lose(&before);
                }
                &mut self.tokens[token as usize]
            }
            _ => return self.lose(&new),
        };
        *place = new;
    }

    fn lose(&mut self, p: &Pending) {
        self.lost.busy = true;
        self.lost.reads.join(&p.reads);
        self.lost.writes.join(&p.writes);
    }
}
