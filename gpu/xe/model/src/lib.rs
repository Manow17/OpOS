//! `opos-xe-model`: the engine as Intel's manuals describe it, on the other
//! side of the driver's [`Mmio`]. Host tests run the driver on it, and the
//! kernel does with `opos.xe=model` (built with the feature `xe-model`).
//!
//! It is strict where a chip may be kind: what a manual forbids is refused
//! and kept as a [`Breach`] with the page that says so. What the manuals at
//! hand leave open is said where the model had to choose.
//!
//! * `decode`: commands and state as named fields, with their rules.
//! * `memory`: both kinds of page tables, and the caches of addresses.
//! * `regs`, `irq`: registers, the wells that wake them, interrupts.
//! * `engine`, `run`: execution lists, contexts, and running commands.
//! * `display`: planes, the cursor, vertical blanks, and the AUX channel.
//! * `rounds`: loops that change nothing, passed over.
//! * `record`: the registers of a real chip as a start.
//!
//! No shader runs here and nothing is drawn: [`Model::step`] hands out the
//! packets of each batch before the command after it is run, so whoever
//! takes them can do the work before its fence is written.

#![no_std]

extern crate alloc;

pub mod decode;
mod display;
mod engine;
mod irq;
mod lock;
mod memory;
mod record;
mod regs;
mod rounds;
mod run;

use alloc::sync::Arc;
use alloc::vec::Vec;
use display::Display;
pub use display::Picture;
use engine::Engine;
use lock::Lock;
use memory::{Fault, Memory, Space};
use opos_gputypes::Error;
use opos_xe::{Frames, Mmio};
use regs::Registers;

/// The first place after the registers, and of the global table's entries
/// (6:24).
const REGISTERS: u32 = 0x20_0000;
const TABLE: u32 = 0x80_0000;
const TABLE_END: u32 = 0x100_0000;
const RESET: u32 = 0x941C;
const FLUSH_GLOBAL: u32 = 0x10_1008;

/// Commands an engine runs in 100 ns, about one a cycle of its clock.
const PACE: u64 = 100;
/// Breaches kept; the rest are only counted.
const KEPT: usize = 256;

/// The clock of 19.2 MHz that all timestamps count, from units of 100 ns.
fn ticks(now: u64) -> u64 {
    (now as u128 * 48 / 25) as u64
}

/// What went wrong so far.
#[derive(Default)]
struct Log {
    breaches: Vec<Breach>,
}

impl Log {
    fn note(&mut self, breach: Breach) {
        if self.breaches.len() < KEPT {
            self.breaches.push(breach);
        }
    }

    fn fault(&mut self, engine: usize, fault: Fault) {
        self.note(Breach {
            name: ["Render engine", "Copy engine", "Compute engine"][engine],
            place: if fault.space == Space::Global { "6:16" } else { "6:26" },
            rule: if fault.write { "a write to a page that is not there, or only read" } else { "a read of a page that is not there" },
            address: fault.address,
            value: match fault.space {
                Space::Global => 0,
                Space::Program(top) => top,
            },
        });
    }
}

/// All that the engines share.
struct Bus {
    memory: Memory,
    regs: Registers,
    irq: irq::Interrupts,
    display: Display,
    log: Log,
    hang: bool,
}

impl Bus {
    /// Lets the display get to where it is now.
    fn tick(&mut self) {
        let now = self.memory.now();
        self.display.tick(now, &self.regs, &self.memory, &mut self.log);
        self.irq.set_display(self.display.pending());
    }
}

struct Chip {
    bus: Bus,
    /// Render, copy, compute.
    engines: [Engine; 3],
    /// Bits of a reset still shown as at work.
    resetting: u32,
}

/// The chip. A lock inside it is held for each register and each command
/// run: in the kernel, whoever takes it from outside an interrupt holds
/// interrupts off.
pub struct Model(Lock<Chip>);

impl Model {
    /// `lit`: a firmware left a picture of this size on pipe A.
    pub fn new(frames: Arc<dyn Frames>, device: u32, lit: Option<(u32, u32)>) -> Arc<Model> {
        Arc::new(Model(Lock::new(Chip::new(frames, device, lit))))
    }

    /// Registers as the probe stick recorded them: a line `xe <device> <revision>`, then `<offset> <value>` a line, in hex.
    pub fn recorded(frames: Arc<dyn Frames>, text: &str) -> Result<Arc<Model>, Error> {
        let record = record::read(text)?;
        let model = Model::new(frames, record.device, None);
        model.0.lock().take(&record);
        Ok(model)
    }

    /// Lets the engines work for `time`; the batches run are given to `seen`, decoded.
    ///
    /// A batch comes whole when it ends. One whose packets take more than
    /// 8 MB comes in parts, in order, each before the command after it is
    /// run; what is left of it comes at its end. The rounds of a loop that
    /// changes nothing are passed over, and their packets are not given.
    pub fn step(&self, time: u64, seen: &mut dyn FnMut(&[Packet])) {
        let mut left = [time.max(1).saturating_mul(PACE); 3];
        for (i, budget) in left.iter_mut().enumerate() {
            loop {
                let ended = {
                    let chip = &mut *self.0.lock();
                    chip.engines[i].run(&mut chip.bus, budget)
                };
                match ended {
                    Some(batch) => seen(&batch),
                    None => break,
                }
            }
        }
        self.0.lock().bus.tick();
    }

    pub fn irq(&self) -> bool {
        let bus = &mut self.0.lock().bus;
        bus.tick();
        bus.irq.pending()
    }

    /// While it is on, an engine that starts a batch never comes back from
    /// it. A reset frees the engine; turning it off lets it go on.
    pub fn hang(&self, on: bool) {
        self.0.lock().bus.hang = on;
    }

    /// What the lit screen shows, or `None` if there is none.
    pub fn picture(&self) -> Option<Picture> {
        let bus = &mut self.0.lock().bus;
        bus.tick();
        bus.display.picture(&bus.regs, &bus.memory)
    }

    /// The rules broken and the faults since the last call.
    pub fn breaches(&self) -> Vec<Breach> {
        core::mem::take(&mut self.0.lock().bus.log.breaches)
    }
}

impl Chip {
    fn new(frames: Arc<dyn Frames>, device: u32, lit: Option<(u32, u32)>) -> Chip {
        let mut bus = Bus {
            memory: Memory::new(frames.clone()),
            regs: Registers::new(device),
            irq: irq::Interrupts::default(),
            display: Display::new(),
            log: Log::default(),
            hang: false,
        };
        if let Some((width, height)) = lit {
            // The firmware's picture, black, from address 0 on.
            let pages = (width.next_multiple_of(16) * 4 * height).div_ceil(4096);
            for (page, frame) in (0..pages).map_while(|page| Some((page, frames.take()?))) {
                bus.memory.set_global_entry(page, frame | 1, &mut bus.log);
            }
            bus.display.light(&mut bus.regs, width, height);
        }
        Chip { bus, engines: [0, 1, 2].map(Engine::new), resetting: 0 }
    }

    fn engine(&mut self, reg: u32) -> Option<(&mut Engine, &mut Bus, u32)> {
        let engine = self.engines.iter_mut().find(|e| reg.wrapping_sub(e.base) < 0x1000)?;
        let offset = reg - engine.base;
        Some((engine, &mut self.bus, offset))
    }

    /// Whether there is such a register, or notes that there is not.
    fn known(&mut self, reg: u32) -> bool {
        let there = reg & 3 == 0 && (reg < REGISTERS || (TABLE..TABLE_END).contains(&reg));
        if !there {
            let rule = "registers are words of the first 2 MB, or entries of the global table";
            self.bus.log.note(Breach { name: "GTTMMADR", place: "6:24", rule, address: reg as u64, value: 0 });
        }
        there && (reg >= TABLE || self.bus.regs.awake(reg, &mut self.bus.log))
    }

    fn read(&mut self, reg: u32) -> u32 {
        if !self.known(reg) {
            return 0;
        }
        if reg >= TABLE {
            return (self.bus.memory.global_entry((reg - TABLE) / 8) >> ((reg & 4) * 8)) as u32;
        }
        if let Some((engine, bus, offset)) = self.engine(reg) {
            return engine.read(offset, bus);
        }
        match reg {
            RESET => core::mem::take(&mut self.resetting),
            FLUSH_GLOBAL => 0,
            _ => {
                let bus = &mut self.bus;
                bus.tick();
                let now = bus.memory.now();
                if let Some(value) = bus.irq.read(reg).or_else(|| bus.display.read(reg, now, &bus.regs)) {
                    return value;
                }
                bus.regs.read(reg)
            }
        }
    }

    fn write(&mut self, reg: u32, value: u32) {
        if !self.known(reg) {
            return;
        }
        if reg >= TABLE {
            let page = (reg - TABLE) / 8;
            let shift = (reg & 4) * 8;
            let entry = self.bus.memory.global_entry(page) & !(0xFFFF_FFFF << shift) | (value as u64) << shift;
            return self.bus.memory.set_global_entry(page, entry, &mut self.bus.log);
        }
        if let Some((engine, bus, offset)) = self.engine(reg) {
            return engine.write(offset, value, bus);
        }
        match reg {
            RESET => self.reset(value),
            FLUSH_GLOBAL => self.engines.iter_mut().for_each(|e| e.cache.flush_global()),
            // Each drops an engine's addresses and clears itself (2c2:1331,
            // 2c1:236).
            0xCED8 if value & 1 != 0 => self.flush(0),
            0xCEE4 if value & 1 != 0 => self.flush(1),
            0xCF04 if value & value >> 16 & 1 != 0 => self.flush(2),
            0xCED8 | 0xCEE4 | 0xCF04 => {}
            _ => {
                let bus = &mut self.bus;
                bus.tick();
                let now = bus.memory.now();
                if !bus.irq.write(reg, value, &mut bus.log) && !bus.display.write(reg, value, now, &mut bus.regs, &mut bus.log) {
                    bus.regs.write(reg, value);
                }
                bus.irq.set_display(bus.display.pending());
            }
        }
    }

    fn flush(&mut self, engine: usize) {
        self.engines[engine].cache.flush();
    }

    /// GDRST (2c1:1028): bit 0 everything, 1 the render engine with compute, 2
    /// the copy engine.
    fn reset(&mut self, value: u32) {
        let which = [value & 3 != 0, value & 5 != 0, value & 3 != 0];
        for (engine, _) in self.engines.iter_mut().zip(which).filter(|e| e.1) {
            if engine.busy() && !engine.lost && engine.regs.get(engine::reg::RESET) & 1 == 0 {
                let rule = "an engine that works is asked before it is reset";
                self.bus.log.note(Breach { name: "GDRST", place: "9:15", rule, address: RESET as u64, value: value as u64 });
            }
            engine.reset();
        }
        if value & 3 != 0 {
            // The third level cache's memory kinds and shares go with it.
            self.bus.regs.clear(0xB020, 0xB134);
        }
        self.resetting = value & 7;
    }

    fn take(&mut self, record: &record::Record) {
        for &(reg, value) in &record.registers {
            match self.engine(reg) {
                Some((engine, _, offset)) => engine.regs.set(offset, value),
                None => self.bus.regs.set(reg, value),
            }
        }
        self.bus.display.settle(&self.bus.regs);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Packet { pub name: &'static str, pub address: u64, pub words: Vec<u32>, pub fields: Vec<(&'static str, u64)> } // fields: as the manual names them

/// A rule of the manual that was broken, or a fault.
#[derive(Clone, PartialEq, Debug)]
pub struct Breach {
    /// The command, field or register.
    pub name: &'static str,
    /// Volume and page.
    pub place: &'static str,
    pub rule: &'static str,
    /// Of the command, the register or the memory.
    pub address: u64,
    pub value: u64,
}

impl Mmio for Model {
    fn read(&self, reg: u32) -> u32 {
        self.0.lock().read(reg)
    }
    fn write(&self, reg: u32, value: u32) {
        self.0.lock().write(reg, value);
    }
}
