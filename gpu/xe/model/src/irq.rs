//! From an engine's event to the processor's interrupt (13:50 to 13:56).
//!
//! Three steps: sixteen bits for each engine, a bit for each engine, and the
//! primary register with a bit for each source.

use crate::{Breach, Log};

/// An engine's sixteen bits.
pub const USER: u32 = 1 << 0;
pub const ERROR: u32 = 1 << 3;
pub const NOTIFY: u32 = 1 << 4;
pub const PAGE_FAULT: u32 = 1 << 7;
pub const SWITCH: u32 = 1 << 8;
pub const SEMAPHORE: u32 = 1 << 11;
pub const CATASTROPHE: u32 = 1 << 15;

pub const PRIMARY: u32 = 0x19_0010;
const ENABLE: u32 = 1 << 31;
const DISPLAY: u32 = 1 << 16;
const GRAPHICS: u32 = 1;
const VALID: u32 = 1 << 31;
const ENGINES: u32 = 0x19_0018;
const SELECTOR: u32 = 0x19_0070;
const IDENTITY: u32 = 0x19_0060;

/// Bit in the second step, class, and where its enable and mask lie.
struct Source {
    bit: u32,
    class: u32,
    enable: (u32, u32),
    mask: (u32, u32),
}
/// Render, copy, compute: the order of the model's engines.
const SOURCES: [Source; 3] = [
    Source { bit: 1 << 0, class: 0, enable: (0x19_0030, 16), mask: (0x19_0090, 16) },
    Source { bit: 1 << 15, class: 3, enable: (0x19_0030, 0), mask: (0x19_00A0, 16) },
    Source { bit: 1 << 4, class: 5, enable: (0x19_0048, 16), mask: (0x19_0100, 16) },
];

#[derive(Default)]
pub struct Interrupts {
    on: bool,
    /// The display's line, and that it rose since the last was served.
    line: bool,
    display: bool,
    /// Events that were enabled and are not yet shown to the processor.
    events: [u32; 3],
    /// The second step, and its copy that fills while the first is served.
    first: u32,
    second: u32,
    /// The first was read, so new events go to the second.
    serving: bool,
    selected: u32,
    identity: u32,
    /// The selected engine's events were read.
    read: bool,
    /// Engines of the first whose events were read and cleared.
    served: u32,
    enable: [u32; 2],
    mask: [u32; 3],
}

impl Interrupts {
    fn enabled(&self, engine: usize) -> u32 {
        let (reg, shift) = SOURCES[engine].enable;
        self.enable[(reg == 0x19_0048) as usize] >> shift & 0xFFFF
    }
    fn shown(&self, engine: usize) -> u32 {
        self.events[engine] & !(self.mask[engine] >> SOURCES[engine].mask.1)
    }

    pub fn raise(&mut self, engine: usize, bits: u32) {
        let bits = bits & self.enabled(engine);
        self.events[engine] |= bits;
        if self.shown(engine) & bits != 0 {
            self.show(engine);
        }
    }

    fn show(&mut self, engine: usize) {
        let set = if self.serving { &mut self.second } else { &mut self.first };
        *set |= SOURCES[engine].bit;
    }

    pub fn pending(&self) -> bool {
        self.on && (self.first != 0 || self.display)
    }

    /// The display engine's line; only its rise is an interrupt.
    pub fn set_display(&mut self, line: bool) {
        self.display |= line && !self.line;
        self.line = line;
    }

    pub fn read(&mut self, reg: u32) -> Option<u32> {
        Some(match reg {
            PRIMARY => u32::from(self.on) * ENABLE | u32::from(self.display) * DISPLAY | u32::from(self.first != 0) * GRAPHICS,
            ENGINES => {
                self.serving |= self.first != 0;
                self.first
            }
            0x19_001C | 0x19_0064 | 0x19_0074 => 0,
            SELECTOR => self.selected,
            IDENTITY => {
                self.read |= self.identity & VALID != 0;
                self.identity
            }
            0x19_0030 => self.enable[0],
            0x19_0048 => self.enable[1],
            _ => self.mask[SOURCES.iter().position(|s| s.mask.0 == reg)?],
        })
    }

    pub fn write(&mut self, reg: u32, value: u32, log: &mut Log) -> bool {
        let mut need = |kept: bool, name, rule| {
            if !kept {
                log.note(Breach { name, place: "13:56", rule, address: reg as u64, value: value as u64 });
            }
        };
        match reg {
            PRIMARY => {
                self.on = value & ENABLE != 0;
                self.display &= value & DISPLAY == 0;
            }
            ENGINES => {
                // What came in since is no fault of the driver's: it is in
                // the second (13:55).
                need(value & self.first & !self.served == 0, "GT Interrupt DW0", "an engine's bit is cleared after its events were read");
                self.first &= !value;
                self.served &= !value;
                if self.first == 0 {
                    self.first = core::mem::take(&mut self.second);
                    self.serving = false;
                }
                // Events left behind show again.
                for i in 0..3 {
                    if self.shown(i) != 0 {
                        self.show(i);
                    }
                }
            }
            SELECTOR => {
                need(value.count_ones() == 1, "GT Interrupt IIR Selector", "one engine is selected at a time");
                need(value & !self.first == 0, "GT Interrupt IIR Selector", "only an engine whose bit is set is selected");
                need(self.identity & VALID == 0, "GT Interrupt IIR Selector", "the last engine's events are cleared before the next is selected");
                self.selected = value;
                self.read = false;
                self.served &= !value;
                if let Some(i) = SOURCES.iter().position(|s| s.bit == value) {
                    let bits = self.shown(i);
                    self.events[i] &= !bits;
                    self.identity = VALID | SOURCES[i].class << 16 | bits;
                }
            }
            IDENTITY => {
                if value & VALID != 0 {
                    if self.read {
                        self.served |= self.selected & self.first;
                    }
                    self.read = false;
                    self.identity = 0;
                    self.selected = 0;
                }
            }
            0x19_0030 => self.enable[0] = value,
            0x19_0048 => self.enable[1] = value,
            0x19_001C | 0x19_0064 | 0x19_0074 => {}
            _ => {
                let Some(i) = SOURCES.iter().position(|s| s.mask.0 == reg) else { return false };
                self.mask[i] = value;
                if self.shown(i) != 0 {
                    self.show(i);
                }
            }
        }
        true
    }
}
