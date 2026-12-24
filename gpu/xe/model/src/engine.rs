//! One engine: the queue of lists handed to it, the contexts it takes in and
//! puts away, and what it tells of each (vol 8; 2d:275 to 2d:281).

use crate::decode::{self, order::Order};
use crate::memory::{Cache, Fault, Port, Space};
use crate::regs::{merge, Registers};
use crate::rounds::Rounds;
use crate::{irq, Breach, Bus, Packet};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

/// Registers by their offset from the engine's base.
pub mod reg {
    pub const TAIL: u32 = 0x030;
    pub const HEAD: u32 = 0x034;
    pub const START: u32 = 0x038;
    pub const CONTROL: u32 = 0x03C;
    pub const STATUS_PAGE: u32 = 0x080;
    pub const NOOP_ID: u32 = 0x094;
    pub const MODE: u32 = 0x09C;
    pub const ERRORS: u32 = 0x0B0;
    pub const ERROR_MASK: u32 = 0x0B4;
    pub const ERROR_STATUS: u32 = 0x0B8;
    pub const RESET: u32 = 0x0D0;
    pub const BATCH_STATE: u32 = 0x110;
    pub const BATCH: u32 = 0x140;
    pub const BATCH_HIGH: u32 = 0x168;
    pub const CSB_MASK: u32 = 0x218;
    pub const SUBMIT_PORT: u32 = 0x230;
    pub const LIST_STATUS: u32 = 0x234;
    pub const LIST_STATUS_HIGH: u32 = 0x238;
    pub const CONTEXT_CONTROL: u32 = 0x244;
    pub const TOP: u32 = 0x270;
    pub const TOP_HIGH: u32 = 0x274;
    pub const GFX_MODE: u32 = 0x29C;
    pub const TIMESTAMP: u32 = 0x358;
    pub const TIMESTAMP_HIGH: u32 = 0x35C;
    pub const CSB: u32 = 0x370;
    pub const CSB_POINTER: u32 = 0x3A0;
    pub const CSB_MORE: u32 = 0x3C0;
    pub const PREDICATE_RESULT: u32 = 0x418;
    pub const PREDICATE_RESULT_1: u32 = 0x41C;
    pub const PREDICATE_RESULT_2: u32 = 0x3BC;
    pub const QUEUE: u32 = 0x510;
    pub const LOAD: u32 = 0x550;
    pub const GENERAL: u32 = 0x600;
}
use reg::*;

/// Registers whose high half says which low bits are written.
const MASKED: [u32; 9] = [MODE, 0x0C0, RESET, CONTEXT_CONTROL, GFX_MODE, 0x084, 0x0E4, 0x0EC, 0x580];

/// GFX_MODE: lists are taken (2c1:1037). MODE: the parser is off until the
/// software clears it (2c2:126).
const LISTS: u32 = 1 << 3;
const STOP: u32 = 1 << 8;

/// The errors an engine reports (vol 8, "Hardware-detected errors").
pub const INSTRUCTION: u32 = 1 << 0;
pub const PRIVILEGE: u32 = 1 << 2;

/// Why a context left, in the low bits of its status (2d:281).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Away {
    Complete = 0,
    Semaphore = 4,
    Preempted = 5,
}

/// Bit 0 of the context control register. The manuals name the bit ("Engine
/// Context Restore Inhibit", 8:6) and do not say where it lies; its
/// namesake in MI_SET_CONTEXT is bit 0.
const RESTORE_INHIBIT: u32 = 1;

/// Words of the ring's part of an image, and of the whole that is read.
const RING_PART: usize = 0x34;
const IMAGE: usize = 0x1000;
/// The model's own part of an image: what it keeps of an engine's context.
const KEPT: [u32; 6] = [MODE, 0x084, NOOP_ID, 0x0C0, PREDICATE_RESULT, PREDICATE_RESULT_1];

/// A batch, and how far it has run.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    pub at: u64,
    pub space: Space,
}

/// The packets of a first level batch that were not given away yet.
#[derive(Default)]
pub struct Seen {
    packets: Vec<Packet>,
    bytes: usize,
}

impl Seen {
    /// Bytes kept of one batch.
    const ROOM: usize = 8 << 20;

    pub fn push(&mut self, packet: Packet) {
        self.bytes += size_of::<Packet>() + packet.words.capacity() * size_of::<u32>() + size_of_val(packet.fields.as_slice());
        self.packets.push(packet);
    }
    pub fn full(&self) -> bool {
        self.bytes >= Seen::ROOM
    }
    pub fn take(&mut self) -> Vec<Packet> {
        core::mem::take(self).packets
    }
}

pub struct Running {
    pub descriptor: u64,
    pub batches: Vec<Level>,
    pub seen: Seen,
    pub order: Order,
    /// Commands are skipped until the next MI_SET_PREDICATE.
    pub skip: bool,
    /// MI_ARB_ON_OFF.
    pub arbitrate: bool,
}

pub struct Engine {
    pub index: usize,
    /// As `decode` names it.
    pub bit: u8,
    pub base: u32,
    pub regs: Registers,
    pub cache: Cache,
    pub running: Option<Running>,
    pub rounds: Rounds,
    /// Batches, packets and rules of contexts that were interrupted.
    away: BTreeMap<u32, Running>,
    queue: [u64; 8],
    port: usize,
    /// Lists loaded and not yet begun.
    pub loaded: VecDeque<[u64; 8]>,
    to_idle: bool,
    list: [u64; 8],
    at: usize,
    slot: u32,
    last_switch: u32,
    /// An error stopped it, until a reset.
    pub stopped: bool,
    /// The stop was for memory: no handshake before the reset (vol 9 "Reset").
    pub lost: bool,
}

/// The parts of a descriptor that tell contexts apart: the software's number,
/// the function, the image and its bits 11:9 (2d:275).
fn same(a: u64, b: u64) -> bool {
    const FORCE_RESTORE: u64 = 1 << 2;
    let key = 0x7FF << 37 | 0x1F << 32 | 0xFFFF_F000 | 7 << 9;
    a & key == b & key && b & FORCE_RESTORE == 0
}

impl Engine {
    pub fn new(index: usize) -> Engine {
        Engine {
            index,
            bit: [decode::RENDER, decode::COPY, decode::COMPUTE][index],
            base: [0x2000, 0x2_2000, 0x1_A000][index],
            regs: Registers::default(),
            cache: Cache::default(),
            running: None,
            rounds: Rounds::default(),
            away: BTreeMap::new(),
            queue: [0; 8],
            port: 0,
            loaded: VecDeque::new(),
            to_idle: false,
            list: [0; 8],
            at: 8,
            slot: 11,
            last_switch: 0,
            stopped: false,
            lost: false,
        }
    }

    pub fn port<'a>(&'a mut self, bus: &'a mut Bus) -> Port<'a> {
        Port { memory: &mut bus.memory, cache: &mut self.cache, log: &mut bus.log }
    }

    /// The running program's addresses.
    pub fn program(&self) -> Space {
        Space::Program(self.regs.get(TOP) as u64 | (self.regs.get(TOP_HIGH) as u64) << 32)
    }

    pub fn busy(&self) -> bool {
        self.running.is_some() || !self.loaded.is_empty()
    }

    // Registers.

    pub fn read(&self, offset: u32, bus: &Bus) -> u32 {
        let ticks = crate::ticks(bus.memory.now());
        match offset {
            SUBMIT_PORT | LOAD => 0,
            QUEUE..=0x54F => half(self.queue[((offset - QUEUE) / 8) as usize], offset),
            LIST_STATUS => self.list_status(),
            LIST_STATUS_HIGH => self.running.as_ref().map_or(0x7FF << 5, |r| (r.descriptor >> 32) as u32),
            TIMESTAMP => ticks as u32,
            TIMESTAMP_HIGH => (ticks >> 32) as u32 & 0xF,
            MODE => self.regs.get(MODE) & !(1 << 9) | u32::from(!self.busy() || self.halted()) << 9,
            RESET => self.regs.get(RESET) & 1 | u32::from(self.regs.get(RESET) & 1 != 0 && !self.lost) << 1,
            _ => self.regs.get(offset),
        }
    }

    fn list_status(&self) -> u32 {
        let active = self.running.is_some();
        let waiting = self.loaded.len() as u32;
        let arbitrate = self.running.as_ref().is_none_or(|r| r.arbitrate);
        u32::from(waiting != 0) << 30
            | u32::from(arbitrate) << 27
            | self.last_switch << 12
            | if active { (self.at as u32) << 8 | 1 << 7 } else { 0 }
            | if self.busy() { 3 << 3 } else { u32::from(!self.to_idle) }
            | u32::from(self.to_idle) << 2
            | u32::from(waiting > 1) << 1
    }

    pub fn write(&mut self, offset: u32, value: u32, bus: &mut Bus) {
        let address = (self.base + offset) as u64;
        let mut refuse = |name, place, rule| bus.log.note(Breach { name, place, rule, address, value: value as u64 });
        match offset {
            SUBMIT_PORT => {
                put_half(&mut self.queue[self.port / 2], self.port as u32 * 4, value);
                self.port = (self.port + 1) % 16;
            }
            QUEUE..=0x54F => put_half(&mut self.queue[((offset - QUEUE) / 8) as usize], offset, value),
            LOAD => {
                if value & !7 != 0 {
                    refuse("Execlist Control", "2c1:889", "reserved bits have to be zero");
                }
                let takes = self.regs.get(GFX_MODE) & LISTS != 0;
                if !takes {
                    refuse("Execlist Control", "2c1:1037", "lists are taken only once the legacy mode is off");
                }
                if self.halted() {
                    refuse("Execlist Control", "2c2:126", "an engine that was stopped has to be let go before it gets work");
                }
                if value & 1 != 0 && takes {
                    // The third takes the second's place (2c1:895).
                    self.loaded.truncate(1);
                    self.loaded.push_back(self.queue);
                }
                self.to_idle |= value & 2 != 0;
            }
            // The ring's registers come with a context only.
            TAIL | HEAD | START | CONTROL => refuse("Ring Buffer", "8:4", "with execution lists the ring is set by its context's image"),
            LIST_STATUS | LIST_STATUS_HIGH | TIMESTAMP | TIMESTAMP_HIGH | 0x1AC | ERROR_STATUS => {}
            ERRORS => {
                // The instruction error goes away with a reset only.
                let left = self.regs.get(ERRORS) & !(value & !INSTRUCTION);
                self.regs.set(ERRORS, left);
            }
            STATUS_PAGE if value & 0xFFF != 0 => refuse("Hardware Status Page Address", "2c1:1195", "the page is aligned to 4 KB"),
            _ => self.set(offset, value),
        }
    }

    /// Keeps a value, by its mask where the register has one.
    fn set(&mut self, offset: u32, value: u32) {
        let value = if MASKED.contains(&offset) { merge(self.regs.get(offset), value) } else { value };
        self.regs.set(offset, value);
    }

    // Errors.

    /// Stops at a broken rule, as at an instruction the engine does not know.
    pub fn refuse(&mut self, bus: &mut Bus, breach: Breach) {
        bus.log.note(breach);
        self.stopped = true;
        self.report(bus, INSTRUCTION);
    }

    /// Sets the error, and interrupts if the mask lets it.
    pub fn report(&mut self, bus: &mut Bus, error: u32) {
        self.regs.set(ERROR_STATUS, self.regs.get(ERROR_STATUS) | error);
        let mask = if self.regs.is_set(ERROR_MASK) { self.regs.get(ERROR_MASK) } else { !0 };
        if error & !mask != 0 {
            self.regs.set(ERRORS, self.regs.get(ERRORS) | error);
            bus.irq.raise(self.index, irq::ERROR);
        }
    }

    /// An address with nothing behind it: "fault and hang", the only way for
    /// these contexts (2d:276, 2c2:487).
    pub fn fault(&mut self, bus: &mut Bus, fault: Fault) {
        bus.log.fault(self.index, fault);
        self.stopped = true;
        self.lost = true;
        // FAULT_TLB_RD_DATA1 (2c1:906).
        let global = u32::from(fault.space == Space::Global) << 4;
        bus.regs.set(0xCEBC, (fault.address >> 44) as u32 & 0xF | global | 1 << 5);
        bus.irq.raise(self.index, irq::PAGE_FAULT | irq::CATASTROPHE);
    }

    /// The software stopped the parser.
    pub fn halted(&self) -> bool {
        self.regs.get(MODE) & STOP != 0
    }

    /// Everything but the memory of it goes; that it was stopped stays, for no
    /// manual says that a reset lets it go.
    pub fn reset(&mut self) {
        let stop = self.regs.get(MODE) & STOP;
        *self = Engine::new(self.index);
        self.regs.set(MODE, stop);
    }

    // Lists.

    /// Takes the next context in. False: there is none.
    pub fn begin(&mut self, bus: &mut Bus) -> bool {
        let Some(list) = self.loaded.pop_front() else {
            // It is idle, as it was asked to be.
            self.to_idle = false;
            return false;
        };
        self.list = list;
        self.at = 0;
        let Some(to) = self.element(bus) else { return false };
        self.tell(bus, Some(to), None, true, Away::Complete);
        self.restore(bus, to)
    }

    /// The first valid element from `at` on, which moves there.
    fn element(&mut self, bus: &mut Bus) -> Option<u64> {
        while self.at < 8 {
            let d = self.list[self.at];
            if d & 1 != 0 {
                if let Err(rule) = self.descriptor(d) {
                    bus.log.note(Breach { name: "Context Descriptor", place: "2d:275", rule, address: self.at as u64, value: d });
                } else {
                    return Some(d);
                }
            }
            self.at += 1;
        }
        None
    }

    fn descriptor(&self, d: u64) -> Result<(), &'static str> {
        let class = [0, 3, 5][self.index];
        let need = |kept, rule| if kept { Ok(()) } else { Err(rule) };
        need(d >> 61 == class, "the class is that of the engine")?;
        need(d >> 48 & 0x3F == 0, "there is one engine of each class")?;
        need(d & (1 << 54 | 1 << 11 | 1 << 5 | 1 << 1) == 0, "reserved bits have to be zero")?;
        need(d >> 37 & 0x7FF != 0x7FF, "7FFh is no context's number")?;
        need(d >> 32 & 0x1F == 0, "there are no virtual functions here")?;
        need(d >> 3 & 3 == 3, "this model has 64-bit addresses with tables of four levels only")?;
        need(d >> 8 & 1 == 1, "the program's own tables are on")?;
        need(d >> 6 & 3 == 0, "a fault stops the engine: the only way for these contexts")?;
        need(d >> 9 & 3 != 3, "there are three priorities")
    }

    /// The context has nothing more to do, or waits: on to the next element,
    /// or the next list.
    pub fn leave(&mut self, bus: &mut Bus, why: Away) {
        self.rounds.forget();
        let Some(from) = self.save(bus) else { return };
        self.at += 1;
        let mut fresh = false;
        let mut to = None;
        if self.to_idle {
            self.to_idle = false;
            self.at = 8;
        } else if let Some(list) = self.loaded.pop_front() {
            (self.list, self.at, fresh) = (list, 0, true);
            to = self.element(bus);
        } else {
            to = self.element(bus).or(to);
        }
        self.tell(bus, to, Some(from), fresh, why);
        if let Some(to) = to {
            self.restore(bus, to);
        }
    }

    /// Whether a list waits that the running context gives way to.
    pub fn called(&self) -> bool {
        (self.to_idle || !self.loaded.is_empty()) && self.running.as_ref().is_some_and(|r| r.arbitrate)
    }

    /// At a command that can be interrupted: gives way if it has to.
    pub fn give_way(&mut self, bus: &mut Bus) {
        if !self.called() {
            return;
        }
        self.rounds.forget();
        let current = self.running.as_ref().map_or(0, |r| r.descriptor);
        if !self.to_idle {
            let list = self.loaded[0];
            let first = list.iter().copied().find(|d| d & 1 != 0);
            if let Some(d) = first.filter(|&d| same(current, d)) {
                // The same context again: only its tail is read anew.
                self.loaded.pop_front();
                (self.list, self.at) = (list, 0);
                self.element(bus);
                self.tell(bus, Some(d), Some(current), true, Away::Preempted);
                match self.tail(bus, d) {
                    Ok(tail) => self.regs.set(TAIL, tail),
                    Err(fault) => self.fault(bus, fault),
                }
                return;
            }
        }
        self.leave(bus, Away::Preempted);
    }

    /// Writes a context's status, unless its kind is masked, and interrupts
    /// (2d:279, 2c1:259).
    fn tell(&mut self, bus: &mut Bus, to: Option<u64>, from: Option<u64>, fresh: bool, why: Away) {
        let (reason, mask) = match (from, to) {
            (None, _) => (12, 0),
            (Some(a), Some(b)) if why == Away::Preempted => (13, if a == b { 5 } else { 4 }),
            (_, None) if why == Away::Preempted => (15, 6),
            (_, None) => (15, 7),
            _ => match why {
                Away::Semaphore => (19, 2),
                _ => (if fresh { 13 } else { 14 }, 1),
            },
        };
        self.last_switch = 1 << (reason - 12) | u32::from(from.is_some() && why == Away::Complete) << 4;
        if self.regs.get(CSB_MASK) >> mask & 1 != 0 {
            return;
        }
        let name = |d: Option<u64>| match d {
            Some(d) => ((d >> 55 & 0x3F) as u32) << 26 | ((d >> 37 & 0x7FF) as u32) << 15,
            None => 0x7FF << 15,
        };
        let engine = [0, 3, 5][self.index] << 3;
        let entry = (name(to) | engine | u32::from(fresh)) as u64 | ((name(from) | why as u32) as u64) << 32;
        self.slot = (self.slot + 1) % 12;
        let slot = self.slot;
        let shadow = if slot < 6 { CSB + slot * 8 } else { CSB_MORE + (slot - 6) * 8 };
        self.regs.set(shadow, entry as u32);
        self.regs.set(shadow + 4, (entry >> 32) as u32);
        self.regs.set(CSB_POINTER, slot);
        let page = self.regs.get(STATUS_PAGE) as u64;
        if page == 0 {
            bus.log.note(Breach {
                name: "Hardware Status Page Address",
                place: "2d:600",
                rule: "a context's status needs the page to be set",
                address: (self.base + STATUS_PAGE) as u64,
                value: 0,
            });
            return;
        }
        // Words 16 to 39 of the page, and the last one written in word 47.
        let mut port = self.port(bus);
        let wrote = port.write_long(Space::Global, page + 64 + slot as u64 * 8, entry).and_then(|()| port.write(Space::Global, page + 47 * 4, slot));
        match wrote {
            Ok(()) => bus.irq.raise(self.index, irq::SWITCH),
            Err(fault) => self.fault(bus, fault),
        }
    }

    // Images.

    /// The register and place of each value in an image, from word `from`.
    /// False with them: the image does not end.
    fn pairs(&mut self, bus: &mut Bus, image: u64, from: usize, to: usize) -> Result<(Vec<(u32, u64)>, bool), Fault> {
        let mut out = Vec::new();
        let mut at = from;
        while at < to {
            let word = self.port(bus).read(Space::Global, image + at as u64 * 4)?;
            match word >> 23 {
                0x22 => {
                    let count = (word as usize & 0xFF).div_ceil(2);
                    for i in 0..count {
                        let place = image + (at + 1 + 2 * i) as u64 * 4;
                        // Of the offset only bits 11:2 count here (2a:1003).
                        out.push((self.port(bus).read(Space::Global, place)? & 0xFFC, place + 4));
                    }
                    at += 1 + 2 * count;
                }
                0x0A => return Ok((out, true)),
                _ => at += decode::length(self.bit, word).unwrap_or(1),
            }
        }
        Ok((out, false))
    }

    fn tail(&mut self, bus: &mut Bus, descriptor: u64) -> Result<u32, Fault> {
        let (ring, _) = self.pairs(bus, image(descriptor), 0, RING_PART)?;
        match ring.iter().find(|p| p.0 == TAIL) {
            Some(&(_, place)) => self.port(bus).read(Space::Global, place),
            None => Ok(self.regs.get(TAIL)),
        }
    }

    /// Reads a context's registers in. False: it cannot run.
    fn restore(&mut self, bus: &mut Bus, descriptor: u64) -> bool {
        let done = self.try_restore(bus, descriptor);
        match done {
            Ok(()) => true,
            Err(Ok(rule)) => {
                self.refuse(bus, Breach { name: "Context image", place: "9:19", rule, address: image(descriptor), value: descriptor });
                false
            }
            Err(Err(fault)) => {
                self.fault(bus, fault);
                false
            }
        }
    }

    fn try_restore(&mut self, bus: &mut Bus, descriptor: u64) -> Result<(), Result<&'static str, Fault>> {
        let image = image(descriptor);
        let (ring, _) = self.pairs(bus, image, 0, RING_PART).map_err(Err)?;
        for needed in [CONTEXT_CONTROL, HEAD, TAIL, START, CONTROL, TOP, TOP_HIGH] {
            if !ring.iter().any(|p| p.0 == needed) {
                return Err(Ok("the ring's part sets the ring and the tables"));
            }
        }
        self.load(bus, &ring).map_err(Err)?;
        let [head, tail, start, control] = [HEAD, TAIL, START, CONTROL].map(|r| self.regs.get(r));
        let size = (control >> 12 & 0x1FF) + 1 << 12;
        let need = |kept, rule| if kept { Ok(()) } else { Err(Ok(rule)) };
        need(control & 1 != 0, "the ring is on")?;
        need(control & 0x3F8 == 0 && control >> 21 == 0 && control >> 1 & 3 != 2, "the ring's control has a reserved value")?;
        need(start & 0xFFF == 0 && start >> 29 == 0, "a ring begins on a page below 512 MB")?;
        need(tail & 7 == 0 && tail < size, "the tail is a quadword inside the ring")?;
        need(head & 3 == 0 && head & 0x1F_FFFF < size, "the head lies inside the ring")?;
        need(self.regs.get(TOP) & 0xFFF == 0, "the top table begins on a page")?;
        if self.regs.get(CONTEXT_CONTROL) & RESTORE_INHIBIT == 0 {
            let (rest, ended) = self.pairs(bus, image, RING_PART, IMAGE).map_err(Err)?;
            need(ended, "the engine's part is restored after it was saved once")?;
            self.load(bus, &rest).map_err(Err)?;
        }
        let key = descriptor as u32 & !0xFFF;
        let away = self.away.remove(&key);
        let batch = self.regs.get(BATCH);
        let running = if batch & 1 != 0 {
            let at = (batch & !3) as u64 | (self.regs.get(BATCH_HIGH) as u64) << 32;
            let space = if self.regs.get(BATCH_STATE) & 1 << 5 != 0 { self.program() } else { Space::Global };
            away.filter(|r| r.batches.last() == Some(&Level { at, space })).map(|r| Running { descriptor, ..r }).unwrap_or_else(|| Running {
                batches: alloc::vec![Level { at, space }],
                ..Running::new(descriptor, self.bit)
            })
        } else {
            Running::new(descriptor, self.bit)
        };
        self.running = Some(running);
        Ok(())
    }

    fn load(&mut self, bus: &mut Bus, pairs: &[(u32, u64)]) -> Result<(), Fault> {
        for &(offset, place) in pairs {
            let value = self.port(bus).read(Space::Global, place)?;
            self.set(offset, value);
        }
        Ok(())
    }

    /// Writes the running context's registers out, each where the image has
    /// it, and the engine's part after them. Gives its descriptor.
    fn save(&mut self, bus: &mut Bus) -> Option<u64> {
        let running = self.running.take()?;
        let descriptor = running.descriptor;
        let batch = running.batches.last().copied();
        self.regs.set(BATCH, batch.map_or(0, |b| b.at as u32 | 1));
        self.regs.set(BATCH_HIGH, batch.map_or(0, |b| (b.at >> 32) as u32));
        let program = batch.is_some_and(|b| b.space != Space::Global);
        self.regs.set(BATCH_STATE, u32::from(program) << 5 | (running.batches.len() as u32).saturating_sub(1).min(3));
        // From now on there is an engine's part to restore.
        let control = self.regs.get(CONTEXT_CONTROL) & !RESTORE_INHIBIT;
        self.regs.set(CONTEXT_CONTROL, control);
        self.away.insert(descriptor as u32 & !0xFFF, running);
        match self.store(bus, image(descriptor)) {
            Ok(()) => Some(descriptor),
            Err(fault) => {
                self.fault(bus, fault);
                None
            }
        }
    }

    fn store(&mut self, bus: &mut Bus, image: u64) -> Result<(), Fault> {
        let (ring, _) = self.pairs(bus, image, 0, RING_PART)?;
        for (offset, place) in ring {
            let value = self.regs.get(offset);
            // A masked register is read back with its mask.
            let value = if MASKED.contains(&offset) { value | 0xFFFF_0000 } else { value };
            self.port(bus).write(Space::Global, place, value)?;
        }
        let kept: Vec<u32> = KEPT.into_iter().chain((0..32).map(|i| GENERAL + i * 4)).collect();
        let mut words = alloc::vec![0; 0x40 - RING_PART];
        words.push(0x1108_1000 | (kept.len() as u32 * 2 - 1));
        for offset in kept {
            let value = self.regs.get(offset);
            words.push(offset);
            words.push(if MASKED.contains(&offset) { value | 0xFFFF_0000 } else { value });
        }
        words.push(0x0500_0001);
        for (i, word) in words.into_iter().enumerate() {
            self.port(bus).write(Space::Global, image + (RING_PART + i) as u64 * 4, word)?;
        }
        Ok(())
    }
}

impl Running {
    fn new(descriptor: u64, engine: u8) -> Running {
        Running { descriptor, batches: Vec::new(), seen: Seen::default(), order: Order::new(engine), skip: false, arbitrate: true }
    }
}

/// The registers follow the context's own status page (2d:276).
fn image(descriptor: u64) -> u64 {
    (descriptor & 0xFFFF_F000) + 0x1000
}

fn half(value: u64, offset: u32) -> u32 {
    (value >> (offset & 4) * 8) as u32
}
fn put_half(value: &mut u64, offset: u32, half: u32) {
    let shift = (offset & 4) * 8;
    *value = *value & !(0xFFFF_FFFF << shift) | (half as u64) << shift;
}
