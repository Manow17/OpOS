//! The 128 bits of an instruction, and the small encodings its fields share.

use crate::{File, Num};

/// Where fields begin and how many bits they have, for the parts all formats
/// have, or those of one and two sources.
pub type Field = (u32, u32);
pub const OPCODE: Field = (0, 7);
pub const MARK: Field = (8, 8);
pub const LANES: Field = (16, 3);
pub const FIRST: Field = (19, 3);
pub const FLAG: Field = (22, 2);
pub const PREDICATE: Field = (24, 4);
pub const INVERT: Field = (28, 1);
pub const NO_MASK: Field = (31, 1);
pub const WRITE_ACC: Field = (33, 1);
pub const SATURATE: Field = (34, 1);
/// The condition's test; the function of Math and Sync; a message's unit.
pub const TEST: Field = (92, 4);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Bits(pub u128);

impl Bits {
    pub fn get(self, (at, count): Field) -> u32 {
        (self.0 >> at) as u32 & mask(count)
    }

    /// Bits not set before; `value` fits.
    pub fn put(&mut self, field: Field, value: u32) {
        debug_assert!(value <= mask(field.1), "{value:#x} in {} bits", field.1);
        self.0 |= u128::from(value & mask(field.1)) << field.0;
    }

    pub fn signed(self, at: u32) -> i32 {
        self.get((at, 32)) as i32
    }
}

fn mask(count: u32) -> u32 {
    u32::MAX >> (32 - count)
}

impl Num {
    pub const ALL: [Num; 11] = [Num::Ub, Num::B, Num::Uw, Num::W, Num::Ud, Num::D, Num::Uq, Num::Q, Num::Hf, Num::F, Num::Df];

    /// Bytes.
    pub fn size(self) -> u32 {
        match self {
            Num::Ub | Num::B => 1,
            Num::Uw | Num::W | Num::Hf => 2,
            Num::Ud | Num::D | Num::F => 4,
            Num::Uq | Num::Q | Num::Df => 8,
        }
    }

    pub fn float(self) -> bool {
        matches!(self, Num::Hf | Num::F | Num::Df)
    }

    /// Its code: two bits for the size, one for signed, one for float.
    pub(crate) fn code(self) -> u32 {
        let kind = match self {
            Num::Ub | Num::Uw | Num::Ud | Num::Uq => 0,
            Num::B | Num::W | Num::D | Num::Q => 4,
            Num::Hf | Num::F | Num::Df => 8,
        };
        kind | self.size().trailing_zeros()
    }

    pub(crate) fn from_code(code: u32) -> Option<Num> {
        Num::ALL.into_iter().find(|n| n.code() == code)
    }
}

/// A register's file as one bit, and its number.
pub fn register(file: File, reg: u8) -> (u32, u32) {
    let kind = match file {
        File::Grf => return (1, reg.into()),
        File::Null => 0,
        File::Address => 0x10,
        File::Accumulator => 0x20,
        File::Flag => 0x30,
        File::Ip => 0xa0,
    };
    (0, kind | u32::from(reg & 15))
}

pub fn from_register(general: u32, number: u32) -> Option<(File, u8)> {
    if general == 1 {
        return Some((File::Grf, number as u8));
    }
    let file = match number >> 4 {
        0 => File::Null,
        1 => File::Address,
        2 => File::Accumulator,
        3 => File::Flag,
        10 => File::Ip,
        _ => return None,
    };
    Some((file, (number & 15) as u8))
}

/// Strides: 0, 1, 2, 4, ... as 0, 1, 2, 3, ...
pub fn stride(elements: u8) -> u32 {
    if elements == 0 { 0 } else { elements.trailing_zeros() + 1 }
}

pub fn from_stride(code: u32) -> u8 {
    if code == 0 { 0 } else { 1u8.checked_shl(code - 1).unwrap_or(0) }
}
