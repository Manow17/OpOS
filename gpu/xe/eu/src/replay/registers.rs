//! The command streamer: its registers, and the commands that move numbers
//! between them and memory.

use crate::memory::Memory;
use crate::state::surface::bits;
use alloc::collections::BTreeMap;
use opos_gputypes::Error;

/// The render engine's own registers begin here.
const ENGINE: u32 = 0x2000;
const GENERAL: u32 = 0x2600; // sixteen of eight bytes
const SOURCES: [u32; 2] = [0x2400, 0x2408];
const PREDICATE: u32 = 0x2418;
const GT_MODE: u32 = 0x7008;
/// CACHE_MODE_0 and 1, GT_MODE: the upper half says which bits of the lower
/// one are written.
const MASKED: [u32; 3] = [0x7000, 0x7004, GT_MODE];

#[derive(Default)]
pub struct Registers {
    values: BTreeMap<u32, u32>,
}

/// A register's address in a command, and whether the engine's start is added.
fn place(word: u32, relative: bool) -> u32 {
    (word & 0x7f_fffc) + if relative { ENGINE } else { 0 }
}

impl Registers {
    pub fn get(&self, register: u32) -> u32 {
        self.values.get(&register).copied().unwrap_or(0)
    }

    fn set(&mut self, register: u32, value: u32) {
        let kept = if MASKED.contains(&register) { self.get(register) & !(value >> 16) & 0xffff } else { 0 };
        let taken = if MASKED.contains(&register) { value & value >> 16 } else { value };
        self.values.insert(register, kept | taken);
    }

    /// Whether binding tables lie at multiples of 256 bytes.
    pub fn aligns_tables(&self) -> bool {
        bits(self.get(GT_MODE), 10, 10) == 1
    }

    pub fn long(&self, register: u32) -> u64 {
        u64::from(self.get(register)) | u64::from(self.get(register + 4)) << 32
    }

    fn set_long(&mut self, register: u32, value: u64) {
        self.set(register, value as u32);
        self.set(register + 4, (value >> 32) as u32);
    }

    /// Adds to one of the pipeline's counters.
    pub fn count(&mut self, register: u32, more: u64) {
        self.set_long(register, self.long(register).wrapping_add(more));
    }

    /// Whether a command that asks for the predicate runs.
    pub fn allows(&self) -> bool {
        self.get(PREDICATE) & 1 == 1
    }

    /// MI_LOAD_REGISTER_IMM.
    pub fn load(&mut self, w: &[u32]) -> Result<(), Error> {
        let (pairs, []) = w[1..].as_chunks::<2>() else { return Err(Error::Invalid("half a register to load")) };
        pairs.iter().for_each(|[register, value]| self.set(place(*register, bits(w[0], 19, 19) == 1), *value));
        Ok(())
    }

    /// MI_LOAD_REGISTER_MEM.
    pub fn load_from(&mut self, [head, register, low, high]: [u32; 4], memory: &Memory) {
        let value = memory.word(super::state::address(low & !3, high));
        self.set(place(register, bits(head, 19, 19) == 1), value);
    }

    /// MI_STORE_REGISTER_MEM.
    pub fn store(&self, [head, register, low, high]: [u32; 4], memory: &Memory) {
        if bits(head, 21, 21) == 0 || self.allows() {
            let value = self.get(place(register, bits(head, 19, 19) == 1));
            memory.write(super::state::address(low & !3, high), &value.to_le_bytes());
        }
    }

    /// MI_LOAD_REGISTER_REG.
    pub fn copy(&mut self, [head, from, to]: [u32; 3]) {
        let value = self.get(place(from, bits(head, 18, 18) == 1));
        self.set(place(to, bits(head, 19, 19) == 1), value);
    }

    /// MI_PREDICATE.
    pub fn predicate(&mut self, word: u32) -> Result<(), Error> {
        let holds = match bits(word, 1, 0) {
            0 => true,
            1 => false,
            2 => self.long(SOURCES[0]) == self.long(SOURCES[1]),
            _ => return Err(Error::Unsupported),
        };
        let old = self.allows();
        let new = match bits(word, 4, 3) {
            0 => holds,
            1 => old & holds,
            2 => old | holds,
            _ => old ^ holds,
        };
        match bits(word, 7, 6) {
            0 => {}
            2 => self.set(PREDICATE, new.into()),
            3 => self.set(PREDICATE, (!new).into()),
            _ => return Err(Error::Invalid("a predicate loaded in a reserved way")),
        }
        Ok(())
    }

    /// MI_MATH.
    pub fn math(&mut self, program: &[u32]) -> Result<(), Error> {
        let reserved = Error::Invalid("a reserved instruction for the command streamer's arithmetic");
        let (mut sources, mut result, mut zero, mut carry) = ([0u64; 2], 0u64, false, false);
        for &word in program {
            let [op, to, from] = [bits(word, 31, 20), bits(word, 19, 10), bits(word, 9, 0)];
            let general = |n: u32| if n < 16 { Ok(GENERAL + n * 8) } else { Err(reserved) };
            let [a, b] = sources;
            let mut done = |(value, over)| (result, zero, carry) = (value, value == 0, over);
            match op {
                0 => {}
                0x080 | 0x480 | 0x081 | 0x481 => {
                    let value = match op & 1 {
                        0 => self.long(general(from)?),
                        _ => 0,
                    };
                    let source = sources.get_mut(to.wrapping_sub(0x20) as usize).ok_or(reserved)?;
                    *source = if op & 0x400 == 0 { value } else { !value };
                }
                0x100 => done(a.overflowing_add(b)),
                0x101 => done(a.overflowing_sub(b)),
                0x102 => done((a & b, false)),
                0x103 => done((a | b, false)),
                0x104 => done((a ^ b, false)),
                0x180 | 0x580 => {
                    // A flag is all ones or none.
                    let flag = |on| if on { u64::MAX } else { 0 };
                    let value = match from {
                        0x31 => result,
                        0x32 => flag(zero),
                        0x33 => flag(carry),
                        _ => return Err(reserved),
                    };
                    self.set_long(general(to)?, if op == 0x180 { value } else { !value });
                }
                _ => return Err(reserved),
            }
        }
        Ok(())
    }

    /// MI_ATOMIC on four or eight bytes.
    pub fn atomic(&mut self, w: &[u32], memory: &Memory) -> Result<(), Error> {
        let [head, low, high, ref data @ ..] = *w else { return Err(Error::Invalid("an atomic command that is too short")) };
        let op = bits(head, 15, 8);
        let bytes = match (op >> 5, bits(head, 20, 19)) {
            (0, 0) => 4,
            (1, 1) => 8,
            _ => return Err(Error::Unsupported),
        };
        // Two operands of up to four words, a word of each in turn.
        let operand = |n: usize| {
            if bits(head, 18, 18) == 0 {
                return self.long(GENERAL + n as u32 * 16);
            }
            let word = |k: usize| u64::from(data.get(n + 2 * k).copied().unwrap_or(0));
            word(0) | word(1) << 32
        };
        let [mut a, mut b] = [operand(0), operand(1)];
        if bytes == 4 {
            [a, b] = [a & 0xffff_ffff, b & 0xffff_ffff];
        }
        let signed = |v: u64| if bytes == 4 { i64::from(v as u32 as i32) } else { v as i64 };
        let change: fn(u64, u64) -> u64 = match op & 31 {
            1 => |old, a| old & a,
            2 => |old, a| old | a,
            3 => |old, a| old ^ a,
            4 => |_, a| a,
            5 => |old, _| old.wrapping_add(1),
            6 => |old, _| old.wrapping_sub(1),
            7 => u64::wrapping_add,
            8 => u64::wrapping_sub,
            9 => |old, a| a.wrapping_sub(old),
            0xc => u64::max,
            0xd => u64::min,
            // Those that need more than the two numbers.
            0xa | 0xb | 0xe => |old, _| old,
            _ => return Err(Error::Invalid("a reserved atomic command")),
        };
        let was = memory.swap(super::state::address(low & !3, high), bytes, |old| match op & 31 {
            0xa if signed(a) > signed(old) => a,
            0xb if signed(a) < signed(old) => a,
            0xe if old == a => b,
            _ => change(old, a),
        });
        if bits(head, 16, 16) == 1 {
            self.set_long(GENERAL + 4 * 8, was);
        }
        Ok(())
    }
}
