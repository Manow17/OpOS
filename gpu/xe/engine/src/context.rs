//! A context: what the engine keeps of a queue while it runs others (vol 8
//! p.5, 6). The driver writes the part of the ring and the page table, which
//! are what a new image must have (vol 8 p.4).
//!
//! The engine's own part begins as zeros and is the engine's from the first
//! change of contexts on. Vol 8 p.6 lets software fill that part, though it
//! would rather have the engine skip it, by a bit whose place no manual gives.
//! The part is a list of commands that load registers, with MI_NOOP between
//! them (vol 9 p.54-63), and a zero is an MI_NOOP (vol 2a p.1025): nothing is
//! loaded, and the ring sets what a batch needs. No page says in so many words
//! that a part of zeros will do.

use crate::chip::Chip;
use crate::commands::PLACE;
use crate::regs::RENDER;
use crate::table::GlobalTable;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;

const PAGE: u64 = 4096;
/// Pages of the image, its page of reports among them. The manual gives the
/// render engine's part as 15Eh lines of 64 bytes (vol 2c-1 p.252) without
/// what the streamer adds; `Chip::check_sizes` compares.
pub const RENDER_PAGES: usize = 24;
pub const COPY_PAGES: usize = 4;
const RING_PAGES: usize = 4;
/// Jobs' places in the ring. One stays empty: a full ring looks like one.
pub const PLACES: u64 = (RING_PAGES * 4096 / (PLACE * 4)) as u64;

/// In the page of reports, which leaves these to the driver (vol 2d
/// "PPHWSP_LAYOUT"): the last job begun, and ended. Bit 5 is 0, as
/// `MI_FLUSH_DW` needs.
const BEGUN: u32 = 0x800;
const ENDED: u32 = 0x840;

/// Words of the ring's part, from the image's second page on (vol 9 p.54;
/// vol 8 p.49), by the register each pair loads: offsets from the engine's.
const LOAD: u32 = 0x1108_1000;
const CONTROL: u32 = 0x244;
const HEAD: u32 = 0x34;
const TAIL: u32 = 0x30;
const START: u32 = 0x38;
const RING_CONTROL: u32 = 0x3C;
const TOP: u32 = 0x270;
const TAIL_WORD: u64 = 6;

pub struct Context {
    chip: Arc<Chip>,
    table: Arc<GlobalTable>,
    image: Mapped,
    ring: Mapped,
    render: bool,
}

/// Pages with a global address.
struct Mapped {
    frames: Vec<u64>,
    at: u32,
}

impl Mapped {
    fn new(chip: &Chip, table: &GlobalTable, pages: usize) -> Result<Mapped, Error> {
        let mut m = Mapped { frames: Vec::with_capacity(pages), at: 0 };
        for _ in 0..pages {
            match chip.frames.take() {
                Some(f) => m.frames.push(f),
                None => break,
            }
        }
        let mapped = if m.frames.len() == pages { table.map(&m.frames, false) } else { Err(Error::NoMemory) };
        match mapped {
            Ok(at) => m.at = at,
            Err(e) => {
                m.give(chip);
                return Err(e);
            }
        }
        Ok(m)
    }

    fn give(&mut self, chip: &Chip) {
        for f in self.frames.drain(..) {
            chip.frames.give(f);
        }
    }

    fn physical(&self, byte: u64) -> u64 {
        self.frames[(byte / PAGE) as usize] + byte % PAGE
    }
}

impl Context {
    /// With the page table at `top`.
    pub fn new(chip: &Arc<Chip>, table: &Arc<GlobalTable>, base: u32, top: u64) -> Result<Context, Error> {
        let render = base == RENDER;
        let ring = Mapped::new(chip, table, RING_PAGES)?;
        let image = match Mapped::new(chip, table, if render { RENDER_PAGES } else { COPY_PAGES }) {
            Ok(i) => i,
            Err(e) => {
                let mut ring = ring;
                table.unmap(ring.at, RING_PAGES as u32);
                ring.give(chip);
                return Err(e);
            }
        };
        let c = Context { chip: chip.clone(), table: table.clone(), image, ring, render };
        for f in &c.image.frames {
            c.chip.frames.flush(*f, PAGE);
        }
        c.write_ring_part(top, 0, 0);
        Ok(c)
    }

    /// Its global address: what a list names it by.
    pub fn address(&self) -> u32 {
        self.image.at
    }

    pub fn begun_address(&self) -> u32 {
        self.image.at + BEGUN
    }

    pub fn ended_address(&self) -> u32 {
        self.image.at + ENDED
    }

    /// The last job that has begun, and ended.
    pub fn begun(&self) -> u64 {
        self.chip.frames.read(self.image.physical(u64::from(BEGUN)))
    }

    pub fn ended(&self) -> u64 {
        self.chip.frames.read(self.image.physical(u64::from(ENDED)))
    }

    /// Puts a job's words into place `n`. The engine must not be there.
    pub fn put(&self, n: u64, words: &[u32]) {
        let start = n % PLACES * (PLACE as u64 * 4);
        for (i, pair) in words.chunks(2).enumerate() {
            let pair = u64::from(pair[0]) | u64::from(pair.get(1).copied().unwrap_or(0)) << 32;
            self.chip.frames.write(self.ring.physical(start + i as u64 * 8), pair);
        }
        self.chip.frames.flush(self.ring.physical(start), PLACE as u64 * 4);
    }

    /// The commands reach to place `n` now. The engine learns it when the
    /// context is next in a list.
    pub fn set_tail(&self, n: u64) {
        self.set(TAIL_WORD, TAIL, offset(n));
        self.chip.frames.flush(self.image.physical(PAGE + TAIL_WORD * 4), 8);
    }

    /// Makes the image new, for a context whose engine's state is lost: it
    /// goes on at place `head`. Batches rely on nothing that is lost.
    pub fn renew(&self, top: u64, head: u64, tail: u64) {
        for f in &self.image.frames[1..] {
            for at in (0..PAGE).step_by(8) {
                self.chip.frames.write(f + at, 0);
            }
            self.chip.frames.flush(*f, PAGE);
        }
        self.write_ring_part(top, head, tail);
    }

    fn write_ring_part(&self, top: u64, head: u64, tail: u64) {
        let ring = [
            // (All bits of it are chosen by its upper half: none.)
            (CONTROL, 0),
            (HEAD, offset(head)),
            (TAIL, offset(tail)),
            (START, self.ring.at),
            (RING_CONTROL, (RING_PAGES as u32 - 1) << 12 | 1),
            // Where a batch stood; batches run around it: none.
            (0x168, 0), (0x140, 0), (0x110, 0), (0x1C0, 0), (0x1C4, 0), (0x1C8, 0), (0x180, 0), (0x2B4, 0),
        ];
        // The context's clock, and four pointers of which the last alone is
        // used: the page table's top.
        let table = [
            (0x3A8, 0),
            (0x28C, 0), (0x288, 0), (0x284, 0), (0x280, 0), (0x27C, 0), (0x278, 0),
            (TOP + 4, (top >> 32) as u32), (TOP, top as u32),
        ];
        self.load(0, &ring);
        self.load(0x20, &table);
        if self.render {
            // An odd number of words before the pairs here, and an even one
            // everywhere else.
            let words = [load(3), 0x1B0, 0, 0x5A8, 0, 0x5AC, 0, 0];
            for (i, w) in words.chunks(2).enumerate() {
                self.set(0x34 + 2 * i as u64, w[0], w[1]);
            }
        }
        // Power: no wish.
        self.load(0x40, &[(0xC8, 0)]);
        self.chip.frames.flush(self.image.frames[1], 0x50 * 4);
    }

    /// Words that load registers, from `word` on: one that does nothing, the
    /// command, the pairs.
    fn load(&self, word: u64, pairs: &[(u32, u32)]) {
        self.set(word, 0, load(pairs.len() as u32));
        for (i, (reg, value)) in pairs.iter().enumerate() {
            self.set(word + 2 + 2 * i as u64, *reg, *value);
        }
    }

    fn set(&self, word: u64, low: u32, high: u32) {
        self.chip.frames.write(self.image.physical(PAGE + word * 4), u64::from(high) << 32 | u64::from(low));
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        for m in [&mut self.image, &mut self.ring] {
            self.table.unmap(m.at, m.frames.len() as u32);
            m.give(&self.chip);
        }
    }
}

/// The command for so many registers: all are written, whatever they held,
/// at offsets from the engine's own.
fn load(registers: u32) -> u32 {
    LOAD | (2 * registers - 1)
}

/// Bytes into the ring of place `n`.
fn offset(n: u64) -> u32 {
    (n % PLACES) as u32 * (PLACE as u32 * 4)
}
