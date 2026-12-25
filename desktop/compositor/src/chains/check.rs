//! What the harness checks (`gpuchain.exe` and `gpudesk.exe` start `opcomp
//! desktop checks`; nothing turns it on later): that no picture changes
//! between its first reading and its release, and how long one takes from
//! `ready` to the screen.

use crate::{say, sys};
use opos_gfx::Frame;

/// The command line's last word.
const WORD: &str = " checks";

/// Whether the harness checks.
pub fn is_on() -> bool {
    sys::arguments().trim_end().ends_with(WORD)
}

/// A picture's pixels when it was first read.
pub struct Seen {
    hash: u64,
    /// Its latency was counted.
    timed: bool,
}

pub struct Check {
    on: bool,
    pictures: u64,
    changed: u64,
    /// Of the pictures that carry the time they were drawn: how many, and
    /// their latencies' sum and maximum, in microseconds.
    times: (u64, u64, u64),
}

/// The pixels of `f` (FNV-1a, eight bytes at a time).
fn hash(f: &Frame) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for y in 0..f.height as usize {
        for x in (0..f.width as usize & !1).step_by(2) {
            // SAFETY: inside the picture, which is mapped (see `Frame`);
            // the program may write it at the same time, if it is wrong.
            let v = unsafe { f.base.byte_add(y * f.stride as usize).add(x).cast::<u64>().read_volatile() };
            h = (h ^ v).wrapping_mul(0x0100_0000_01B3).rotate_left(29);
        }
    }
    h
}

/// The counter's value in the first two pixels, if they hold one: a
/// program that is timed writes it there, and its complement below.
fn stamp(f: &Frame) -> Option<u64> {
    if f.width < 2 || f.height < 2 {
        return None;
    }
    // SAFETY: as above.
    let (t, not) = unsafe { (f.base.cast::<u64>().read_volatile(), f.base.byte_add(f.stride as usize).cast::<u64>().read_volatile()) };
    (t == !not).then_some(t)
}

impl Check {
    pub fn new() -> Check {
        Check { on: is_on(), pictures: 0, changed: 0, times: (0, 0, 0) }
    }

    /// A picture is about to be read.
    pub fn begin(&self, f: &Frame) -> Option<Seen> {
        self.on.then(|| Seen { hash: hash(f), timed: false })
    }

    /// The picture is on the screen.
    pub fn on_screen(&mut self, f: &Frame, seen: &mut Option<Seen>) {
        let Some(seen) = seen.as_mut().filter(|s| !s.timed) else { return };
        seen.timed = true;
        if let Some(t) = stamp(f) {
            let us = sys::us(sys::now().saturating_sub(t));
            self.times = (self.times.0 + 1, self.times.1 + us, self.times.2.max(us));
        }
    }

    /// The picture is given back.
    pub fn end(&mut self, f: &Frame, seen: Option<Seen>) {
        let Some(seen) = seen else { return };
        self.pictures += 1;
        if hash(f) != seen.hash {
            self.changed += 1;
            say!("opcomp: chain {}: picture {} changed while it was read", f.chain, f.serial);
        }
    }

    /// No window has a chain any more: says what was found.
    pub fn report(&mut self) {
        if !self.on || self.pictures == 0 {
            return;
        }
        let (n, sum, most) = self.times;
        say!("OPOS-CHAINS read={} changed={}", self.pictures, self.changed);
        say!("OPOS-METRIC chain_latency us={} max_us={most} pictures={n}", sum / n.max(1));
        *self = Check::new();
    }
}
