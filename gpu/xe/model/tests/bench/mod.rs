//! A bench for the model: ordinary memory, and the least a driver does, as
//! the manuals lay it out (global table 6:16, images 9:19, lists 8:3).
#![allow(dead_code)]

use opos_xe::{Frames, Mmio};
use opos_xe_model::{Breach, Model, Packet};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const RENDER: u32 = 0x2000;
pub const COPY: u32 = 0x2_2000;
pub const COMPUTE: u32 = 0x1_A000;

pub const NOOP: u32 = 0;
pub const USER_INTERRUPT: u32 = 0x0100_0000;
pub const ARB_CHECK: u32 = 0x0280_0000;
pub const BATCH_END: u32 = 0x0500_0000;
/// First level, in the program's addresses.
pub const BATCH_START: u32 = 0x1880_0101;

/// Memory from address zero on; nothing lies past its end.
pub struct Ram {
    words: Mutex<Vec<u64>>,
    next: AtomicU64,
    pub time: AtomicU64,
    pub stray: AtomicU64,
}
const PAGES: u64 = 4096;

impl Ram {
    pub fn new() -> Arc<Ram> {
        let words = Mutex::new(vec![0; PAGES as usize * 512]);
        Arc::new(Ram { words, next: AtomicU64::new(16), time: AtomicU64::new(1000), stray: AtomicU64::new(0) })
    }
    pub fn word(&self, address: u64) -> u32 {
        (self.read(address & !7) >> ((address & 4) * 8)) as u32
    }
    pub fn set_word(&self, address: u64, value: u32) {
        let shift = (address & 4) * 8;
        let old = self.read(address & !7);
        self.write(address & !7, old & !(0xFFFF_FFFF << shift) | (value as u64) << shift);
    }
    pub fn fill(&self, address: u64, words: &[u32]) {
        words.iter().enumerate().for_each(|(i, &w)| self.set_word(address + i as u64 * 4, w));
    }
}

impl Frames for Ram {
    fn take(&self) -> Option<u64> {
        let page = self.next.fetch_add(1, Ordering::Relaxed);
        (page < PAGES).then_some(page << 12)
    }
    fn give(&self, _: u64) {}
    fn read(&self, address: u64) -> u64 {
        assert_eq!(address & 7, 0);
        self.words.lock().unwrap().get(address as usize / 8).copied().unwrap_or_else(|| {
            self.stray.fetch_add(1, Ordering::Relaxed);
            0
        })
    }
    fn write(&self, address: u64, value: u64) {
        assert_eq!(address & 7, 0);
        match self.words.lock().unwrap().get_mut(address as usize / 8) {
            Some(word) => *word = value,
            None => _ = self.stray.fetch_add(1, Ordering::Relaxed),
        }
    }
    fn flush(&self, _: u64, _: u64) {}
    fn now(&self) -> u64 {
        self.time.load(Ordering::Relaxed)
    }
}

/// A program's addresses: tables of four levels.
pub struct Space {
    pub top: u64,
}

pub struct Context {
    pub base: u32,
    /// In the global table: the status page, then the registers.
    pub place: u64,
    pub image: u64,
    pub ring: u64,
    pub tail: u32,
    pub number: u32,
}

impl Context {
    pub fn descriptor(&self) -> u64 {
        let class = match self.base {
            RENDER => 0,
            COPY => 3,
            _ => 5,
        };
        class << 61 | (self.number as u64) << 37 | self.place | 1 << 8 | 3 << 3 | 1
    }
}

pub struct Bench {
    pub ram: Arc<Ram>,
    pub chip: Arc<Model>,
    /// The next free page of the global table.
    next: u64,
    pub pages: BTreeMap<u32, u64>,
}

impl Bench {
    /// Awake, with a status page for each engine and all interrupts on.
    pub fn new() -> Bench {
        Bench::with(None)
    }
    /// With a firmware's picture on the screen.
    pub fn lit(width: u32, height: u32) -> Bench {
        Bench::with(Some((width, height)))
    }
    fn with(lit: Option<(u32, u32)>) -> Bench {
        let ram = Ram::new();
        let chip = Model::new(ram.clone(), 0x9A49, lit);
        let mut b = Bench { ram, chip, next: 0x10_0000, pages: BTreeMap::new() };
        b.write(0xA188, 0x0001_0001);
        b.write(0xA278, 0x0001_0001);
        for base in [RENDER, COPY, COMPUTE] {
            b.set_up(base);
        }
        b.write(0x19_0030, !0);
        b.write(0x19_0048, !0);
        b.write(0x19_0010, 1 << 31);
        b
    }

    pub fn set_up(&mut self, base: u32) {
        let page = match self.pages.get(&base) {
            Some(&page) => page,
            None => {
                let frame = self.page();
                self.pages.insert(base, frame);
                frame
            }
        };
        let place = self.map(page);
        self.write(base + 0x80, place as u32);
        // Bit 3: legacy submission off.
        self.write(base + 0x29C, 0x0008_0008);
        // Told of: commands it does not know, and those a program may not use.
        self.write(base + 0xB4, !5);
    }

    pub fn read(&self, reg: u32) -> u32 {
        self.chip.read(reg)
    }
    pub fn write(&self, reg: u32, value: u32) {
        self.chip.write(reg, value);
    }
    pub fn page(&self) -> u64 {
        self.ram.take().expect("the bench has memory left")
    }

    /// Puts a page in the global table and gives its address there.
    pub fn map(&mut self, frame: u64) -> u64 {
        let at = self.next;
        self.next += 0x1000;
        self.set_global(at, frame | 1);
        at
    }
    pub fn set_global(&self, at: u64, entry: u64) {
        let reg = 0x80_0000 + (at >> 12) as u32 * 8;
        self.write(reg, entry as u32);
        self.write(reg + 4, (entry >> 32) as u32);
    }

    pub fn space(&self) -> Space {
        Space { top: self.page() }
    }
    /// Maps a page of 4 KB, present and writable.
    pub fn bind(&self, space: &Space, at: u64, frame: u64) {
        self.set_entry(space, at, 0, frame | 3);
    }
    /// Sets the entry for `at` in the table of `level` (0 the last).
    pub fn set_entry(&self, space: &Space, at: u64, level: u32, entry: u64) {
        let mut table = space.top;
        for l in (level + 1..4).rev() {
            let slot = table + (at >> (12 + 9 * l) & 0x1FF) * 8;
            if self.ram.read(slot) & 1 == 0 {
                self.ram.write(slot, self.page() | 3);
            }
            table = self.ram.read(slot) & 0x7F_FFFF_F000;
        }
        self.ram.write(table + (at >> (12 + 9 * level) & 0x1FF) * 8, entry);
    }

    /// A context with an empty ring of a page, its engine's part not to be
    /// restored the first time.
    pub fn context(&mut self, base: u32, space: &Space, number: u32) -> Context {
        let (status, image, ring) = (self.page(), self.page(), self.page());
        let place = self.map(status);
        self.map(image);
        // The engine's part goes on for some pages.
        for _ in 0..4 {
            let more = self.page();
            self.map(more);
        }
        let ring_at = self.map(ring);
        let mut words = vec![0, 0x1108_1019];
        let top = space.top;
        for (reg, value) in [
            (0x244, 0x0001_0001), (0x034, 0), (0x030, 0), (0x038, ring_at as u32), (0x03C, 1), (0x168, 0), (0x140, 0), (0x110, 0),
            (0x1C0, 0), (0x1C4, 0), (0x1C8, 0), (0x180, 0), (0x2B4, 0),
        ] {
            words.extend([reg, value]);
        }
        words.extend([0; 5]);
        words.push(0x1108_1011);
        for (reg, value) in [
            (0x3A8, 0), (0x28C, 0), (0x288, 0), (0x284, 0), (0x280, 0), (0x27C, 0), (0x278, 0), (0x274, (top >> 32) as u32), (0x270, top as u32),
        ] {
            words.extend([reg, value]);
        }
        assert_eq!(words.len(), 0x34);
        self.ram.fill(image, &words);
        Context { base, place, image, ring, tail: 0, number }
    }

    /// Adds commands to the ring; `submit` tells the engine.
    pub fn emit(&self, context: &mut Context, words: &[u32]) {
        for &word in words {
            self.ram.set_word(context.ring + context.tail as u64, word);
            context.tail = (context.tail + 4) % 4096;
        }
        if context.tail % 8 != 0 {
            self.emit(context, &[NOOP]);
        }
        self.ram.set_word(context.image + 7 * 4, context.tail);
    }

    pub fn submit(&self, contexts: &[&Context]) {
        let base = contexts[0].base;
        for i in 0..8 {
            let d = contexts.get(i).map_or(0, |c| c.descriptor());
            self.write(base + 0x510 + i as u32 * 8, d as u32);
            self.write(base + 0x514 + i as u32 * 8, (d >> 32) as u32);
        }
        self.write(base + 0x550, 1);
    }

    /// Runs for long and gives the batches' packets.
    pub fn run(&self) -> Vec<Vec<Packet>> {
        self.run_for(1000)
    }
    pub fn run_for(&self, time: u64) -> Vec<Vec<Packet>> {
        let mut out = Vec::new();
        self.ram.time.fetch_add(time, Ordering::Relaxed);
        self.chip.step(time, &mut |packets| out.push(packets.to_vec()));
        out
    }

    /// The last context status, and how many there have been (modulo 12).
    pub fn status(&self, base: u32) -> (u64, u32) {
        let page = self.pages[&base];
        let slot = self.ram.word(page + 47 * 4);
        (self.ram.read(page + 64 + slot as u64 * 8), slot)
    }

    /// Serves the interrupt as the manual says (13:54) and gives the bits of
    /// each class.
    pub fn serve(&self) -> BTreeMap<u32, u32> {
        let mut out = BTreeMap::new();
        self.write(0x19_0010, 0);
        assert_eq!(self.read(0x19_0010) & 1, 1);
        let engines = self.read(0x19_0018);
        for bit in (0..32).filter(|b| engines >> b & 1 != 0) {
            self.write(0x19_0070, 1 << bit);
            let identity = self.read(0x19_0060);
            assert_ne!(identity >> 31, 0);
            *out.entry(identity >> 16 & 7).or_default() |= identity & 0xFFFF;
            self.write(0x19_0060, 1 << 31);
        }
        self.write(0x19_0018, engines);
        self.write(0x19_0010, 1 << 31);
        out
    }

    pub fn quiet(&self) {
        let breaches = self.chip.breaches();
        assert!(breaches.is_empty(), "{breaches:x?}");
    }
    /// The rules broken since the last call hold this text.
    pub fn broke(&self, rule: &str) -> Breach {
        let breaches = self.chip.breaches();
        breaches.iter().find(|b| b.rule.contains(rule)).cloned().unwrap_or_else(|| panic!("no {rule:?} in {breaches:x?}"))
    }

    /// Asks the engine, resets it, and sets it up again (vol 9, "Reset").
    pub fn reset(&mut self, base: u32) {
        self.write(base + 0xD0, 0x0001_0001);
        let bits = if base == COPY { 4 } else { 2 };
        self.write(0x941C, bits);
        assert_eq!(self.read(0x941C) & bits, bits);
        assert_eq!(self.read(0x941C), 0);
        self.set_up(base);
        if base != COPY {
            // The render and compute engines share a reset.
            self.set_up(RENDER);
            self.set_up(COMPUTE);
        }
    }
}

/// Stores one word at a program's address.
pub fn store(at: u64, value: u32) -> [u32; 4] {
    [0x1000_0002, at as u32, (at >> 32) as u32, value]
}
/// A PIPE_CONTROL that stalls and drops the engine's addresses.
pub const DROP_ADDRESSES: [u32; 6] = [0x7A00_0004, 1 << 20 | 1 << 18, 0, 0, 0, 0];
pub fn start(at: u64) -> [u32; 3] {
    [BATCH_START, at as u32, (at >> 32) as u32]
}

/// The same numbers each time.
pub struct Dice(pub u64);
impl Dice {
    pub fn roll(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}
