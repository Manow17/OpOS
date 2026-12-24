//! What the command streamers work out themselves: numbers in their registers
//! (8:23), predicates (2a:1029), and copies of single words.

use crate::batch::Batch;
use crate::forms::*;

/// Registers of the render engine by their addresses (volume 2c).
pub mod reg {
    pub const PREDICATE_FIRST: u32 = 0x2400;
    pub const PREDICATE_SECOND: u32 = 0x2408;
    pub const START_VERTEX: u32 = 0x2430;
    pub const VERTEX_COUNT: u32 = 0x2434;
    pub const INSTANCE_COUNT: u32 = 0x2438;
    pub const START_INSTANCE: u32 = 0x243c;
    pub const BASE_VERTEX: u32 = 0x2440;
    /// Three of them.
    pub const GROUPS: u32 = 0x2500;
    /// Lanes that computed.
    pub const COMPUTED: u32 = 0x2290;
    /// How binding tables lie, among others.
    pub const GT_MODE: u32 = 0x7008;
    /// The copy engine's, which jumps ask.
    pub const COPY_RESULT: u32 = 0x2_241c;
}

/// General registers of 64 bits. `BASE` of the engine is added.
pub const RENDER: u32 = 0x2600;
pub const COPY: u32 = 0x2_2600;

#[derive(Clone, Copy)]
pub enum Do {
    Add = 0x100,
    Sub = 0x101,
    And = 0x102,
    Or = 0x103,
}

/// What becomes of a calculation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Result,
    /// All ones if it was 0, else 0; and the other way around.
    Zero,
    NotZero,
}

/// The engine's own arithmetic.
pub struct Numbers<'a> {
    pub batch: &'a mut Batch,
    pub base: u32,
}

impl Numbers<'_> {
    fn at(&self, register: u8) -> u32 {
        self.base + 8 * u32::from(register)
    }

    pub fn is(&mut self, register: u8, value: u64) {
        let at = self.at(register);
        set(self.batch, at, value as u32);
        set(self.batch, at + 4, (value >> 32) as u32);
    }

    /// Reads 64 bits, or 32 with nothing above them.
    pub fn load(&mut self, register: u8, from: u64) {
        let at = self.at(register);
        load(self.batch, at, from);
        load(self.batch, at + 4, from + 4);
    }

    pub fn load_word(&mut self, register: u8, from: u64) {
        let at = self.at(register);
        load(self.batch, at, from);
        set(self.batch, at + 4, 0);
    }

    /// Takes 64 bits of another register.
    pub fn take(&mut self, register: u8, from: u32) {
        let at = self.at(register);
        copy(self.batch, from, at);
        copy(self.batch, from + 4, at + 4);
    }

    pub fn give(&mut self, register: u8, to: u32) {
        let at = self.at(register);
        copy(self.batch, at, to);
        copy(self.batch, at + 4, to + 4);
    }

    pub fn store(&mut self, register: u8, to: u64) {
        let at = self.at(register);
        store(self.batch, at, to);
        store(self.batch, at + 4, to + 4);
    }

    /// `to` = `a` with `b`.
    pub fn work(&mut self, to: u8, a: u8, what: Do, b: u8, keep: Keep) {
        const LOAD: u32 = 0x080 << 20;
        const STORE: u32 = 0x180 << 20;
        const STORE_NOT: u32 = 0x580 << 20;
        const FIRST: u32 = 0x20 << 10;
        const SECOND: u32 = 0x21 << 10;
        const SUM: u32 = 0x31;
        const ZERO: u32 = 0x32;
        let end = match keep {
            Keep::Result => STORE | SUM,
            Keep::Zero => STORE | ZERO,
            Keep::NotZero => STORE_NOT | ZERO,
        };
        let words = [LOAD | FIRST | u32::from(a), LOAD | SECOND | u32::from(b), (what as u32) << 20, end | u32::from(to) << 10];
        self.batch.words.push(MATH | (words.len() as u32 - 1));
        self.batch.words.extend(words);
    }
}

/// MI_MATH, less the number of its operations (2a:1022).
const MATH: u32 = 0x0d00_0000;

pub fn set(batch: &mut Batch, register: u32, value: u32) {
    use mi_load_register_imm as m;
    batch.put(&m::FORM, |f| {
        f.set(m::REGISTER_OFFSET, register).set(m::DATA_DWORD, value);
    });
}

pub fn load(batch: &mut Batch, register: u32, from: u64) {
    use mi_load_register_mem as m;
    batch.put(&m::FORM, |f| {
        f.set(m::REGISTER_ADDRESS, register).set(m::MEMORY_ADDRESS, from);
    });
}

pub fn store(batch: &mut Batch, register: u32, to: u64) -> usize {
    use mi_store_register_mem as m;
    batch.put(&m::FORM, |f| {
        f.set(m::REGISTER_ADDRESS, register).set(m::MEMORY_ADDRESS, to);
    })
}

pub fn copy(batch: &mut Batch, from: u32, to: u32) {
    use mi_load_register_reg as m;
    batch.put(&m::FORM, |f| {
        f.set(m::SOURCE_REGISTER_ADDRESS, from).set(m::DESTINATION_REGISTER_ADDRESS, to);
    });
}

/// Copies a word of memory.
pub fn copy_word(batch: &mut Batch, from: u64, to: u64) -> usize {
    use mi_copy_mem_mem as m;
    batch.put(&m::FORM, |f| {
        f.set(m::DESTINATION_MEMORY_ADDRESS, to).set(m::SOURCE_MEMORY_ADDRESS, from);
    })
}

/// How a new predicate comes from two registers being equal.
pub enum Holds {
    /// They are not.
    Differ,
    /// The old one held until they were.
    Until,
}

pub fn predicate(batch: &mut Batch, how: Holds) {
    use mi_predicate as m;
    batch.put(&m::FORM, |f| {
        f.set(m::COMPARE_OPERATION, 2u32);
        match how {
            Holds::Differ => f.set(m::LOAD_OPERATION, 3u32),
            Holds::Until => f.set(m::LOAD_OPERATION, 2u32).set(m::COMBINE_OPERATION, 3u32),
        };
    });
}
