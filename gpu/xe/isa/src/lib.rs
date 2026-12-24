//! `opos-xe-isa`: Xe-LP's instructions as the manual names them.
//!
//! [`encode`] and [`decode`] turn an [`Instr`] into its 16 bytes and back,
//! [`show`] writes it as Intel's assembler does, [`forms`] lists every form.
//! What the manual forbids (types, regions, marks) is refused in both
//! directions, with the rule's name, by one check (`rules.rs`).
//!
//! **One instruction, one `Instr`:** what the bytes do not hold is ignored by
//! `encode` and comes back from `decode` in one fixed way: `v` and `w` of a
//! destination as 0, and as 0 the length of a message's part whose descriptor
//! is in an address register. Destinations that are not there are
//! [`Operand::NOTHING`]; the registers of messages, `call`, `ret` and jumps
//! are only taken as [`Operand::whole`] gives them.
//!
//! **What the fields do not say:**
//! * `Mach`, `Addc` and `Subb` always write the accumulator too (AccWrEn): the
//!   manual asks for it, and `mach` gives the low half without it.
//! * The source of `Movi` is `r[a0.n]`: `File::Address`, `sub` 0 or 8 counting
//!   address registers, `num` the numbers read.
//! * For the math macros INVM and RSQTM `sub` is the special accumulator
//!   (0 to 7, 8 for none) and the condition is [`EARLY_OUT`].
//! * `Desc::Address(n)` is the n-th 32-bit part of a0, 0 to 7.
//! * A jump goes by `jump` when it has no source, else by the register.
//! * In `And`, `Or`, `Xor` and `Not`, `negate` inverts the source's bits.
//! * The regions of three-source instructions: see [`region`].
//!
//! **Not on Xe-LP:** `Lrp` and `Madm` (the manual's opcode list and Intel's
//! assembler have neither), `math` for division and powers of floats, 64-bit
//! numbers, a multiplication of two 32-bit integers (use `Mul` by 16 bits with
//! `Mach`).

#![no_std]

extern crate alloc;

mod bits;
mod decode;
mod encode;
mod forms;
mod make;
mod ops;
mod rules;
mod show;

pub use decode::decode;
pub use encode::encode;
pub use forms::forms;
pub use make::region;
pub use show::show;

/// The functions of `Math`, for [`Instr::function`].
pub mod math {
    pub const INV: u8 = 1;
    /// Of base 2 by volume 9 ("Division by Zero Exception" and the function's
    /// notes); volume 2b's list says ln. Not measured.
    pub const LOG: u8 = 2;
    /// Volume 2b's list says e^x and nothing says 2^x; base 2 only follows
    /// from `LOG`. Not measured.
    pub const EXP: u8 = 3;
    pub const SQT: u8 = 4;
    pub const RSQT: u8 = 5;
    pub const SIN: u8 = 6;
    pub const COS: u8 = 7;
    pub const IDIV: u8 = 11; // the quotient, and the remainder in the register after it
    pub const IQOT: u8 = 12;
    pub const IREM: u8 = 13;
    pub const INVM: u8 = 14;
    pub const RSQTM: u8 = 15;
}
/// The functions of `Sync`, for [`Instr::function`].
pub mod sync {
    pub const NOP: u8 = 0;
    pub const ALLRD: u8 = 2;
    pub const ALLWR: u8 = 3;
    pub const BAR: u8 = 14;
    pub const HOST: u8 = 15;
}
/// The tests of [`Instr::condition`].
pub mod test {
    pub const EQ: u8 = 1;
    pub const NE: u8 = 2;
    pub const GT: u8 = 3;
    pub const GE: u8 = 4;
    pub const LT: u8 = 5;
    pub const LE: u8 = 6;
    pub const OV: u8 = 8;
    pub const UN: u8 = 9;
}
/// The test of the math macros' condition: the flag says where they are done already.
pub const EARLY_OUT: u8 = 0;
/// How lanes combine in [`Instr::predicate`]: each its own bit; the numbers up
/// to 13 (`all32h`) are any and all of two flags, then of 2, 4, 8, 16, 32 lanes.
pub const EACH_LANE: u8 = 1;
/// Registers of a thread.
pub const REGISTERS: u32 = 128;
/// Marks a thread can have in flight (`Depend::token`).
pub const TOKENS: u8 = 16;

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
pub struct Message {
    pub unit: u8,
    pub descriptor: Desc,
    pub extended: Desc,
    pub end: bool,
    /// The two threads of a pair send it one after the other (FusionCtrl);
    /// else as one, with one descriptor for both (9:523).
    pub alone: bool,
    pub length: [u8; 2], // registers of src0 and src1
}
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
