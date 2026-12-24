//! The opcodes: numbers, names, and how each is laid out.

use crate::Opcode;

/// How an instruction's bits are laid out and what it needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    /// `nop`, `illegal`.
    Bare,
    Sync,
    One,
    Two,
    Three,
    Math,
    Indexed,
    Send,
    /// A jump; which of its two distances it has, and whether a register can
    /// give them instead.
    Jump { both: bool, register: bool },
    Call,
    Return,
}

pub struct Op {
    pub op: Opcode,
    pub code: u32,
    pub name: &'static str,
    pub shape: Shape,
}

const fn op(op: Opcode, code: u32, name: &'static str, shape: Shape) -> Op {
    Op { op, code, name, shape }
}

/// All of Xe-LP's that `Opcode` names.
pub const OPS: &[Op] = {
    use Opcode as O;
    use Shape::*;
    const FAR: Shape = Jump { both: true, register: false };
    &[
        op(O::Illegal, 0x00, "illegal", Bare),
        op(O::Sync, 0x01, "sync", Sync),
        op(O::Jmpi, 0x20, "jmpi", Jump { both: false, register: true }),
        op(O::Brd, 0x21, "brd", Jump { both: false, register: true }),
        op(O::If, 0x22, "if", FAR),
        op(O::Brc, 0x23, "brc", Jump { both: true, register: true }),
        op(O::Else, 0x24, "else", FAR),
        op(O::Endif, 0x25, "endif", Jump { both: false, register: false }),
        op(O::While, 0x27, "while", Jump { both: false, register: false }),
        op(O::Break, 0x28, "break", FAR),
        op(O::Cont, 0x29, "cont", FAR),
        op(O::Halt, 0x2a, "halt", FAR),
        op(O::Call, 0x2c, "call", Call),
        op(O::Ret, 0x2d, "ret", Return),
        op(O::Send, 0x31, "send", Send),
        op(O::Sendc, 0x32, "sendc", Send),
        op(O::Math, 0x38, "math", Math),
        op(O::Add, 0x40, "add", Two),
        op(O::Mul, 0x41, "mul", Two),
        op(O::Avg, 0x42, "avg", Two),
        op(O::Frc, 0x43, "frc", One),
        op(O::Rndu, 0x44, "rndu", One),
        op(O::Rndd, 0x45, "rndd", One),
        op(O::Rnde, 0x46, "rnde", One),
        op(O::Rndz, 0x47, "rndz", One),
        op(O::Mac, 0x48, "mac", Two),
        op(O::Mach, 0x49, "mach", Two),
        op(O::Lzd, 0x4a, "lzd", One),
        op(O::Fbh, 0x4b, "fbh", One),
        op(O::Fbl, 0x4c, "fbl", One),
        op(O::Cbit, 0x4d, "cbit", One),
        op(O::Addc, 0x4e, "addc", Two),
        op(O::Subb, 0x4f, "subb", Two),
        op(O::Mad, 0x5b, "mad", Three),
        op(O::Nop, 0x60, "nop", Bare),
        op(O::Mov, 0x61, "mov", One),
        op(O::Sel, 0x62, "sel", Two),
        op(O::Movi, 0x63, "movi", Indexed),
        op(O::Not, 0x64, "not", One),
        op(O::And, 0x65, "and", Two),
        op(O::Or, 0x66, "or", Two),
        op(O::Xor, 0x67, "xor", Two),
        op(O::Shr, 0x68, "shr", Two),
        op(O::Shl, 0x69, "shl", Two),
        op(O::Asr, 0x6c, "asr", Two),
        op(O::Ror, 0x6e, "ror", Two),
        op(O::Rol, 0x6f, "rol", Two),
        op(O::Cmp, 0x70, "cmp", Two),
        op(O::Cmpn, 0x71, "cmpn", Two),
        op(O::Csel, 0x72, "csel", Three),
        op(O::Bfrev, 0x77, "bfrev", One),
        op(O::Bfe, 0x78, "bfe", Three),
        op(O::Bfi1, 0x79, "bfi1", Two),
        op(O::Bfi2, 0x7a, "bfi2", Three),
    ]
};

/// `None`: the family does not have it.
pub fn of(op: Opcode) -> Option<&'static Op> {
    OPS.iter().find(|o| o.op == op)
}

pub fn from_code(code: u32) -> Option<&'static Op> {
    OPS.iter().find(|o| o.code == code)
}

/// The accumulator is written too (AccWrEn).
pub fn writes_accumulator(op: Opcode) -> bool {
    matches!(op, Opcode::Mach | Opcode::Addc | Opcode::Subb)
}

/// `negate` inverts the bits.
pub fn logic(op: Opcode) -> bool {
    matches!(op, Opcode::And | Opcode::Or | Opcode::Xor | Opcode::Not)
}

/// Runs beside the pipe and ends in any order: it takes a token.
pub fn out_of_order(op: Opcode) -> bool {
    matches!(op, Opcode::Send | Opcode::Sendc | Opcode::Math)
}
