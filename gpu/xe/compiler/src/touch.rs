//! What an instruction reads and writes: whole registers, the flags, the
//! address register and the accumulator.

use opos_xe_isa::{Desc, File, Instr, Num, Opcode, Operand, Region};

/// A set of registers: r0 to r127, then the others.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Set([u64; 3]);

const FLAGS: usize = 128; // four of them
const ADDRESS: usize = 132;
const ACCUMULATOR: usize = 133;
/// How many there are.
pub const ALL: usize = 134;

impl Set {
    pub const EMPTY: Set = Set([0; 3]);

    /// Without the flags and the like, which are read when an instruction
    /// begins.
    pub fn registers(&self) -> Set {
        Set([self.0[0], self.0[1], 0])
    }

    pub fn add(&mut self, n: usize) {
        if let Some(word) = self.0.get_mut(n / 64) {
            *word |= 1 << (n % 64);
        }
    }

    pub fn has(&self, n: usize) -> bool {
        self.0.get(n / 64).is_some_and(|w| w >> (n % 64) & 1 != 0)
    }

    pub fn meets(&self, other: &Set) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }

    pub fn or(&self, other: &Set) -> Set {
        Set([0, 1, 2].map(|i| self.0[i] | other.0[i]))
    }

    pub fn is_empty(&self) -> bool {
        self.0 == [0; 3]
    }
}

pub fn size(num: Num) -> u16 {
    match num {
        Num::Ub | Num::B => 1,
        Num::Uw | Num::W | Num::Hf => 2,
        Num::Ud | Num::D | Num::F => 4,
        Num::Uq | Num::Q | Num::Df => 8,
    }
}

/// The last byte a region touches, counted from its first.
pub fn reach(region: Region, lanes: u8, num: Num, dst: bool) -> u16 {
    let last = u16::from(lanes) - 1;
    let elements = if dst {
        last * u16::from(region.h)
    } else {
        let w = u16::from(region.w.max(1));
        last / w * u16::from(region.v) + (last % w).max(if last >= w { w - 1 } else { 0 }) * u16::from(region.h)
    };
    (elements + 1) * size(num) - 1
}

/// How an instruction gets its results.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pace {
    /// One after another.
    Steady,
    /// Whenever they come: a message, or mathematics.
    Free,
    /// It makes none: jumps, and waiting itself.
    None,
}

pub fn pace(op: Opcode) -> Pace {
    match op {
        Opcode::Send | Opcode::Sendc | Opcode::Math => Pace::Free,
        Opcode::Sync | Opcode::Illegal | Opcode::Nop | Opcode::Jmpi | Opcode::Brd | Opcode::If | Opcode::Brc | Opcode::Else | Opcode::Endif | Opcode::While | Opcode::Break | Opcode::Cont | Opcode::Halt | Opcode::Call | Opcode::Ret => Pace::None,
        _ => Pace::Steady,
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Touch {
    pub reads: Set,
    pub writes: Set,
}

pub fn touch(i: &Instr) -> Touch {
    let mut t = Touch::default();
    let one = |set: &mut Set, o: &Operand, registers: Option<u8>, dst: bool| {
        let Operand::Reg { file, reg, sub, num, region, .. } = *o else { return };
        match file {
            File::Grf => {
                let from = u16::from(sub) * size(num);
                let count = registers.map_or((from + reach(region, i.lanes, num, dst)) / 32 + 1, u16::from);
                (0..count).for_each(|k| set.add(usize::from(reg) + usize::from(k)));
            }
            File::Flag => set.add(FLAGS + usize::from(reg * 2 + sub)),
            File::Address => set.add(ADDRESS),
            File::Accumulator => set.add(ACCUMULATOR),
            File::Null | File::Ip => {}
        }
    };
    let message = i.message.as_ref();
    for (k, src) in i.src.iter().enumerate() {
        if let Some(src) = src {
            one(&mut t.reads, src, message.map(|m| m.length.get(k).copied().unwrap_or(0)), false);
        }
    }
    let answer = message.map(|m| if let Desc::Imm(bits) = m.descriptor { (bits >> 20 & 31) as u8 } else { 31 });
    one(&mut t.writes, &i.dst, answer, true);
    if let Some(m) = message
        && (matches!(m.descriptor, Desc::Address(_)) || matches!(m.extended, Desc::Address(_)))
    {
        t.reads.add(ADDRESS);
    }
    if let Some((flag, ..)) = i.predicate {
        t.reads.add(FLAGS + usize::from(flag));
    }
    // A Sel compares for itself alone.
    if let Some((_, flag)) = i.condition
        && i.op != Opcode::Sel
    {
        t.writes.add(FLAGS + usize::from(flag));
    }
    if matches!(i.op, Opcode::Mach | Opcode::Mac) {
        t.reads.add(ACCUMULATOR);
        t.writes.add(ACCUMULATOR);
    }
    t
}
