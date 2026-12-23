//! `opos-xe-isa`: Xe-LP's instructions as the manual names them.

#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use opos_gputypes::Error;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum File { Null, Grf, Address, Accumulator, Flag, Ip }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Num { Ub, B, Uw, W, Ud, D, Uq, Q, Hf, F, Df }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region { pub v: u8, pub w: u8, pub h: u8 } // <v;w,h>; a destination uses h alone
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operand {
    Reg { file: File, reg: u8, sub: u8, num: Num, region: Region, negate: bool, abs: bool }, // sub: in units of num
    Imm { num: Num, bits: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Depend { pub distance: u8, pub pipe: u8, pub token: Option<(u8, TokenUse)> } // Gen12 has one pipe: 0
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenUse { Set, WaitWrite, WaitRead }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opcode { Illegal, Sync, Mov, Sel, Movi, Not, And, Or, Xor, Shr, Shl, Asr, Ror, Rol, Cmp, Cmpn, Csel, Bfrev, Bfe, Bfi1, Bfi2, Jmpi, Brd, If, Brc, Else, Endif, While, Break, Cont, Halt, Call, Ret, Send, Sendc, Math, Add, Mul, Avg, Frc, Rndu, Rndd, Rnde, Rndz, Mac, Mach, Lzd, Fbh, Fbl, Cbit, Addc, Subb, Mad, Madm, Lrp, Nop }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Desc { Imm(u32), Address(u8) } // Address: in a0.n; the descriptor itself only in a0.0
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Message { pub unit: u8, pub descriptor: Desc, pub extended: Desc, pub end: bool, pub length: [u8; 2] } // registers of src0 and src1
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instr {
    pub op: Opcode,
    pub lanes: u8, // 1 to 32
    pub first_lane: u8,
    pub no_mask: bool,
    pub predicate: Option<(u8, bool, u8)>, // flag f0.0 to f1.1, inverted, how lanes combine
    pub condition: Option<(u8, u8)>, // the test, the flag it writes
    pub saturate: bool,
    pub function: u8, // of Math and Sync
    pub dst: Operand,
    pub src: [Option<Operand>; 3],
    pub message: Option<Message>,
    pub jump: [i32; 2], // JIP and UIP, bytes from this instruction
    pub depend: Depend,
}

pub fn encode(instr: &Instr) -> Result<[u8; 16], Error> {
    let _ = instr;
    Err(Error::Unsupported)
}

pub fn decode(bytes: &[u8; 16]) -> Result<Instr, Error> {
    let _ = bytes;
    Err(Error::Unsupported)
}

/// Intel's own notation.
pub fn show(instr: &Instr) -> String {
    let _ = instr;
    unimplemented!("Phase 8 piece 16")
}

/// One of every form: each Opcode with each Num and operand kind the manual allows; the compiler makes no other.
pub fn forms() -> Vec<Instr> {
    unimplemented!("Phase 8 piece 16")
}
