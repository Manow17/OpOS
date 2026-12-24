//! What has to be set beside what the design wants, because of the chip's
//! faults: from Tiger Lake's manual, volume 14, assumed for Rocket Lake,
//! whose own list (its volume 5) names none for the engines. *H* and *U* are
//! the volume's two tables, with the printed page. One is no fault, but an
//! old way of the sampler's that the back end does not use (E194h).
//!
//! Left out, with the reason:
//! * power contexts that are not restored (H p.21, 25): both wakes are held,
//!   so power never goes;
//! * everything about the compute streamer beside the render engine (H p.9
//!   "GSYNC", p.16, p.19, p.24): it is never switched on;
//! * the position pipeline (H p.1, 15): not used;
//! * AMFS's speed (H p.8) and the counters' registers for programs (H p.19):
//!   not offered;
//! * the display's buffer timer (H p.32): the firmware lit the display;
//! * the context's own clock (H p.20): nothing reads it.
//!
//! Rules for commands stand where the ring's commands are made.

use crate::Mmio;
use crate::regs::{clear, set};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    /// The upper half chooses the bits: sets these.
    Set(u32),
    /// As `Set`, but clears them.
    Clear(u32),
    /// The manual gives the bits but not whether the upper half chooses
    /// them. Reading it back tells: a half that chooses reads as 0.
    SetSomehow(u32),
    /// These bits beside what the register holds.
    Or(u32),
    /// The whole register: what it reads as is wrong.
    Whole(u32),
}

pub struct Workaround {
    pub what: &'static str,
    pub place: &'static str,
    pub reg: u32,
    pub how: How,
}

const fn of(reg: u32, how: How, what: &'static str, place: &'static str) -> Workaround {
    Workaround { what, place, reg, how }
}

/// In the order they are applied.
pub const ALL: &[Workaround] = &[
    of(0x20EC, How::Set(1 << 1), "the fixed functions' clock never stops: state set in compute mode hangs, and writes to 7000h-7FFFh are lost", "vol 14 H p.23, p.27; U p.55, p.58"),
    of(0x20EC, How::Clear(1 << 0), "contexts change between draws, not inside one: a strip is taken up again wrongly", "vol 14 H p.25; U p.53"),
    of(0x20A0, How::Or(1 << 19), "the tessellator's clock never stops: hangs and torn triangles", "vol 14 H p.25, p.26; U p.53, p.59, p.62"),
    of(0x6604, How::Whole(0xE004_0000), "how long shader threads wait for a partner: hull and domain shaders hang", "vol 14 H p.9, p.15, p.24; U p.40, p.46, p.58"),
    of(0x7304, How::SetSomehow(1 << 9), "no colour pipe that knows of coarse shading: it hangs", "vol 14 H p.2; U p.37"),
    of(0x7010, How::SetSomehow(1 << 14), "no reordering of colour reads behind writes: it can lock up", "vol 14 H p.27, p.32; U p.54, p.61"),
    of(0x7010, How::SetSomehow(1 << 9), "wrong pixels with 16-bit depth", "vol 14 H p.11; U p.50"),
    of(0x7018, How::SetSomehow(1 << 13), "a hang with 16-bit depth", "vol 14 H p.1"),
    of(0x9550, How::SetSomehow(1 << 9), "no dynamic frequency ratio: wrong data", "vol 14 H p.22"),
    of(0xE4F4, How::SetSomehow(1 << 14), "no swapped early register reads: wrong values", "vol 14 H p.1; U p.42"),
    of(0xE4F4, How::SetSomehow(1 << 8), "constants are let go in order: a flush never ends", "vol 14 H p.9"),
    of(0xE48C, How::SetSomehow(1 << 9), "as above, for pushed constants", "vol 14 H p.11"),
    of(0xE18C, How::Set(1 << 15 | 1 << 0), "the sampler's small power mode and its own base address", "vol 14 H p.14, p.21; U p.35, p.52; vol 2c-2 p.1141"),
    of(0xE194, How::SetSomehow(1 << 0), "lines are lines, not areas one texel high", "vol 5 p.75"),
    of(0x94D4, How::Or(1 << 17 | 1 << 16), "the L3's clock never stops", "vol 2c-2 p.1204"),
];

impl Workaround {
    pub fn apply(&self, mmio: &dyn Mmio) {
        let reg = self.reg;
        match self.how {
            How::Set(bits) => mmio.write(reg, set(bits)),
            How::Clear(bits) => mmio.write(reg, clear(bits)),
            How::Whole(value) => mmio.write(reg, value),
            How::Or(bits) => mmio.write(reg, mmio.read(reg) | bits),
            How::SetSomehow(bits) => {
                let before = mmio.read(reg);
                mmio.write(reg, set(bits));
                if mmio.read(reg) & clear(bits) & !before != 0 {
                    // The upper half is like the lower: nothing was chosen.
                    mmio.write(reg, before | bits);
                }
            }
        }
    }

    /// What a new context sets of it, where the manual does not say that the
    /// register is the engine's and not the context's.
    pub fn in_context(&self, mmio: &dyn Mmio) -> Option<u32> {
        match self.how {
            How::Whole(value) => Some(value),
            How::SetSomehow(bits) => {
                let now = mmio.read(self.reg);
                Some(if now & clear(bits) != 0 { now } else { set(bits) })
            }
            _ => None,
        }
    }
}
