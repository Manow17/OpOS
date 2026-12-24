//! A plain stand-in for the engines, for tests of the driver's own logic: it
//! runs contexts from memory as lists name them and knows just the commands
//! the driver writes. What the chip does otherwise is the model's
//! (`gpu/xe/model`), which others wrote from the manual.
//!
//! It goes on by a step each time the clock is read.

use crate::recorder::{Memory, Recorder};
use crate::regs::*;
use crate::{Frames, Mmio};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::Mutex;

/// What a batch does, by its first word; the second is its own.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u64)]
pub enum Batch {
    /// Adds 1 to the second word.
    Count = 0,
    /// Never ends, and cannot be interrupted.
    Hang = 1,
    /// Waits until the second word is not 0.
    Wait = 2,
    /// Meets an address without a page: the second word's.
    Fault = 3,
    /// So many steps, interrupted between them.
    Long = 4,
}

#[derive(Clone, Copy)]
struct Running {
    low: u32,
    high: u32,
    head: u32,
    tail: u32,
}

#[derive(Default)]
struct Side {
    base: u32,
    /// Elements not begun yet.
    list: Vec<(u32, u32)>,
    /// Loaded, and not begun since the running one must be saved first.
    next: Option<Vec<(u32, u32)>>,
    running: Option<Running>,
    stuck: bool,
    events: u32,
}

pub struct Player {
    pub regs: Arc<Recorder>,
    pub memory: Arc<Memory>,
    sides: Mutex<[Side; 2]>,
    /// The engine at this base never starts again.
    pub broken: Mutex<Option<u32>>,
    /// Times each engine was reset.
    pub resets: Mutex<BTreeMap<u32, u32>>,
}

/// What an engine saves of itself in a context.
const OWN_PART: u64 = 0x5AFE;

impl Player {
    pub fn new() -> Arc<Player> {
        let side = |base| Side { base, ..Side::default() };
        Arc::new(Player { regs: Recorder::new(), memory: Memory::new(), sides: Mutex::new([side(RENDER), side(COPY)]), broken: Mutex::default(), resets: Mutex::default() })
    }

    /// Whether the interrupt line is up.
    pub fn irq(&self) -> bool {
        let on = self.regs.read(MASTER) & MASTER_ON != 0;
        on && self.told(&self.sides.lock().unwrap()) != 0
    }

    /// Whether a fault is there that nobody was told of.
    pub fn has_faulted(&self) -> bool {
        self.sides.lock().unwrap().iter().any(|s| s.events & EVENT_CATASTROPHE != 0)
    }

    pub fn step(&self) {
        for s in self.sides.lock().unwrap().iter_mut() {
            self.advance(s);
        }
    }

    fn told(&self, sides: &[Side; 2]) -> u32 {
        [ENGINES_RENDER, ENGINES_COPY].iter().zip(sides).filter(|(_, s)| s.events != 0).map(|(b, _)| b).sum()
    }

    fn global(&self, at: u32) -> u64 {
        let entry = GLOBAL_TABLE + (at >> 12) * 8;
        let (low, high) = (self.regs.read(entry), self.regs.read(entry + 4));
        assert!(low & 1 != 0, "global address {at:#x} has no page");
        (u64::from(high) << 32 | u64::from(low & !4095)) + u64::from(at & 4095)
    }

    fn word(&self, at: u32) -> u32 {
        let pair = self.memory.read(self.global(at & !7));
        (if at & 4 == 0 { pair } else { pair >> 32 }) as u32
    }

    /// A register's value in an image.
    fn saved(&self, image: u32, word: u32) -> u32 {
        self.word(image + 4096 + (word + 1) * 4)
    }

    fn own(&self, image: u32, at: u64) -> u64 {
        let mut table = u64::from(self.saved(image, 0x30)) << 32 | u64::from(self.saved(image, 0x32));
        for level in [3, 2, 1, 0] {
            let entry = self.memory.read(table + (at >> (12 + 9 * level) & 511) * 8);
            assert!(entry & 1 != 0, "address {at:#x} has no page");
            table = entry & 0x7F_FFFF_F000;
        }
        table + at % 4096
    }

    fn save(&self, r: Running) {
        let at = self.global((r.low & !4095) + 4096 + 4 * 4);
        self.memory.write(at, u64::from(r.head) << 32 | 0x34);
        self.memory.flush(at, 8);
        let own = self.global((r.low & !4095) + 4096 + 0x140);
        self.memory.write(own, OWN_PART);
        self.memory.flush(own, 8);
    }

    fn advance(&self, s: &mut Side) {
        if self.regs.read(s.base + MODE) & MODE_STOP != 0 || s.stuck {
            return;
        }
        if let Some(next) = s.next.take() {
            if let Some(r) = s.running.take() {
                self.save(r);
                if next.first() == Some(&(r.low, r.high)) {
                    // It goes on, and learns of its new end only.
                    s.running = Some(Running { tail: self.saved(r.low & !4095, 6), ..r });
                }
            }
            s.list = next[usize::from(s.running.is_some())..].to_vec();
        }
        let Some(mut r) = s.running else {
            if !s.list.is_empty() {
                let (low, high) = s.list.remove(0);
                let image = low & !4095;
                assert_eq!(low & 0x1F9, 0x119, "a descriptor");
                assert_eq!(high >> 29, if s.base == RENDER { 0 } else { 3 }, "the engine's class");
                assert_eq!(self.saved(image, 8) >> 29, 0, "a ring's address");
                let own = self.memory.read(self.global(image + 4096 + 0x140));
                let expected = if own == OWN_PART { 1 << 16 } else { 1 << 16 | 1 };
                assert_eq!(self.saved(image, 2), expected, "whether the engine's own part is loaded: it holds {own:#x}");
                s.running = Some(Running { low, high, head: self.saved(image, 4), tail: self.saved(image, 6) });
            }
            return;
        };
        if r.head == r.tail || !self.job(s, &mut r) {
            if s.stuck {
                s.running = Some(r);
                return;
            }
            self.save(r);
            s.running = None;
            if s.list.is_empty() {
                s.events |= EVENT_SWITCH;
            }
            return;
        }
        s.running = Some(r);
    }

    /// Runs the ring's commands up to the end of a job, or a step of its
    /// batch. False: the context leaves the engine.
    fn job(&self, s: &mut Side, r: &mut Running) -> bool {
        let image = r.low & !4095;
        let (start, size) = (self.saved(image, 8), ((self.saved(image, 0xA) >> 12) + 1) << 12);
        // From the job's beginning each time: what it did before the batch
        // is done again without harm.
        let place = r.head;
        let mut at = place;
        let word = |i: u32| self.word(start + i % size);
        let put = |to: u32, i: u32| {
            let to = self.global(to & !7);
            self.memory.write(to, u64::from(word(i + 4)) << 32 | u64::from(word(i)));
            self.memory.flush(to, 8);
        };
        loop {
            let w = word(at);
            match w >> 23 {
                0 => at += 4,
                0x02 => {
                    s.events |= EVENT_JOB;
                    r.head = (place + 512) % size;
                    return true;
                }
                0x22 => at += (w & 0xFF) * 4 + 8,
                0x26 => {
                    put(word(at + 4), at + 12);
                    at += 20;
                }
                0x31 => {
                    let batch = u64::from(word(at + 8)) << 32 | u64::from(word(at + 4));
                    if !self.batch(s, image, batch) {
                        return s.running.is_some_and(|_| self.goes_on(image, batch));
                    }
                    at += 12;
                }
                _ if w >> 16 == 0x7A00 => {
                    if word(at + 4) & 1 << 14 != 0 {
                        put(word(at + 8), at + 16);
                    }
                    at += 24;
                }
                _ => panic!("a command {w:#x} in the ring"),
            }
            assert!(at - place <= 512, "a job longer than its place");
        }
    }

    /// Whether a batch that has not ended keeps its engine.
    fn goes_on(&self, image: u32, at: u64) -> bool {
        self.memory.read(self.own(image, at)) == Batch::Long as u64
    }

    /// One step of a batch. True: it has ended.
    fn batch(&self, s: &mut Side, image: u32, at: u64) -> bool {
        let (what, own) = (self.memory.read(self.own(image, at)), self.own(image, at + 8));
        let value = self.memory.read(own);
        match what {
            0 => {
                self.memory.write(own, value + 1);
                true
            }
            1 => {
                s.stuck = true;
                false
            }
            2 => value != 0,
            3 => {
                self.regs.put(FAULT_HIGH, (value >> 44) as u32 | FAULT_VALID);
                self.regs.put(FAULT_LOW, (value >> 12) as u32);
                s.events |= EVENT_CATASTROPHE;
                s.stuck = true;
                false
            }
            _ => {
                self.memory.write(own, value.saturating_sub(1));
                value <= 1
            }
        }
    }
}

impl Mmio for Player {
    fn read(&self, reg: u32) -> u32 {
        let sides = self.sides.lock().unwrap();
        let of = |r: u32| sides.iter().find(|s| s.base + r == reg);
        if let Some(s) = of(LIST_STATUS) {
            let left = s.running.is_some() || !s.list.is_empty() || s.next.is_some();
            return u32::from(s.running.is_some()) * LIST_ACTIVE | u32::from(left) * LIST_LEFT;
        }
        if let Some(s) = of(LIST_CONTEXT) {
            return s.running.map_or(0, |r| r.high);
        }
        match reg {
            MASTER => self.regs.read(MASTER) | u32::from(self.told(&sides) != 0),
            ENGINES => self.told(&sides),
            IDENTITY => match self.regs.read(SELECTOR) {
                0 => 0,
                one => sides[usize::from(one == ENGINES_COPY)].events | IDENTITY_VALID,
            },
            RESET if self.broken.lock().unwrap().is_some() => self.regs.written(RESET),
            _ => self.regs.read(reg),
        }
    }

    fn write(&self, reg: u32, value: u32) {
        let mut sides = self.sides.lock().unwrap();
        if reg == IDENTITY && value & IDENTITY_VALID != 0 {
            let i = usize::from(self.regs.read(SELECTOR) == ENGINES_COPY);
            sides[i].events &= !value;
            self.regs.put(SELECTOR, 0);
        }
        self.regs.write(reg, value);
        for s in sides.iter_mut() {
            if reg == s.base + LIST_CONTROL && value & LIST_LOAD != 0 {
                let pairs = (0..LIST_LENGTH as u32).map(|i| (self.regs.read(s.base + LIST + 8 * i), self.regs.read(s.base + LIST + 8 * i + 4)));
                s.next = Some(pairs.filter(|p| p.0 & 1 != 0).collect());
            }
            let bit = if s.base == RENDER { RESET_RENDER } else { RESET_COPY };
            if reg == RESET && value & bit != 0 {
                *s = Side { base: s.base, ..Side::default() };
                *self.resets.lock().unwrap().entry(s.base).or_default() += 1;
            }
        }
    }
}

impl Frames for Player {
    fn take(&self) -> Option<u64> {
        self.memory.take()
    }
    fn give(&self, frame: u64) {
        self.memory.give(frame);
    }
    fn read(&self, address: u64) -> u64 {
        self.memory.read(address)
    }
    fn write(&self, address: u64, value: u64) {
        self.memory.write(address, value);
    }
    fn flush(&self, address: u64, bytes: u64) {
        self.memory.flush(address, bytes);
    }
    fn now(&self) -> u64 {
        self.step();
        self.memory.now()
    }
}
