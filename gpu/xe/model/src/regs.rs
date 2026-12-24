//! Registers that only keep what is written to them, and the two wells that
//! have to be awake to reach most of them (13:1 to 13:8).

use crate::{Breach, Log};
use alloc::collections::BTreeMap;

pub const WAKE_GT: u32 = 0xA188;
pub const WAKE_RENDER: u32 = 0xA278;
const AWAKE_GT: u32 = 0x13_0044;
const AWAKE_RENDER: u32 = 0x0D84;

const GT: u8 = 1;
const RENDER: u8 = 2;

/// The wells a register needs. Where the text of the manual's table does not
/// say which of the two, both.
fn wells(reg: u32) -> u8 {
    match reg {
        WAKE_GT | WAKE_RENDER | AWAKE_RENDER => 0,
        0..=0x0BFF | 0x4400..=0x48FF | 0x9560..=0x95FF | 0xD000..=0xD7FF | 0x2_4000..=0x2_407F => 0,
        0x0C00..=0x0FFF | 0x9800..=0xAFFF | 0xB400..=0xB47F | 0xC000..=0xCFFF | 0xD900..=0xDBFF | 0xF000..=0xFFFF | 0x2_2000..=0x2_5FFF => GT,
        0x1000..=0x3_FFFF => GT | RENDER,
        _ => 0,
    }
}

/// Registers outside the engines whose high half says which low bits a
/// write changes.
fn masked(reg: u32) -> bool {
    matches!(reg, 0x7000..=0x73FF | 0xE100..=0xE1FF | 0xE400..=0xE4FF | WAKE_GT | WAKE_RENDER | 0x9424 | 0xCF04)
}

pub fn merge(old: u32, value: u32) -> u32 {
    old & !(value >> 16) & 0xFFFF | value & value >> 16
}

#[derive(Default)]
pub struct Registers(BTreeMap<u32, u32>);

/// Read only: the clock (19.2 MHz: every second tick of a crystal of 38.4,
/// 2c1:243), the slices and their halves that work (2c2:97, 98).
const CLOCK: u32 = 0x0D00;
const SLICES: u32 = 0x9138;
const SUBSLICES: u32 = 0x913C;

/// Dual subslices of a chip (4:"SKUs", rkl3:"SKUs"); six where it is not
/// known.
fn subslices(device: u32) -> u32 {
    match device {
        0x9A78 => 3,
        0x9A60 | 0x9A70 | 0x4C80..=0x4C9F => 2,
        0x9A68 => 1,
        _ => 6,
    }
}

impl Registers {
    pub fn new(device: u32) -> Registers {
        Registers([(CLOCK, 2 << 3 | 2 << 1), (SLICES, 1), (SUBSLICES, (1 << subslices(device)) - 1)].into())
    }

    pub fn get(&self, reg: u32) -> u32 {
        self.0.get(&reg).copied().unwrap_or(0)
    }
    pub fn set(&mut self, reg: u32, value: u32) {
        self.0.insert(reg, value);
    }
    pub fn is_set(&self, reg: u32) -> bool {
        self.0.contains_key(&reg)
    }
    /// Back to their first values.
    pub fn clear(&mut self, from: u32, to: u32) {
        self.0.retain(|&reg, _| reg < from || reg > to);
    }

    /// Whether the register can be reached, or notes that it cannot.
    pub fn awake(&self, reg: u32, log: &mut Log) -> bool {
        let up = u8::from(self.get(WAKE_GT) != 0) * GT | u8::from(self.get(WAKE_RENDER) != 0) * RENDER;
        let awake = wells(reg) & !up == 0;
        if !awake {
            log.note(Breach {
                name: "Force wake",
                place: "13:1",
                rule: "a register was used while its part of the chip slept",
                address: reg as u64,
                value: up as u64,
            });
        }
        awake
    }

    pub fn read(&self, reg: u32) -> u32 {
        match reg {
            // Each acknowledges its request at once.
            AWAKE_GT => self.get(WAKE_GT),
            AWAKE_RENDER => self.get(WAKE_RENDER),
            _ => self.get(reg),
        }
    }

    pub fn write(&mut self, reg: u32, value: u32) {
        let value = if masked(reg) { merge(self.get(reg), value) } else { value };
        if !matches!(reg, AWAKE_GT | AWAKE_RENDER | CLOCK | SLICES | SUBSLICES) {
            self.set(reg, value);
        }
    }
}
