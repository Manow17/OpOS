//! What the tests put in the chip's place: registers that note every write
//! and answer the few questions a start asks, and memory.

use crate::regs::*;
use crate::{Frames, Mmio};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::Mutex;

#[derive(Default)]
struct State {
    values: BTreeMap<u32, u32>,
    writes: Vec<(u32, u32)>,
    /// What these read as, whatever is written.
    answers: BTreeMap<u32, u32>,
    /// These take every write whole.
    plain: BTreeSet<u32>,
}

/// Registers without a chip behind them.
#[derive(Default)]
pub struct Recorder(Mutex<State>);

/// Whether a register's upper half chooses the bits a write changes.
fn chooses(reg: u32) -> bool {
    let of_engine = [RENDER, COPY].iter().any(|b| [MODE, SUBMISSION, RESET_READY].contains(&reg.wrapping_sub(*b)));
    of_engine || [WAKE_COMMON, WAKE_RENDER, 0x20EC, 0x7010, 0x7018, 0x7304, 0x9550, 0xE18C, 0xE194, 0xE4F4, 0xE48C].contains(&reg)
}

impl Recorder {
    pub fn new() -> Arc<Recorder> {
        Arc::default()
    }

    /// The writes since the last call.
    pub fn writes(&self) -> Vec<(u32, u32)> {
        core::mem::take(&mut self.0.lock().unwrap().writes)
    }

    pub fn put(&self, reg: u32, value: u32) {
        self.0.lock().unwrap().values.insert(reg, value);
    }

    /// What `reg` holds, whatever it would answer.
    pub fn written(&self, reg: u32) -> u32 {
        self.0.lock().unwrap().values.get(&reg).copied().unwrap_or(0)
    }

    /// The upper half of `reg` does not choose bits.
    pub fn plain(&self, reg: u32) {
        self.0.lock().unwrap().plain.insert(reg);
    }

    /// `reg` reads as `value` from now on.
    pub fn answer(&self, reg: u32, value: u32) {
        self.0.lock().unwrap().answers.insert(reg, value);
    }
}

impl Mmio for Recorder {
    fn read(&self, reg: u32) -> u32 {
        let s = self.0.lock().unwrap();
        let value = |reg| s.values.get(&reg).copied().unwrap_or(0);
        if let Some(answer) = s.answers.get(&reg) {
            return *answer;
        }
        match reg {
            WAKE_COMMON_ACK => value(WAKE_COMMON),
            WAKE_RENDER_ACK => value(WAKE_RENDER),
            // Over at once.
            RESET | GLOBAL_FLUSH | DROP_RENDER | DROP_COPY | DROP_COUNTERS => 0,
            _ if [RENDER + MODE, COPY + MODE].contains(&reg) => value(reg) | (value(reg) & MODE_STOP) << 1,
            _ if [RENDER + RESET_READY, COPY + RESET_READY].contains(&reg) => value(reg) | (value(reg) & RESET_READY_ASK) << 1,
            _ => value(reg),
        }
    }

    fn write(&self, reg: u32, value: u32) {
        let mut s = self.0.lock().unwrap();
        s.writes.push((reg, value));
        let old = s.values.get(&reg).copied().unwrap_or(0);
        let new = if chooses(reg) && !s.plain.contains(&reg) { old & !(value >> 16) | value & value >> 16 } else { value };
        s.values.insert(reg, new);
    }
}

#[derive(Default)]
struct Pages {
    pages: BTreeMap<u64, Vec<u64>>,
    /// Addresses written and not flushed.
    dirty: BTreeSet<u64>,
    next: u64,
    room: u64,
    now: u64,
}

/// Memory that knows what was taken and what was not flushed; its clock goes
/// on by itself.
pub struct Memory(Mutex<Pages>);

impl Memory {
    pub fn new() -> Arc<Memory> {
        Arc::new(Memory(Mutex::new(Pages { next: 0x10_0000, room: u64::MAX, ..Pages::default() })))
    }

    /// So many pages can be taken from now on.
    pub fn room(&self, pages: u64) {
        self.0.lock().unwrap().room = pages;
    }

    pub fn taken(&self) -> usize {
        self.0.lock().unwrap().pages.len()
    }

    pub fn unflushed(&self) -> Vec<u64> {
        self.0.lock().unwrap().dirty.iter().copied().collect()
    }
}

impl Frames for Memory {
    fn take(&self) -> Option<u64> {
        let mut m = self.0.lock().unwrap();
        m.room = m.room.checked_sub(1)?;
        m.next += 4096;
        let at = m.next;
        m.pages.insert(at, vec![0; 512]);
        Some(at)
    }

    fn give(&self, frame: u64) {
        assert!(self.0.lock().unwrap().pages.remove(&frame).is_some(), "{frame:#x} was not taken");
    }

    fn read(&self, address: u64) -> u64 {
        self.0.lock().unwrap().pages[&(address & !4095)][(address & 4095) as usize / 8]
    }

    fn write(&self, address: u64, value: u64) {
        let mut m = self.0.lock().unwrap();
        m.pages.get_mut(&(address & !4095)).expect("a page that was taken")[(address & 4095) as usize / 8] = value;
        m.dirty.insert(address);
    }

    fn flush(&self, address: u64, bytes: u64) {
        self.0.lock().unwrap().dirty.retain(|a| !(address..address + bytes).contains(a));
    }

    fn now(&self) -> u64 {
        let mut m = self.0.lock().unwrap();
        m.now += 1000;
        m.now
    }
}
