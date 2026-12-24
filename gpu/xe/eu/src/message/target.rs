//! What a pixel shader's thread puts out: colours, coverage and depth, held
//! until the thread is done.

use super::{Message, Seat};
use crate::state::surface::bits;
use opos_gputypes::Error;
use opos_xe_isa::Instr;

/// Slots a thread has.
pub const SLOTS: usize = 16;

/// A number a slot.
pub type Row = [u32; SLOTS];

pub struct Outputs {
    /// The thread runs for each sample, and its messages must say so.
    pub per_sample: bool,
    /// The thread's first two registers as they were given to it: what a
    /// message without a header goes by.
    pub start: [u32; 16],
    pub colors: [[Row; 4]; 8],
    /// The second colour of blending with two.
    pub second: [Row; 4],
    /// The first target's alpha, where another target's message carries it.
    pub alpha: Option<Row>,
    pub coverage: Row,
    pub depth: Row,
    /// The slots each target was written for.
    pub written: [u32; 8],
    /// The slots that any message was for.
    pub lit: u32,
    /// The message that says it is the last one came.
    pub last: bool,
}

impl Default for Outputs {
    fn default() -> Outputs {
        Outputs {
            per_sample: false,
            start: [0; 16],
            colors: [[[0; SLOTS]; 4]; 8],
            second: [[0; SLOTS]; 4],
            alpha: None,
            coverage: [u32::MAX; SLOTS],
            depth: [0; SLOTS],
            written: [0; 8],
            lit: 0,
            last: false,
        }
    }
}

/// Bits of the header's first word.
const STENCIL: u32 = 14;
const DEPTH: u32 = 13;
const COVERAGE: u32 = 12;
const ALPHA: u32 = 11;

pub fn target(m: &Message, seat: &mut Seat, i: &Instr) -> Result<(), Error> {
    let out = seat.outputs.as_deref_mut().ok_or(Error::Invalid("a colour from a thread that has no pixels"))?;
    // Colours read back, halves, colours by sample from a thread by pixel.
    if m.bits(17, 14) != 0xc || m.bits(30, 30) == 1 || m.bits(13, 13) == 1 && !out.per_sample {
        return Err(Error::Unsupported);
    }
    if out.per_sample && m.bits(13, 13) == 0 {
        return Err(Error::Invalid("a colour of one sample whose message is for all of them"));
    }
    let (wide, dual) = match m.bits(10, 8) {
        0 => (2, false),
        1 => (0, false),
        2 | 3 => (1, true),
        4 => (1, false),
        _ => return Err(Error::Invalid("a colour's message of a reserved kind")),
    };
    // The upper eight slots: a dual message names them, another one's
    // instruction does.
    let first = if dual { (m.bits(10, 8) as usize - 2) * 8 } else { usize::from(i.first_lane) };
    let count = if wide == 1 { 8 } else { SLOTS };
    if first + count > SLOTS || m.bits(11, 11) == 1 {
        return Err(Error::Invalid("a colour for slots that are not there"));
    }

    let head = if m.header() { 2 } else { 0 };
    let (control, index, mut live) = if m.header() {
        // What a header must repeat: where the pixels are.
        if (1..6).any(|n| m.word(8 + n) != out.start[8 + n]) {
            return Err(Error::Invalid("a header that moves its pixels"));
        }
        let masks = m.word(15);
        (m.word(0), m.word(2) & 7, (masks & masks >> 16 & 0xffff) >> first)
    } else {
        (out.start[0], bits(m.extended, 14, 12), m.live)
    };
    live &= (1 << count) - 1;
    if m.header() && index != bits(m.extended, 14, 12) {
        return Err(Error::Invalid("a header and a descriptor that name two targets"));
    }
    if control >> STENCIL & 1 == 1 {
        return Err(Error::Unsupported);
    }
    let alpha = bits(m.extended, 15, 15) == 1 || m.header() && control >> ALPHA & 1 == 1;
    let coverage = control >> COVERAGE & 1 == 1;
    let depth = control >> DEPTH & 1 == 1;
    if alpha && (dual || wide == 0) {
        return Err(Error::Invalid("a colour's message that cannot carry the first alpha"));
    }

    // The parts one after another.
    let mut next = head;
    let mut part = |registers: usize| {
        let at = next;
        next += registers;
        at * 8
    };
    let alpha = alpha.then(|| part(wide));
    let coverage = coverage.then(|| part(1));
    let color = part(if wide == 0 { 1 } else { 4 * wide });
    let second = dual.then(|| part(4));
    let depth = depth.then(|| part(wide.max(1) + usize::from(wide == 0)));
    let length = next;
    m.expect(length, 0)?;

    let index = index as usize;
    for slot in (0..count).filter(|s| live >> s & 1 == 1) {
        let to = first + slot;
        if let Some(at) = alpha {
            out.alpha.get_or_insert([0; SLOTS])[to] = m.word(at + slot);
        }
        if let Some(at) = coverage {
            out.coverage[to] = m.word(at + slot / 2) >> (slot % 2 * 16) & 0xffff;
        }
        for c in 0..4 {
            out.colors[index][c][to] = m.word(if wide == 0 { color + c } else { color + c * wide * 8 + slot });
            if let Some(at) = second {
                out.second[c][to] = m.word(at + c * 8 + slot);
            }
        }
        if let Some(at) = depth {
            out.depth[to] = m.word(at + slot);
        }
        out.lit |= 1 << to;
        // A target of nothing takes everything but the colour.
        if bits(m.extended, 20, 20) == 0 {
            out.written[index] |= 1 << to;
        }
    }
    out.last |= m.bits(12, 12) == 1;
    Ok(())
}
