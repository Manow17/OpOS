//! Carries out finished instructions as the manual's pseudocode says, and
//! nothing more: only the forms the compiler makes. What the manual leaves open
//! gives nonsense here, so that a shader that lets it happen shows.

use opos_xe_isa::{Desc, File, Instr, Num, Opcode, Operand, math, test};
use std::cell::Cell;

pub type Registers = [[u8; 32]; 128];
/// The instruction, its two descriptors, the registers, the lanes it is for.
pub type Send<'a> = &'a mut dyn FnMut(&Instr, [u32; 2], &mut Registers, u32);

const NONSENSE: i64 = 0x0bad_f00d;

/// Registers, then the four flags, the address register, the accumulator.
#[derive(Clone, Copy, Default)]
pub struct Places([u64; 3]);

const FLAGS: usize = 128;
const ADDRESS: usize = 132;
const ACCUMULATOR: usize = 133;

impl Places {
    fn add(&mut self, from: usize, count: usize) {
        (from..from + count).for_each(|n| self.0[n / 64] |= 1 << (n % 64));
    }

    pub fn meets(&self, other: &Places) -> bool {
        (0..3).any(|k| self.0[k] & other.0[k] != 0)
    }

    pub fn each(&self) -> impl Iterator<Item = usize> + '_ {
        (0..192).filter(|n| self.0[n / 64] >> (n % 64) & 1 == 1)
    }

    /// Without the flags and the like.
    pub fn registers(&self) -> Places {
        Places([self.0[0], self.0[1], 0])
    }
}

/// An instruction that ran, and what it really read and wrote.
#[derive(Clone, Copy)]
pub struct Did {
    pub at: usize,
    pub reads: Places,
    pub writes: Places,
}

#[derive(Clone, Copy, Debug)]
enum Number {
    I(i64),
    F(f32),
}
use Number::{F, I};

impl Number {
    fn int(self) -> i64 {
        if let I(x) = self { x } else { panic!("a float where an integer is wanted") }
    }

    fn float(self) -> f32 {
        if let F(x) = self { x } else { panic!("an integer where a float is wanted") }
    }
}

fn flush(x: f32) -> f32 {
    if x.is_subnormal() { 0f32.copysign(x) } else { x }
}

/// To 24 bits as if there were no smallest exponent; then the small ones are
/// zero. Rounded as a denormal number one could still become the first normal.
fn rounded(x: f64) -> f32 {
    let small = (x * 2f64.powi(64)) as f32;
    if small.abs() < 2f32.powi(-62) { 0f32.copysign(small) } else { x as f32 }
}

fn half(h: u16) -> f32 {
    let (e, m) = (h >> 10 & 31, f32::from(h & 1023));
    let size = match e {
        0 => m * 2f32.powi(-24),
        31 if m == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1024.0 + m) * 2f32.powi(i32::from(e) - 25),
    };
    if h >> 15 == 0 { size } else { -size }
}

fn size(num: Num) -> usize {
    match num {
        Num::Uw | Num::W | Num::Hf => 2,
        Num::Ud | Num::D | Num::F => 4,
        _ => panic!("{num:?} is not used"),
    }
}

struct Eu<'a> {
    regs: &'a mut Registers,
    flags: [u16; 4],
    address: [u32; 8],
    accumulator: [i64; 8],
    /// Where each lane goes on.
    lane: [usize; 16],
    reads: Cell<Places>,
    writes: Places,
}

impl Eu<'_> {
    fn reads(&self, from: usize, count: usize) {
        let mut p = self.reads.get();
        p.add(from, count);
        self.reads.set(p);
    }

    fn raw(&self, o: &Operand, n: usize) -> u64 {
        let Operand::Reg { file, reg, sub, num, region, .. } = *o else {
            let Operand::Imm { bits, .. } = *o else { unreachable!() };
            return bits;
        };
        let (v, w, h) = (usize::from(region.v), usize::from(region.w), usize::from(region.h));
        let element = usize::from(sub) + n / w * v + n % w * h;
        match file {
            File::Grf => {
                let at = usize::from(reg) * 32 + element * size(num);
                self.reads(at / 32, 1);
                (0..size(num)).fold(0, |x, k| x | u64::from(self.regs[(at + k) / 32][(at + k) % 32]) << (8 * k))
            }
            File::Flag => {
                self.reads(FLAGS + usize::from(reg) * 2 + element, 1);
                self.flags[usize::from(reg) * 2 + element].into()
            }
            _ => panic!("a source in {file:?}"),
        }
    }

    fn read(&self, i: &Instr, k: usize, n: usize) -> Number {
        let o = i.src[k].as_ref().expect("a source");
        let raw = self.raw(o, n);
        let x = match o.num() {
            Num::Uw | Num::Ud => I(raw as i64),
            Num::W => I(raw as i16 as i64),
            Num::D => I(raw as i32 as i64),
            Num::F => F(flush(f32::from_bits(raw as u32))),
            Num::Hf => F(half(raw as u16)),
            other => panic!("{other:?}"),
        };
        let Operand::Reg { negate, abs, .. } = *o else { return x };
        let x = match x {
            I(x) if abs => I(x.abs()),
            F(x) if abs => F(x.abs()),
            x => x,
        };
        match x {
            I(x) if negate => I(-x),
            F(x) if negate => F(-x),
            x => x,
        }
    }

    fn write(&mut self, i: &Instr, n: usize, x: Number) {
        let Operand::Reg { file, reg, sub, num, region, .. } = i.dst else { panic!("a destination") };
        if let (File::Accumulator, I(x)) = (file, x) {
            self.accumulator[n] = x;
            self.writes.add(ACCUMULATOR, 1);
            return;
        }
        let bits = match (num, x) {
            (Num::F, F(x)) => flush(x).to_bits(),
            (Num::F, I(x)) => (x as f32).to_bits(),
            (Num::D, F(x)) => x as i32 as u32,
            // The manual says it in two ways.
            (Num::Ud, F(x)) if x <= -1.0 => NONSENSE as u32,
            (Num::Ud, F(x)) => x as u32,
            (Num::D | Num::Ud | Num::Uw | Num::W, I(x)) => x as u32,
            other => panic!("{other:?}"),
        };
        let element = usize::from(sub) + n * usize::from(region.h);
        match file {
            File::Null => {}
            File::Grf => {
                let at = usize::from(reg) * 32 + element * size(num);
                self.writes.add(at / 32, 1);
                for k in 0..size(num) {
                    self.regs[(at + k) / 32][(at + k) % 32] = (bits >> (8 * k)) as u8;
                }
            }
            File::Flag => {
                self.writes.add(FLAGS + usize::from(reg) * 2 + element, 1);
                self.flags[usize::from(reg) * 2 + element] = bits as u16;
            }
            File::Address => {
                self.writes.add(ADDRESS, 1);
                self.address[element] = bits;
            }
            // Sixteen lanes of floats, eight of whole numbers: only cleared.
            File::Accumulator => {
                assert_eq!(bits, 0, "a result in the accumulator");
                self.writes.add(ACCUMULATOR, 1);
                if let Some(a) = self.accumulator.get_mut(element) {
                    *a = 0;
                }
            }
            _ => panic!("a result in {file:?}"),
        }
    }
}

fn holds(what: u8, a: Number, b: Number) -> bool {
    let order = match (a, b) {
        (I(a), I(b)) => Some(a.cmp(&b)),
        (F(a), F(b)) => a.partial_cmp(&b),
        _ => panic!("two kinds"),
    };
    match what {
        test::EQ => order.is_some_and(|o| o.is_eq()),
        test::NE => order.is_none_or(|o| o.is_ne()),
        test::GT => order.is_some_and(|o| o.is_gt()),
        test::GE => order.is_some_and(|o| o.is_ge()),
        test::LT => order.is_some_and(|o| o.is_lt()),
        test::LE => order.is_some_and(|o| o.is_le()),
        _ => panic!("test {what}"),
    }
}

/// The smaller (`lt`) or larger one; a number where the other is none.
fn least(what: u8, a: Number, b: Number) -> Number {
    match (a, b) {
        (F(x), _) if x.is_nan() => b,
        (_, F(y)) if y.is_nan() => a,
        _ if holds(what, a, b) => a,
        _ => b,
    }
}

/// As far from the right number as the manual allows: `ulps` of them, up or
/// down.
fn off(right: f64, ulps: u32) -> f32 {
    let x = right as f32;
    if !x.is_normal() {
        return x;
    }
    let by = f64::from(f32::from_bits((x.abs().to_bits()).wrapping_add(1)) - x.abs()) * f64::from(ulps);
    let far = |up: bool| f32::from_bits(if up { x.to_bits() + ulps } else { x.to_bits() - ulps });
    let up = x.to_bits().wrapping_mul(0x9e37_79b9) >> 31 == 1;
    [far(up), far(!up)].into_iter().find(|&y| y.is_normal() && (f64::from(y) - right).abs() <= by).unwrap_or(x)
}

fn mathematics(f: u8, a: Number, b: Option<Number>) -> Number {
    match (f, b) {
        (math::IQOT | math::IREM, Some(b)) => {
            let (a, b) = (a.int(), b.int());
            if b == 0 || a == i64::from(i32::MIN) && b == -1 {
                return I(NONSENSE);
            }
            I(if f == math::IQOT { a / b } else { a % b })
        }
        _ => {
            let x = f64::from(a.float());
            let side = if x.to_bits().count_ones() % 2 == 0 { 0.9 } else { -0.9 };
            let near = |right: f64, by: f64| {
                let x = (right + side * by) as f32;
                // Rounding must not take it further.
                if (f64::from(x) - right).abs() <= by { x } else { right as f32 }
            };
            F(match f {
                math::INV => off(1.0 / x, 1),
                math::LOG if (0.5..=2.0).contains(&x) => near(x.log2(), 0.5f64.powi(21)),
                math::LOG => near(x.log2(), x.log2().abs() * 0.5f64.powi(21)),
                math::EXP => off(x.exp2(), 3),
                math::SQT => off(x.sqrt(), 1),
                math::RSQT => off(1.0 / x.sqrt(), 3),
                math::SIN => near(x.sin(), 0.0008).clamp(-1.0, 1.0),
                math::COS => near(x.cos(), 0.0008).clamp(-1.0, 1.0),
                _ => panic!("function {f}"),
            })
        }
    }
}

fn compute(e: &Eu, i: &Instr, n: usize) -> Number {
    let a = e.read(i, 0, n);
    let b = || e.read(i, 1, n);
    let c = || e.read(i, 2, n);
    let bits = |x: Number| x.int() as u32;
    let number = |x: u32| I(x.into());
    let round = |f: fn(f32) -> f32| F(f(a.float()));
    match i.op {
        Opcode::Mov => a,
        Opcode::Not => number(!bits(a)),
        Opcode::And => number(bits(a) & bits(b())),
        Opcode::Or => number(bits(a) | bits(b())),
        Opcode::Xor => number(bits(a) ^ bits(b())),
        Opcode::Shl => number(bits(a) << (bits(b()) & 31)),
        Opcode::Shr => number(bits(a) >> (bits(b()) & 31)),
        Opcode::Asr => I(a.int() >> (bits(b()) & 31)),
        Opcode::Bfrev => number(bits(a).reverse_bits()),
        Opcode::Cbit => I(bits(a).count_ones().into()),
        Opcode::Lzd => I(bits(a).leading_zeros().into()),
        Opcode::Fbl => number(if bits(a) == 0 { !0 } else { bits(a).trailing_zeros() }),
        Opcode::Fbh => {
            let x = if a.int() < 0 { !bits(a) } else { bits(a) };
            number(if x == 0 { !0 } else { x.leading_zeros() })
        }
        Opcode::Bfe => {
            let (width, from, x) = (bits(a) & 31, bits(b()) & 31, c().int());
            let signed = i.dst.num() == Num::D;
            let above = 32 - width - from.min(32 - width);
            match (width, signed) {
                (0, _) => I(0),
                (_, true) => I(((x as i32) << above >> if width + from < 32 { 32 - width } else { from }).into()),
                _ => number((x as u32) << above >> if width + from < 32 { 32 - width } else { from }),
            }
        }
        Opcode::Add => match (a, b()) {
            (I(a), I(b)) => I(a + b),
            (a, b) => F(a.float() + b.float()),
        },
        Opcode::Mul => match (a, b()) {
            (I(a), I(b)) => I(a * b),
            (a, b) => F(rounded(f64::from(a.float()) * f64::from(b.float()))),
        },
        Opcode::Mach => {
            let b = b().int();
            e.reads(ACCUMULATOR, 1);
            // The accumulator has the product by the lower half.
            I(((i128::from(e.accumulator[n]) + i128::from(a.int()) * i128::from(b >> 16 << 16)) >> 32) as i64)
        }
        Opcode::Mad => {
            let x = b().float().mul_add(c().float(), a.float());
            F(if x.abs() > f32::MIN_POSITIVE { x } else { rounded(f64::from(b().float()).mul_add(c().float().into(), a.float().into())) })
        }
        Opcode::Rndd => round(f32::floor),
        Opcode::Rndu => round(f32::ceil),
        Opcode::Rndz => round(f32::trunc),
        Opcode::Rnde => round(f32::round_ties_even),
        Opcode::Math => mathematics(i.function, a, i.src[1].is_some().then(b)),
        op => panic!("{op:?} is not used"),
    }
}

/// Runs from the first instruction to the end of the thread.
pub fn execute(code: &[Instr], lanes: u32, regs: &mut Registers, send: Send) {
    watched(code, lanes, regs, send, &mut |_| {});
}

/// The same, telling of each instruction what it did.
pub fn watched(code: &[Instr], lanes: u32, regs: &mut Registers, send: Send, tell: &mut dyn FnMut(Did)) {
    const GONE: usize = usize::MAX;
    let mut e = Eu { regs, flags: [0xa5a5; 4], address: [0xdead_0000; 8], accumulator: [NONSENSE; 8], lane: core::array::from_fn(|n| if lanes >> n & 1 == 1 { 0 } else { GONE }), reads: Cell::default(), writes: Places::default() };
    let mut ip = 0;
    for _ in 0..100_000 {
        let i = &code[ip];
        let count = usize::from(i.lanes);
        let first = usize::from(i.first_lane);
        let here = |e: &Eu, n: usize| e.lane[first + n] == ip;
        let said = |e: &Eu, n: usize| i.predicate.is_none_or(|(f, not, how)| how == 1 && (e.flags[usize::from(f)] >> (first + n) & 1 == 1) != not);
        let enabled: Vec<usize> = (0..count).filter(|&n| (i.no_mask || here(&e, n)) && (i.op == Opcode::Sel || said(&e, n))).collect();
        let far = |k: usize| (ip as i64 + i64::from(i.jump[k]) / 16) as usize;
        let mut next = ip + 1;
        (e.reads, e.writes) = Default::default();
        if let Some((f, ..)) = i.predicate {
            e.reads(FLAGS + usize::from(f), 1);
        }
        match i.op {
            Opcode::If | Opcode::Else | Opcode::Endif | Opcode::While | Opcode::Cont | Opcode::Halt => {
                for n in (0..count).filter(|&n| here(&e, n)).collect::<Vec<_>>() {
                    let on = enabled.contains(&n);
                    e.lane[n] = match (i.op, on) {
                        (Opcode::If, false) | (Opcode::Else, true) | (Opcode::While, true) => far(0),
                        (Opcode::Cont | Opcode::Halt, true) => far(1),
                        _ => ip + 1,
                    };
                }
                let jump = if i.op == Opcode::While { !enabled.is_empty() } else { !e.lane.contains(&(ip + 1)) };
                if jump {
                    next = far(0);
                    assert!(!e.lane.iter().any(|&l| l > ip && l < next), "{ip} jumps over lanes that wait");
                }
            }
            Opcode::Sync => {}
            Opcode::Send => {
                let m = i.message.as_ref().expect("a message");
                let value = |d: Desc| match d {
                    Desc::Imm(bits) => bits,
                    Desc::Address(n) => e.address[usize::from(n)],
                };
                let both = [value(m.descriptor), value(m.extended)];
                if matches!(m.descriptor, Desc::Address(_)) || matches!(m.extended, Desc::Address(_)) {
                    e.reads(ADDRESS, 1);
                }
                // Whole registers, as many as the descriptors say.
                let lengths = [both[0] >> 25 & 15, both[1] >> 6 & 31];
                for (o, count) in i.src.iter().flatten().zip(lengths) {
                    if let Operand::Reg { file: File::Grf, reg, .. } = *o {
                        e.reads(reg.into(), count as usize);
                    }
                }
                if let Operand::Reg { file: File::Grf, reg, .. } = i.dst {
                    e.writes.add(reg.into(), (both[0] >> 20 & 31) as usize);
                }
                let mask = enabled.iter().fold(0, |m, n| m | 1 << (first + n));
                send(i, both, e.regs, mask);
                if m.end {
                    tell(Did { at: ip, reads: e.reads.get(), writes: e.writes });
                    return;
                }
            }
            _ => {
                // All are read before one is written.
                let results: Vec<(usize, Number)> = enabled
                    .iter()
                    .map(|&n| {
                        let x = match (i.op, i.condition) {
                            (Opcode::Sel, None) => e.read(i, usize::from(!said(&e, n)), n),
                            (Opcode::Sel, Some((what, _))) => least(what, e.read(i, 0, n), e.read(i, 1, n)),
                            (Opcode::Cmp, Some((what, _))) => I(if holds(what, e.read(i, 0, n), e.read(i, 1, n)) { 0xffff_ffff } else { 0 }),
                            _ => compute(&e, i, n),
                        };
                        (n, x)
                    })
                    .collect();
                for (n, x) in results {
                    if let (Opcode::Cmp, Some((_, f)), I(x)) = (i.op, i.condition, x) {
                        let flag = &mut e.flags[usize::from(f)];
                        e.writes.add(FLAGS + usize::from(f), 1);
                        *flag = *flag & !(1 << (first + n)) | u16::from(x != 0) << (first + n);
                        if let Operand::Reg { num: Num::F, .. } = i.dst {
                            e.write(i, n, F(f32::from_bits(x as u32)));
                            continue;
                        }
                    }
                    e.write(i, n, x);
                }
            }
        }
        if !matches!(i.op, Opcode::If | Opcode::Else | Opcode::Endif | Opcode::While | Opcode::Cont | Opcode::Halt) {
            e.lane.iter_mut().filter(|l| **l == ip).for_each(|l| *l = ip + 1);
        }
        tell(Did { at: ip, reads: e.reads.get(), writes: e.writes });
        ip = next;
    }
    panic!("it does not end");
}
