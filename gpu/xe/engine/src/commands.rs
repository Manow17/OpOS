//! What the ring says around each job, word for word (vol 2a; the pages of
//! each command's name). Global addresses throughout: a ring may use them, a
//! program's batch may not.

use crate::kinds::{SPLIT, TILES};
use crate::regs::{L3_SPLIT, L3_TILES};
use crate::workarounds;
use crate::Mmio;
use alloc::vec;
use alloc::vec::Vec;

const MI_NOOP: u32 = 0;
const MI_USER_INTERRUPT: u32 = 0x02 << 23;
const MI_LOAD_REGISTER_IMM: u32 = 0x22 << 23;
const MI_FLUSH_DW: u32 = 0x26 << 23 | 3;
const MI_BATCH_BUFFER_START: u32 = 0x31 << 23 | 1;
/// The batch's addresses are the device's own, and it may do nothing that
/// needs a privilege.
const BATCH_OWN_ADDRESSES: u32 = 1 << 8;

/// `MI_FLUSH_DW`: forget addresses (needs the write), write eight bytes.
const FLUSH_ADDRESSES: u32 = 1 << 18;
const FLUSH_WRITE: u32 = 1 << 14;
/// In its address: a global one.
const FLUSH_GLOBAL: u32 = 1 << 2;

const PIPE_CONTROL: u32 = 3 << 29 | 3 << 27 | 2 << 24 | 4;
/// In its first word: the data port's own caches are written back.
const DATA_PORT: u32 = 1 << 9;
/// In its second.
const DEPTH: u32 = 1 << 0;
const STATE: u32 = 1 << 2;
const VERTICES: u32 = 1 << 4;
const DATA: u32 = 1 << 5;
const TEXTURES: u32 = 1 << 10;
const INSTRUCTIONS: u32 = 1 << 11;
const COLOUR: u32 = 1 << 12;
const DEPTH_STALL: u32 = 1 << 13;
const WRITE: u32 = 1 << 14;
const ADDRESSES: u32 = 1 << 18;
const STALL: u32 = 1 << 20;
const GLOBAL: u32 = 1 << 24;
const TILE_CACHE: u32 = 1 << 28;
const COMMANDS: u32 = 1 << 29;

/// Words of a job's place in the ring: each job has one of the same size.
pub const PLACE: usize = 128;

/// One job: where it says that it has begun and ended, what it writes there,
/// and the program's batch, if it is not a job of nothing.
pub struct Job {
    pub begun: u32,
    pub ended: u32,
    pub number: u64,
    pub batch: Option<u64>,
}

fn halves(v: u64) -> [u32; 2] {
    [v as u32, (v >> 32) as u32]
}

fn pipe_control(out: &mut Vec<u32>, first: u32, second: u32, address: u32, data: u64) {
    out.extend([PIPE_CONTROL | first, second, address, 0]);
    out.extend(halves(data));
}

fn flush(out: &mut Vec<u32>, more: u32, address: u32, data: u64) {
    out.extend([MI_FLUSH_DW | FLUSH_WRITE | more, address | FLUSH_GLOBAL, 0]);
    out.extend(halves(data));
}

fn load_registers(out: &mut Vec<u32>, pairs: &[(u32, u32)]) {
    out.push(MI_LOAD_REGISTER_IMM | (2 * pairs.len() as u32 - 1));
    out.extend(pairs.iter().flat_map(|&(reg, value)| [reg, value]));
}

fn start_batch(out: &mut Vec<u32>, batch: Option<u64>) {
    if let Some(at) = batch {
        out.push(MI_BATCH_BUFFER_START | BATCH_OWN_ADDRESSES);
        out.extend(halves(at));
    }
}

fn whole(mut out: Vec<u32>) -> Vec<u32> {
    debug_assert!(out.len() <= PLACE);
    out.resize(PLACE, MI_NOOP);
    out
}

impl Job {
    /// On the render engine, which gets `registers`.
    pub fn render(&self, registers: &[(u32, u32)]) -> Vec<u32> {
        let mut out = Vec::with_capacity(PLACE);
        // The caches of state are dropped only after a stall (vol 14 H p.24);
        // the constants' with the data port's flush and the state's drop, not
        // with their own bit (vol 14 H p.19).
        pipe_control(&mut out, 0, STALL | DEPTH_STALL, 0, 0);
        pipe_control(&mut out, DATA_PORT, STALL | ADDRESSES | COMMANDS | INSTRUCTIONS | TEXTURES | VERTICES | STATE, 0, 0);
        load_registers(&mut out, registers);
        pipe_control(&mut out, 0, STALL | GLOBAL | WRITE, self.begun, self.number);
        start_batch(&mut out, self.batch);
        // Depth is flushed only with its stall (vol 14 H p.4).
        let all = STALL | COLOUR | DEPTH | DEPTH_STALL | DATA | TILE_CACHE;
        pipe_control(&mut out, DATA_PORT, all | GLOBAL | WRITE, self.ended, self.number);
        out.push(MI_USER_INTERRUPT);
        whole(out)
    }

    /// On the copy engine.
    pub fn copy(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(PLACE);
        flush(&mut out, FLUSH_ADDRESSES, self.begun, self.number);
        start_batch(&mut out, self.batch);
        flush(&mut out, 0, self.ended, self.number);
        out.push(MI_USER_INTERRUPT);
        whole(out)
    }
}

/// Registers the ring sets before each batch on the render engine: the L3's
/// split, which a batch may have changed, and those workarounds of which the
/// manual does not say whether they are a context's.
pub fn registers(mmio: &dyn Mmio) -> Vec<(u32, u32)> {
    let mut pairs = vec![(L3_SPLIT, SPLIT), (L3_TILES, TILES)];
    for w in workarounds::ALL {
        let Some(value) = w.in_context(mmio) else { continue };
        // (A plain register is there with all its bits already.)
        if !pairs.contains(&(w.reg, value)) {
            pairs.push((w.reg, value));
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOB: Job = Job { begun: 0x8000_0800, ended: 0x8000_0840, number: 0x1_0000_0007, batch: Some(0x12_3456_7000) };

    /// The words, written out from the manual's tables.
    #[test]
    fn a_job_on_the_render_engine() {
        let words = JOB.render(&[(L3_SPLIT, SPLIT), (L3_TILES, TILES)]);
        assert_eq!(words.len(), PLACE);
        assert_eq!(words[..6], [0x7A00_0004, 0x0010_2000, 0, 0, 0, 0]);
        assert_eq!(words[6..12], [0x7A00_0204, 0x2014_0C14, 0, 0, 0, 0]);
        assert_eq!(words[12..17], [0x1100_0003, 0xB134, 0xC800_0020, 0xB138, 0x44]);
        assert_eq!(words[17..23], [0x7A00_0004, 0x0110_4000, 0x8000_0800, 0, 7, 1]);
        assert_eq!(words[23..26], [0x1880_0101, 0x3456_7000, 0x12]);
        assert_eq!(words[26..32], [0x7A00_0204, 0x1110_7021, 0x8000_0840, 0, 7, 1]);
        assert_eq!(words[32], 0x0100_0000);
        assert!(words[33..].iter().all(|w| *w == 0));
    }

    #[test]
    fn a_job_on_the_copy_engine() {
        let words = JOB.copy();
        assert_eq!(words[..5], [0x1304_4003, 0x8000_0804, 0, 7, 1]);
        assert_eq!(words[5..8], [0x1880_0101, 0x3456_7000, 0x12]);
        assert_eq!(words[8..13], [0x1300_4003, 0x8000_0844, 0, 7, 1]);
        assert_eq!(words[13], 0x0100_0000);
        let nothing = Job { batch: None, ..JOB }.copy();
        assert_eq!(nothing[5..10], words[8..13]);
    }

    /// Registers of which nobody says whose they are are set each time.
    #[test]
    fn before_each_batch() {
        let r = crate::recorder::Recorder::new();
        let pairs = registers(&*r);
        let which: Vec<u32> = pairs.iter().map(|p| p.0).collect();
        assert_eq!(which, [0xB134, 0xB138, 0x6604, 0x7304, 0x7010, 0x7010, 0x7018, 0x9550, 0xE4F4, 0xE4F4, 0xE48C, 0xE194]);
        assert_eq!(r.writes(), []);
        assert_eq!(JOB.render(&pairs)[12], 0x1100_0017);
    }
}
