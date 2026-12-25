//! The encoder: x86-64's general instructions as far as they are needed,
//! AVX, AVX2, FMA and F16C, written from Intel's manual (volume 2).
//!
//! A vector instruction is a constant ([`Vex`]) that says how it is encoded;
//! [`Asm`]'s methods take its operands. Constants the code reads lie behind
//! it, 32 bytes each, and are reached relative to the instruction pointer.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// A general register.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct R(pub u8);
pub const RAX: R = R(0);
pub const RCX: R = R(1);
pub const RDX: R = R(2);
pub const RBX: R = R(3);
pub const RSP: R = R(4);
pub const RBP: R = R(5);
pub const RSI: R = R(6);
pub const RDI: R = R(7);
pub const R8: R = R(8);
pub const R9: R = R(9);
pub const R10: R = R(10);
pub const R11: R = R(11);
pub const R12: R = R(12);
pub const R13: R = R(13);
pub const R14: R = R(14);
pub const R15: R = R(15);

/// A vector register.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Y(pub u8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Base {
    R(R),
    /// So many bytes into the constants.
    Data(u32),
}

/// `base + index * 2^scale + disp`. A gather's index is a vector register.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mem {
    pub base: Base,
    pub index: Option<(u8, u8)>,
    pub disp: i32,
}

pub const fn at(base: R, disp: i32) -> Mem {
    Mem { base: Base::R(base), index: None, disp }
}

impl Mem {
    pub const fn plus(self, by: i32) -> Mem {
        Mem { disp: self.disp + by, ..self }
    }
    pub const fn by(self, index: R, scale: u8) -> Mem {
        Mem { index: Some((index.0, scale)), ..self }
    }
    pub const fn lanes(self, index: Y, scale: u8) -> Mem {
        Mem { index: Some((index.0, scale)), ..self }
    }
}

/// A register, general or vector as the instruction has it, or memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rm {
    Reg(u8),
    Mem(Mem),
}

impl From<R> for Rm {
    fn from(r: R) -> Rm {
        Rm::Reg(r.0)
    }
}
impl From<Y> for Rm {
    fn from(r: Y) -> Rm {
        Rm::Reg(r.0)
    }
}
impl From<Mem> for Rm {
    fn from(m: Mem) -> Rm {
        Rm::Mem(m)
    }
}

// ------------------------------------------------------ vector instructions ----

/// How a vector instruction is encoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Vex {
    map: u8, // 1: 0F, 2: 0F38, 3: 0F3A
    pp: u8,  // 0: none, 1: 66, 2: F3, 3: F2
    op: u8,
    w: bool,
    long: bool, // 256 bits
    digit: u8,  // in ModRM's register field, where the operation is told apart there
}

const fn v(map: u8, pp: u8, op: u8) -> Vex {
    Vex { map, pp, op, w: false, long: true, digit: 0 }
}
const fn w(x: Vex) -> Vex {
    Vex { w: true, ..x }
}
const fn short(x: Vex) -> Vex {
    Vex { long: false, ..x }
}
const fn digit(x: Vex, digit: u8) -> Vex {
    Vex { digit, ..x }
}

// d = a op b: `rvm`.
pub const VADDPS: Vex = v(1, 0, 0x58);
pub const VSUBPS: Vex = v(1, 0, 0x5c);
pub const VMULPS: Vex = v(1, 0, 0x59);
pub const VDIVPS: Vex = v(1, 0, 0x5e);
pub const VMINPS: Vex = v(1, 0, 0x5d);
pub const VMAXPS: Vex = v(1, 0, 0x5f);
pub const VANDPS: Vex = v(1, 0, 0x54);
pub const VANDNPS: Vex = v(1, 0, 0x55); // !a & b
pub const VORPS: Vex = v(1, 0, 0x56);
pub const VXORPS: Vex = v(1, 0, 0x57);
pub const VADDPD: Vex = v(1, 1, 0x58);
pub const VSUBPD: Vex = v(1, 1, 0x5c);
pub const VMULPD: Vex = v(1, 1, 0x59);
pub const VDIVPD: Vex = v(1, 1, 0x5e);
pub const VMINPD: Vex = v(1, 1, 0x5d);
pub const VMAXPD: Vex = v(1, 1, 0x5f);
pub const VFMADD213PS: Vex = v(2, 1, 0xa8); // d = a * d + b
pub const VFMADD231PS: Vex = v(2, 1, 0xb8); // d = a * b + d

pub const VFNMADD231PS: Vex = v(2, 1, 0xbc); // d = d - a * b
pub const VFMADD213PD: Vex = w(VFMADD213PS);
pub const VFMADD231PD: Vex = w(VFMADD231PS);
pub const VPADDD: Vex = v(1, 1, 0xfe);
pub const VPSUBD: Vex = v(1, 1, 0xfa);
pub const VPADDQ: Vex = v(1, 1, 0xd4);
pub const VPSUBQ: Vex = v(1, 1, 0xfb);
pub const VPMULLD: Vex = v(2, 1, 0x40);
pub const VPMULDQ: Vex = v(2, 1, 0x28);
pub const VPMULUDQ: Vex = v(1, 1, 0xf4);
pub const VPAND: Vex = v(1, 1, 0xdb);
pub const VPOR: Vex = v(1, 1, 0xeb);
pub const VPXOR: Vex = v(1, 1, 0xef);
pub const VPCMPEQD: Vex = v(1, 1, 0x76);
pub const VPCMPGTD: Vex = v(1, 1, 0x66);
pub const VPCMPEQQ: Vex = v(2, 1, 0x29);
pub const VPCMPGTQ: Vex = v(2, 1, 0x37);
pub const VPMINSD: Vex = v(2, 1, 0x39);
pub const VPMAXSD: Vex = v(2, 1, 0x3d);
pub const VPMINUD: Vex = v(2, 1, 0x3b);
pub const VPMAXUD: Vex = v(2, 1, 0x3f);
pub const VPSLLVD: Vex = v(2, 1, 0x47);
pub const VPSRLVD: Vex = v(2, 1, 0x45);
pub const VPSRAVD: Vex = v(2, 1, 0x46);
pub const VPSLLVQ: Vex = w(VPSLLVD);
pub const VPSRLVQ: Vex = w(VPSRLVD);
pub const VPSHUFB: Vex = v(2, 1, 0x00);
pub const VPADDB: Vex = v(1, 1, 0xfc);
pub const VPMADDUBSW: Vex = v(2, 1, 0x04);
pub const VPMADDWD: Vex = v(1, 1, 0xf5);
pub const VPACKUSDW: Vex = v(2, 1, 0x2b);
pub const VPERMD: Vex = v(2, 1, 0x36); // `a`: the numbers of `b`'s lanes
pub const VUNPCKLPS: Vex = v(1, 0, 0x14);
pub const VUNPCKHPS: Vex = v(1, 0, 0x15);
pub const VMOVHPS: Vex = short(v(1, 0, 0x16)); // the lower 64 bits of a, 64 from memory
// d = a op b, with a number: `rvmi`.
pub const VCMPPS: Vex = v(1, 0, 0xc2);
pub const VCMPPD: Vex = v(1, 1, 0xc2);
pub const VSHUFPS: Vex = v(1, 0, 0xc6);
pub const VPBLENDD: Vex = v(3, 1, 0x02);
pub const VPERM2F128: Vex = v(3, 1, 0x06);
pub const VINSERTF128: Vex = v(3, 1, 0x18); // b of 128 bits
pub const VBLENDVPS: Vex = v(3, 1, 0x4a); // d = mask ? b : a: `blend`
pub const VBLENDVPD: Vex = v(3, 1, 0x4b);
// d = op a: `rm`.
pub const VMOVUPS: Vex = v(1, 0, 0x10);
pub const VMOVAPS: Vex = v(1, 0, 0x28);
pub const VSQRTPS: Vex = v(1, 0, 0x51);

pub const VPABSD: Vex = v(2, 1, 0x1e);
pub const VCVTDQ2PS: Vex = v(1, 0, 0x5b);
pub const VCVTTPS2DQ: Vex = v(1, 2, 0x5b);
pub const VCVTPS2DQ: Vex = v(1, 1, 0x5b);
pub const VCVTDQ2PD: Vex = v(1, 2, 0xe6); // from 128 bits, as the next six
pub const VCVTPS2PD: Vex = v(1, 0, 0x5a);
pub const VCVTPH2PS: Vex = v(2, 1, 0x13);
pub const VPMOVSXDQ: Vex = v(2, 1, 0x25);
pub const VPMOVZXDQ: Vex = v(2, 1, 0x35);
pub const VPMOVZXWD: Vex = v(2, 1, 0x33);
pub const VPMOVZXBD: Vex = v(2, 1, 0x31); // from 64
pub const VCVTPD2PS: Vex = v(1, 1, 0x5a); // to 128 bits
pub const VBROADCASTSS: Vex = v(2, 1, 0x18); // from 32 bits

pub const VMOVMSKPS: Vex = v(1, 0, 0x50); // to a general register
pub const VMOVD: Vex = short(v(1, 1, 0x6e)); // from one
pub const VMOVQ: Vex = w(VMOVD);
pub const VMOVD_OUT: Vex = short(v(1, 1, 0x7e)); // to one: `mr`
pub const VMOVUPS_OUT: Vex = v(1, 0, 0x11); // `mr`
pub const VMOVAPS_OUT: Vex = v(1, 0, 0x29); // `mr`
pub const XMM_LOAD: Vex = short(VMOVAPS);
pub const XMM_LOADU: Vex = short(VMOVUPS);
pub const XMM_STOREU: Vex = short(VMOVUPS_OUT);
pub const VMOVSD: Vex = short(v(1, 3, 0x10)); // from 64 bits in memory
pub const XMM_STORE: Vex = short(VMOVAPS_OUT);
// d = op a, with a number: `rmi`.
pub const VROUNDPS: Vex = v(3, 1, 0x08);
pub const VROUNDPD: Vex = v(3, 1, 0x09);
pub const VPERMILPS: Vex = v(3, 1, 0x04);

pub const VPERMQ: Vex = w(v(3, 1, 0x00));
pub const VEXTRACTF128: Vex = v(3, 1, 0x19); // `mri`, as the next
pub const VCVTPS2PH: Vex = v(3, 1, 0x1d);
// d = a shifted by a number: `shift`.
pub const VPSLLD: Vex = digit(v(1, 1, 0x72), 6);
pub const VPSRLD: Vex = digit(v(1, 1, 0x72), 2);
pub const VPSRAD: Vex = digit(v(1, 1, 0x72), 4);
pub const VPSLLQ: Vex = digit(v(1, 1, 0x73), 6);
pub const VPSRLQ: Vex = digit(v(1, 1, 0x73), 2);
/// `gather`.
pub const VPGATHERDD: Vex = v(2, 1, 0x90);

/// Comparisons of floats, quiet; all but the last are false with a NaN.
pub const EQ: u8 = 0;
pub const LT: u8 = 0x11;
pub const LE: u8 = 0x12;
pub const GE: u8 = 0x1d;
pub const ORDERED: u8 = 7;
pub const UNORDERED: u8 = 3;
pub const NE: u8 = 4;

// ----------------------------------------------------- general instructions ----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alu { Add = 0, Or = 1, And = 4, Sub = 5, Xor = 6, Cmp = 7 }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift { Left = 4, Right = 5 }

/// Conditions, as jumps and moves have them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum If { Below = 2, NotBelow = 3, Zero = 4, NotZero = 5, Above = 7, Less = 12, Greater = 15 }

/// 32 or 64 bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size { D, Q }
pub use Size::{D, Q};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label(u32);

/// Four bytes that hold the distance from their end (and `tail` bytes more) to
/// a constant.
struct Hole {
    at: u32,
    tail: u8,
}

#[derive(Default)]
pub struct Asm {
    code: Vec<u8>,
    data: Vec<u8>,
    known: BTreeMap<[u32; 8], u32>,
    holes: Vec<Hole>,
    labels: Vec<u32>,
    jumps: Vec<(u32, Label)>,
}

const ALIGN: usize = 32;
const NOWHERE: u32 = u32::MAX;

impl Asm {
    fn byte(&mut self, b: u8) {
        self.code.push(b);
    }

    fn word(&mut self, x: u32) {
        self.code.extend_from_slice(&x.to_le_bytes());
    }

    /// ModRM and what follows it; `tail` bytes of the instruction come after.
    fn modrm(&mut self, reg: u8, rm: Rm, tail: u8) {
        let reg = (reg & 7) << 3;
        let m = match rm {
            Rm::Reg(r) => return self.byte(0xc0 | reg | r & 7),
            Rm::Mem(m) => m,
        };
        let base = match m.base {
            Base::Data(offset) => {
                self.byte(reg | 5);
                self.holes.push(Hole { at: self.code.len() as u32, tail });
                return self.word(offset.wrapping_add_signed(m.disp));
            }
            Base::R(R(b)) => b & 7,
        };
        // rbp and r13 as a base always have a displacement.
        let mode = if m.disp == 0 && base != 5 { 0 } else if i8::try_from(m.disp).is_ok() { 0x40 } else { 0x80 };
        match m.index {
            Some((i, scale)) => {
                self.byte(mode | reg | 4);
                self.byte(scale << 6 | (i & 7) << 3 | base);
            }
            None => {
                self.byte(mode | reg | base);
                if base == 4 {
                    self.byte(0x24);
                }
            }
        }
        match mode {
            0x40 => self.byte(m.disp as u8),
            0x80 => self.word(m.disp as u32),
            _ => {}
        }
    }

    /// The fourth bits of the index and of the base, or of a register.
    fn high(rm: Rm) -> (bool, bool) {
        match rm {
            Rm::Reg(r) => (false, r > 7),
            Rm::Mem(m) => (m.index.is_some_and(|(i, _)| i > 7), matches!(m.base, Base::R(R(8..)))),
        }
    }

    fn vex(&mut self, x: Vex, reg: u8, second: u8, rm: Rm, tail: Option<u8>) {
        let (index, base) = Self::high(rm);
        let not = |b: bool, bit: u8| if b { 0 } else { 1 << bit };
        let rest = (!second & 15) << 3 | u8::from(x.long) << 2 | x.pp;
        if x.map == 1 && !x.w && !index && !base {
            self.byte(0xc5);
            self.byte(not(reg > 7, 7) | rest);
        } else {
            self.byte(0xc4);
            self.byte(not(reg > 7, 7) | not(index, 6) | not(base, 5) | x.map);
            self.byte(u8::from(x.w) << 7 | rest);
        }
        self.byte(x.op);
        self.modrm(reg, rm, tail.is_some().into());
        if let Some(t) = tail {
            self.byte(t);
        }
    }

    pub fn rvm(&mut self, x: Vex, d: Y, a: Y, b: impl Into<Rm>) {
        self.vex(x, d.0, a.0, b.into(), None);
    }
    pub fn rvmi(&mut self, x: Vex, d: Y, a: Y, b: impl Into<Rm>, n: u8) {
        self.vex(x, d.0, a.0, b.into(), Some(n));
    }
    /// `mask ? b : a`, by the top bit of each lane.
    pub fn blend(&mut self, x: Vex, d: Y, a: Y, b: impl Into<Rm>, mask: Y) {
        self.vex(x, d.0, a.0, b.into(), Some(mask.0 << 4));
    }
    pub fn rm(&mut self, x: Vex, d: Y, a: impl Into<Rm>) {
        self.vex(x, d.0, 0, a.into(), None);
    }
    pub fn rmi(&mut self, x: Vex, d: Y, a: impl Into<Rm>, n: u8) {
        self.vex(x, d.0, 0, a.into(), Some(n));
    }
    pub fn mr(&mut self, x: Vex, d: impl Into<Rm>, a: Y) {
        self.vex(x, a.0, 0, d.into(), None);
    }
    pub fn mri(&mut self, x: Vex, d: impl Into<Rm>, a: Y, n: u8) {
        self.vex(x, a.0, 0, d.into(), Some(n));
    }
    pub fn shift(&mut self, x: Vex, d: Y, a: Y, n: u8) {
        self.vex(x, x.digit, d.0, a.into(), Some(n));
    }
    /// The lanes whose mask is set; the mask is cleared. `d`, the index and the
    /// mask are three registers.
    pub fn gather(&mut self, d: Y, from: Mem, mask: Y) {
        self.vex(VPGATHERDD, d.0, mask.0, from.into(), None);
    }
    /// The top bits of the lanes.
    pub fn bits(&mut self, d: R, a: Y) {
        self.rm(VMOVMSKPS, Y(d.0), a);
    }

    fn plain(&mut self, size: Size, first: Option<u8>, op: &[u8], reg: u8, rm: Rm, tail: u8) {
        self.code.extend(first);
        let (index, base) = Self::high(rm);
        let rex = u8::from(size == Q) << 3 | u8::from(reg > 7) << 2 | u8::from(index) << 1 | u8::from(base);
        if rex != 0 {
            self.byte(0x40 | rex);
        }
        self.code.extend_from_slice(op);
        self.modrm(reg, rm, tail);
    }

    pub fn load(&mut self, size: Size, d: R, a: impl Into<Rm>) {
        self.plain(size, None, &[0x8b], d.0, a.into(), 0);
    }
    pub fn store(&mut self, size: Size, d: Mem, a: R) {
        self.plain(size, None, &[0x89], a.0, d.into(), 0);
    }
    pub fn store_imm(&mut self, d: Mem, n: u32) {
        self.plain(D, None, &[0xc7], 0, d.into(), 4);
        self.word(n);
    }
    pub fn load_byte(&mut self, d: R, a: Mem) {
        self.plain(D, None, &[0x0f, 0xb6], d.0, a.into(), 0);
    }
    /// Leaves the flags alone.
    pub fn imm(&mut self, d: R, n: u64) {
        let wide = n > u32::MAX.into();
        let rex = u8::from(wide) << 3 | u8::from(d.0 > 7);
        if rex != 0 {
            self.byte(0x40 | rex);
        }
        self.byte(0xb8 | d.0 & 7);
        self.code.extend_from_slice(&n.to_le_bytes()[..if wide { 8 } else { 4 }]);
    }
    pub fn lea(&mut self, d: R, a: Mem) {
        self.plain(Q, None, &[0x8d], d.0, a.into(), 0);
    }
    pub fn alu(&mut self, op: Alu, size: Size, d: R, a: impl Into<Rm>) {
        self.plain(size, None, &[(op as u8) << 3 | 3], d.0, a.into(), 0);
    }
    /// The same with memory as what is changed.
    pub fn alu_out(&mut self, op: Alu, size: Size, d: Mem, a: R) {
        self.plain(size, None, &[(op as u8) << 3 | 1], a.0, d.into(), 0);
    }
    pub fn alu_imm(&mut self, op: Alu, size: Size, d: impl Into<Rm>, n: i32) {
        let small = i8::try_from(n).is_ok();
        self.plain(size, None, &[if small { 0x83 } else { 0x81 }], op as u8, d.into(), if small { 1 } else { 4 });
        if small { self.byte(n as u8) } else { self.word(n as u32) }
    }
    pub fn test(&mut self, size: Size, a: R, b: R) {
        self.plain(size, None, &[0x85], b.0, a.into(), 0);
    }
    pub fn shift_imm(&mut self, op: Shift, size: Size, d: R, n: u8) {
        self.plain(size, None, &[0xc1], op as u8, d.into(), 1);
        self.byte(n);
    }
    pub fn mul_imm(&mut self, size: Size, d: R, a: impl Into<Rm>, n: i32) {
        self.plain(size, None, &[0x69], d.0, a.into(), 4);
        self.word(n as u32);
    }
    pub fn mul(&mut self, size: Size, d: R, a: impl Into<Rm>) {
        self.plain(size, None, &[0x0f, 0xaf], d.0, a.into(), 0);
    }
    pub fn mov_if(&mut self, on: If, size: Size, d: R, a: impl Into<Rm>) {
        self.plain(size, None, &[0x0f, 0x40 | on as u8], d.0, a.into(), 0);
    }
    /// The number of the lowest set bit.
    pub fn lowest(&mut self, d: R, a: R) {
        self.plain(D, Some(0xf3), &[0x0f, 0xbc], d.0, a.into(), 0);
    }
    /// How many bits are set.
    pub fn count_bits(&mut self, d: R, a: R) {
        self.plain(D, Some(0xf3), &[0x0f, 0xb8], d.0, a.into(), 0);
    }
    /// The low bits of `a` where `places` has bits, one after the other.
    pub fn deposit(&mut self, d: R, a: R, places: R) {
        self.vex(w(short(v(2, 3, 0xf5))), d.0, a.0, places.into(), None);
    }
    /// Clears the lowest set bit; the zero flag tells whether none is left.
    pub fn clear_lowest(&mut self, d: R, a: R) {
        self.vex(short(v(2, 0, 0xf3)), 1, d.0, a.into(), None);
    }
    /// Adds `a` to memory and gives in it what was there.
    pub fn exchange_add(&mut self, lock: bool, size: Size, m: Mem, a: R) {
        self.plain(size, lock.then_some(0xf0), &[0x0f, 0xc1], a.0, m.into(), 0);
    }
    /// If memory holds rax, stores `a`, else loads rax.
    pub fn compare_exchange(&mut self, lock: bool, size: Size, m: Mem, a: R) {
        self.plain(size, lock.then_some(0xf0), &[0x0f, 0xb1], a.0, m.into(), 0);
    }
    /// Always atomic.
    pub fn exchange(&mut self, size: Size, m: Mem, a: R) {
        self.plain(size, None, &[0x87], a.0, m.into(), 0);
    }

    pub fn load_mxcsr(&mut self, m: Mem) {
        self.plain(D, None, &[0x0f, 0xae], 2, m.into(), 0);
    }
    pub fn store_mxcsr(&mut self, m: Mem) {
        self.plain(D, None, &[0x0f, 0xae], 3, m.into(), 0);
    }
    pub fn clear_uppers(&mut self) {
        self.code.extend_from_slice(&[0xc5, 0xf8, 0x77]);
    }
    pub fn push(&mut self, r: R) {
        self.stack(0x50, r);
    }
    pub fn pop(&mut self, r: R) {
        self.stack(0x58, r);
    }
    fn stack(&mut self, op: u8, r: R) {
        if r.0 > 7 {
            self.byte(0x41);
        }
        self.byte(op | r.0 & 7);
    }
    pub fn call(&mut self, to: impl Into<Rm>) {
        self.plain(D, None, &[0xff], 2, to.into(), 0);
    }
    pub fn ret(&mut self) {
        self.byte(0xc3);
    }

    // ------------------------------------------------------------- places ----

    pub fn label(&mut self) -> Label {
        self.labels.push(NOWHERE);
        Label(self.labels.len() as u32 - 1)
    }
    pub fn here(&mut self, l: Label) {
        self.labels[l.0 as usize] = self.code.len() as u32;
    }
    pub fn jump(&mut self, l: Label) {
        self.byte(0xe9);
        self.target(l);
    }
    pub fn jump_if(&mut self, on: If, l: Label) {
        self.byte(0x0f);
        self.byte(0x80 | on as u8);
        self.target(l);
    }
    fn target(&mut self, l: Label) {
        self.jumps.push((self.code.len() as u32, l));
        self.word(0);
    }

    /// Eight words behind the code.
    pub fn data(&mut self, x: [u32; 8]) -> Mem {
        let next = self.data.len() as u32;
        let offset = *self.known.entry(x).or_insert(next);
        if offset == next {
            x.iter().for_each(|w| self.data.extend_from_slice(&w.to_le_bytes()));
        }
        Mem { base: Base::Data(offset), index: None, disp: 0 }
    }
    pub fn all(&mut self, x: u32) -> Mem {
        self.data([x; 8])
    }

    /// `start`, this code and the constants as bytes that run wherever they
    /// lie, aligned to 32. `start` has no labels and no constants.
    pub fn finish(mut self, start: Asm) -> Vec<u8> {
        debug_assert!(start.holes.is_empty() && start.labels.is_empty());
        for (at, l) in core::mem::take(&mut self.jumps) {
            let to = self.labels[l.0 as usize];
            debug_assert!(to != NOWHERE);
            self.patch(at, to.wrapping_sub(at + 4));
        }
        let shift = start.code.len() as u32;
        let data = (start.code.len() + self.code.len()).next_multiple_of(ALIGN) as u32;
        for h in core::mem::take(&mut self.holes) {
            let at = h.at as usize;
            let offset = u32::from_le_bytes(self.code[at..at + 4].try_into().expect("four bytes"));
            self.patch(h.at, (data + offset).wrapping_sub(shift + h.at + 4 + u32::from(h.tail)));
        }
        let mut out = start.code;
        out.append(&mut self.code);
        out.resize(data as usize, 0xcc);
        out.append(&mut self.data);
        out
    }

    fn patch(&mut self, at: u32, x: u32) {
        self.code[at as usize..at as usize + 4].copy_from_slice(&x.to_le_bytes());
    }
}

#[cfg(test)]
mod tests;
