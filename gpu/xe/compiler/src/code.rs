//! Xe-LP's instructions over as many registers as it takes: what selection
//! writes and register allocation turns into real ones.

use alloc::vec::Vec;
use opos_xe_isa::{Desc, File, Instr, Message, Num, Opcode, Operand, Region};

/// Bytes of a register.
pub const GRF: u16 = 32;

/// Flags, 16 lanes each, and what they are for.
pub mod flag {
    pub const TEST: u8 = 0; // f0.0: the last comparison
    pub const SOME: u8 = 1; // f0.1: the lanes a message is for
    pub const ALIVE: u8 = 2; // f1.0: pixels whose writes count, all through the shader
    pub const BOTH: u8 = 3; // f1.1: two of them at once
}

/// Tests of a comparison, as the manual numbers them.
pub mod test {
    pub const EQUAL: u8 = 1;
    pub const UNEQUAL: u8 = 2;
    pub const GREATER: u8 = 3;
    pub const NOT_LESS: u8 = 4;
    pub const LESS: u8 = 5;
    pub const NOT_GREATER: u8 = 6;
}

const PACKED: Region = Region { v: 8, w: 8, h: 1 };
const SCALAR: Region = Region { v: 0, w: 1, h: 0 };

/// An operand: a piece of a register to be chosen, or one that is settled.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arg {
    Reg { reg: u32, at: u16, num: Num, region: Region, negate: bool, abs: bool }, // at: bytes
    Fixed(Operand),
}

impl Arg {
    /// A number for each lane, one after another.
    pub fn each(reg: u32, at: u16, num: Num) -> Arg {
        Arg::Reg { reg, at, num, region: PACKED, negate: false, abs: false }
    }

    /// One number for all lanes.
    pub fn one(reg: u32, at: u16, num: Num) -> Arg {
        Arg::Reg { reg, at, num, region: SCALAR, negate: false, abs: false }
    }

    pub fn ud(bits: u32) -> Arg {
        Arg::Fixed(Operand::Imm { num: Num::Ud, bits: bits.into() })
    }

    pub fn f(x: f32) -> Arg {
        Arg::Fixed(Operand::Imm { num: Num::F, bits: x.to_bits().into() })
    }

    pub fn uw(bits: u16) -> Arg {
        Arg::Fixed(Operand::Imm { num: Num::Uw, bits: bits.into() })
    }

    pub const fn null(num: Num) -> Arg {
        Arg::Fixed(Operand::Reg { file: File::Null, reg: 0, sub: 0, num, region: Region::to(1), negate: false, abs: false })
    }

    /// All 16 lanes of a flag as a number.
    pub fn flag(n: u8) -> Arg {
        Arg::Fixed(Operand::Reg { file: File::Flag, reg: n / 2, sub: n % 2, num: Num::Uw, region: SCALAR, negate: false, abs: false })
    }

    pub fn accumulator(num: Num) -> Arg {
        Arg::Fixed(Operand::Reg { file: File::Accumulator, reg: 0, sub: 0, num, region: PACKED, negate: false, abs: false })
    }

    /// a0.n, in double words.
    pub fn address(n: u8) -> Arg {
        Arg::Fixed(Operand::Reg { file: File::Address, reg: 0, sub: n, num: Num::Ud, region: SCALAR, negate: false, abs: false })
    }

    pub fn imm(self) -> Option<u32> {
        if let Arg::Fixed(Operand::Imm { bits, .. }) = self { Some(bits as u32) } else { None }
    }

    /// The same bits as another kind of number.
    pub fn of(mut self, kind: Num) -> Arg {
        match &mut self {
            Arg::Reg { num, .. } | Arg::Fixed(Operand::Reg { num, .. } | Operand::Imm { num, .. }) => *num = kind,
        }
        self
    }

    pub fn neg(mut self) -> Arg {
        match &mut self {
            Arg::Reg { negate, .. } => *negate = !*negate,
            Arg::Fixed(Operand::Imm { num, bits }) => *bits = if *num == Num::F { *bits ^ 1 << 31 } else { (*bits as u32).wrapping_neg().into() },
            Arg::Fixed(_) => unreachable!("no other operand is negated"),
        }
        self
    }

    pub fn abs(mut self) -> Arg {
        if let Arg::Reg { negate, abs, .. } = &mut self {
            (*negate, *abs) = (false, true);
        }
        self
    }

    pub fn is_each(self) -> bool {
        matches!(self, Arg::Reg { region: PACKED, .. })
    }

    /// What lanes `lane` and up read.
    pub fn from_lane(self, lane: u8) -> Arg {
        if self.is_each() { self.skip(u16::from(lane) * 4) } else { self }
    }

    /// The same some bytes on.
    pub fn skip(mut self, bytes: u16) -> Arg {
        if let Arg::Reg { at, .. } = &mut self {
            *at += bytes;
        }
        self
    }

    pub fn region(mut self, v: u8, w: u8, h: u8) -> Arg {
        if let Arg::Reg { region, .. } = &mut self {
            *region = Region { v, w, h };
        }
        self
    }

    /// The low (0) or high (1) halves of whole numbers.
    pub fn halves(self, high: u16) -> Arg {
        match self {
            Arg::Fixed(Operand::Imm { bits, .. }) => Arg::uw((bits >> (16 * high)) as u16),
            _ if self.is_each() => self.of(Num::Uw).skip(2 * high).region(16, 8, 2),
            _ => self.of(Num::Uw).skip(2 * high),
        }
    }
}

pub type Label = u32;

/// An instruction whose registers and jumps are not settled.
#[derive(Clone, Debug)]
pub struct Step {
    pub instr: Instr, // all but the operands and jumps
    pub dst: Arg,
    pub src: [Option<Arg>; 3],
    pub gets: u8, // registers a message brings
    pub idle: bool, // of no use when nobody reads what it brings
    pub to: [Option<Label>; 2],
}

impl Step {
    pub fn new(op: Opcode, lanes: u8) -> Step {
        let Arg::Fixed(null) = Arg::null(Num::Ud) else { unreachable!() };
        let instr = Instr {
            op,
            lanes,
            first_lane: 0,
            no_mask: false,
            predicate: None,
            condition: None,
            saturate: false,
            function: 0,
            dst: null,
            src: [None; 3],
            message: None,
            jump: [0; 2],
            depend: Default::default(),
        };
        Step { instr, dst: Arg::null(Num::Ud), src: [None; 3], gets: 0, idle: true, to: [None; 2] }
    }

    pub fn to(mut self, dst: Arg) -> Step {
        self.dst = dst;
        self
    }

    pub fn from(mut self, src: &[Arg]) -> Step {
        self.src = [0, 1, 2].map(|i| src.get(i).copied());
        self
    }

    /// For all lanes, running or not.
    pub fn all(mut self) -> Step {
        self.instr.no_mask = true;
        self
    }

    /// Only for the lanes of a flag, or for the others.
    pub fn when(mut self, flag: u8, not: bool) -> Step {
        self.instr.predicate = Some((flag, not, 1));
        self
    }

    /// As [`when`](Self::when), if there is a flag.
    pub fn within(self, flag: Option<u8>) -> Step {
        if let Some(f) = flag { self.when(f, false) } else { self }
    }

    pub fn test(mut self, test: u8, flag: u8) -> Step {
        self.instr.condition = Some((test, flag));
        self
    }

    /// The flag it writes. A Sel compares for itself alone.
    pub fn flag(&self) -> Option<u8> {
        self.instr.condition.filter(|_| self.instr.op != Opcode::Sel).map(|c| c.1)
    }

    pub fn function(mut self, f: u8) -> Step {
        self.instr.function = f;
        self
    }

    pub fn first(mut self, lane: u8) -> Step {
        self.instr.first_lane = lane;
        self
    }

    pub fn jump(mut self, near: Label, far: Label) -> Step {
        self.to = [Some(near), Some(far)];
        self
    }

    /// A message. The two descriptors get what follows from the rest.
    pub fn send(unit: u8, lanes: u8, descriptor: u32, extended: Desc, length: [u8; 2], gets: u8) -> Step {
        let mut step = Step::new(Opcode::Send, lanes);
        let total = u32::from(length[0]);
        let extended = match extended {
            Desc::Imm(bits) => Desc::Imm(bits | u32::from(length[1]) << 6),
            address => address,
        };
        let descriptor = Desc::Imm(descriptor | total << 25 | u32::from(gets) << 20);
        step.instr.message = Some(Message { unit, descriptor, extended, end: false, alone: false, length });
        step.gets = gets;
        step
    }

    /// It does something besides what it brings.
    pub fn lasting(mut self) -> Step {
        self.idle = false;
        self
    }

    /// A message that two threads which run as a pair may not send as one.
    pub fn alone(mut self) -> Step {
        if let Some(m) = &mut self.instr.message {
            m.alone = true;
        }
        self
    }

    pub fn ends(mut self) -> Step {
        if let Some(m) = &mut self.instr.message {
            m.end = true;
        }
        self.lasting()
    }
}

#[derive(Clone, Debug)]
pub enum Line {
    Do(Step),
    Here(Label),
    /// The start of a loop's body.
    Turn(Label),
}

/// Registers in a row that are allocated together.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub size: u8,
    pub at: Option<u8>, // where it has to be
    pub given: bool, // the thread starts with it
    pub keep: bool, // it stays in registers
}

/// A shader for one width.
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub lines: Vec<Line>,
    pub groups: Vec<Group>,
    pub labels: u32,
}

impl Code {
    pub fn group(&mut self, size: u8) -> u32 {
        self.groups.push(Group { size, at: None, given: false, keep: false });
        self.groups.len() as u32 - 1
    }

    pub fn group_at(&mut self, size: u8, at: u8, given: bool) -> u32 {
        self.groups.push(Group { size, at: Some(at), given, keep: !given });
        self.groups.len() as u32 - 1
    }

    pub fn label(&mut self) -> Label {
        self.labels += 1;
        self.labels - 1
    }

    pub fn put(&mut self, step: Step) {
        self.lines.push(Line::Do(step));
    }

    /// Takes out what makes only numbers nobody reads.
    pub fn sweep(&mut self) {
        let mut reads = alloc::vec![0u32; self.groups.len()];
        let count = |reads: &mut [u32], step: &Step, by: u32| {
            for a in step.src.iter().flatten() {
                if let Arg::Reg { reg, .. } = a {
                    reads[*reg as usize] = reads[*reg as usize].wrapping_add(by);
                }
            }
        };
        for line in &self.lines {
            if let Line::Do(step) = line {
                count(&mut reads, step, 1);
            }
        }
        loop {
            let before = self.lines.len();
            // Backwards, so that a chain goes at once.
            for i in (0..self.lines.len()).rev() {
                let Line::Do(step) = &mut self.lines[i] else { continue };
                let Arg::Reg { reg, num, .. } = step.dst else { continue };
                if reads[reg as usize] != 0 || !step.idle {
                    continue;
                }
                if step.flag().is_some() {
                    step.dst = Arg::null(num);
                    continue;
                }
                count(&mut reads, step, u32::MAX);
                self.lines.remove(i);
            }
            if self.lines.len() == before {
                return;
            }
        }
    }
}
