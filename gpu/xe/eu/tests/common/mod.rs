//! Instructions by hand, and one thread to run them on.
#![allow(dead_code)]

use opos_gputypes::Error;
use opos_xe_eu::execute_decoded;
use opos_xe_isa::*;

pub type Registers = [[u8; 32]; 128];

pub fn reg(file: File, reg: u8, sub: u8, num: Num, (v, w, h): (u8, u8, u8)) -> Operand {
    Operand::Reg { file, reg, sub, num, region: Region { v, w, h }, negate: false, abs: false }
}

/// r`n`.`sub`<v;w,h>
pub fn r(n: u8, sub: u8, num: Num, region: (u8, u8, u8)) -> Operand {
    reg(File::Grf, n, sub, num, region)
}

/// Eight elements side by side, or as many as there are.
pub fn row(n: u8, num: Num) -> Operand {
    r(n, 0, num, (8, 8, 1))
}

pub fn one(n: u8, sub: u8, num: Num) -> Operand {
    r(n, sub, num, (0, 1, 0))
}

/// A destination.
pub fn to(n: u8, num: Num, stride: u8) -> Operand {
    r(n, 0, num, (0, 0, stride))
}

pub fn null(num: Num) -> Operand {
    Operand::null(num)
}

pub fn acc(n: u8, num: Num) -> Operand {
    reg(File::Accumulator, n, 0, num, (8, 8, 1))
}

pub fn flag(n: u8, sub: u8, num: Num) -> Operand {
    reg(File::Flag, n, sub, num, (0, 1, 0))
}

pub fn imm(num: Num, bits: u64) -> Operand {
    Operand::Imm { num, bits }
}

pub fn float(x: f32) -> Operand {
    imm(Num::F, x.to_bits().into())
}

pub fn minus(o: Operand) -> Operand {
    let Operand::Reg { file, reg, sub, num, region, negate, abs } = o else { panic!("an immediate") };
    Operand::Reg { file, reg, sub, num, region, negate: !negate, abs }
}

pub fn abs(o: Operand) -> Operand {
    let Operand::Reg { file, reg, sub, num, region, .. } = o else { panic!("an immediate") };
    Operand::Reg { file, reg, sub, num, region, negate: false, abs: true }
}

/// Waits for the instruction before it, and with that for all before.
pub fn op(op: Opcode, lanes: u8, dst: Operand, src: &[Operand]) -> Instr {
    Instr {
        op,
        lanes,
        first_lane: 0,
        no_mask: false,
        predicate: None,
        condition: None,
        saturate: false,
        function: 0,
        dst,
        src: [0, 1, 2].map(|k| src.get(k).copied()),
        message: None,
        jump: [0; 2],
        depend: Depend { distance: 1, pipe: 0, token: None },
    }
}

/// Jumps by so many instructions.
pub fn flow(code: Opcode, lanes: u8, jump: [i32; 2]) -> Instr {
    Instr { jump: jump.map(|j| j * 16), ..op(code, lanes, null(Num::Ud), &[]) }
}

pub fn math(function: u8, lanes: u8, dst: Operand, src: &[Operand]) -> [Instr; 2] {
    let mark = |token| Depend { distance: 1, pipe: 0, token: Some((3, token)) };
    [Instr { function, depend: mark(TokenUse::Set), ..op(Opcode::Math, lanes, dst, src) }, Instr { depend: mark(TokenUse::WaitWrite), ..op(Opcode::Sync, 1, null(Num::Ud), &[]) }]
}

pub fn send(unit: u8, lanes: u8, dst: Operand, answer: u32, src: [(u8, u8); 2]) -> Instr {
    let block = |(n, length): (u8, u8)| (length != 0).then_some(Operand::whole(n));
    let length = src.map(|s| s.1);
    let words = [answer << 20 | u32::from(length[0]) << 25, u32::from(length[1]) << 6];
    Instr { message: Some(Message { unit, descriptor: Desc::Imm(words[0]), extended: Desc::Imm(words[1]), end: false, alone: false, length }), src: [block(src[0]), block(src[1]), None], ..op(Opcode::Send, lanes, dst, &[]) }
}

pub fn end(lanes: u8) -> Instr {
    let mut i = send(7, lanes, null(Num::Ud), 0, [(127, 1), (0, 0)]);
    i.message.as_mut().unwrap().end = true;
    i
}

/// Runs the instructions, and an end behind them. A message answers with its own number in every byte.
pub fn run(program: &[Instr], lanes: u32, registers: &mut Registers) -> Result<(), Error> {
    let mut all = program.to_vec();
    all.push(end(32));
    let mut count = 0;
    execute_decoded(&all, 0, lanes, registers, &mut |i, words, registers, _| {
        count += 1;
        if let Operand::Reg { file: File::Grf, reg, .. } = i.dst {
            registers[reg as usize..][..(words[0] >> 20 & 31) as usize].fill([count; 32]);
        }
    })
}

pub fn fresh() -> Box<Registers> {
    Box::new([[0; 32]; 128])
}

pub fn put(registers: &mut Registers, n: usize, num: Num, values: &[u64]) {
    let size = opos_xe_eu::unit::num::size(num);
    for (k, v) in values.iter().enumerate() {
        registers.as_flattened_mut()[n * 32 + k * size..][..size].copy_from_slice(&v.to_le_bytes()[..size]);
    }
}

/// `count` elements from register `n` on, `stride` apart.
pub fn get(registers: &Registers, n: usize, num: Num, stride: usize, count: usize) -> Vec<u64> {
    let size = opos_xe_eu::unit::num::size(num);
    (0..count).map(|k| registers.as_flattened()[n * 32 + k * size * stride..][..size].iter().rev().fold(0, |a, b| a << 8 | u64::from(*b))).collect()
}

pub fn floats(bits: Vec<u64>) -> Vec<f32> {
    bits.into_iter().map(|b| f32::from_bits(b as u32)).collect()
}

/// Numbers without a pattern, the same each time.
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n
    }
}
