//! Arithmetic, comparisons, conversions, moves.

use super::value::{Raw, Source, components, split, truth};
use super::{Body, Result};
use crate::Opcode::{self, *};
use crate::token::{Inst, Operand};
use alloc::vec::Vec;
use opos_shader::{Bin, Builder, Cmp, Conv, Op, Tri, Type, Un, Value};

fn unary(op: Opcode) -> Option<(Type, Un)> {
    use Type::{F32, I32};
    Some(match op {
        DerivRtx | DerivRty => return None,
        Exp => (F32, Un::Exp2),
        Log => (F32, Un::Log2),
        Sqrt => (F32, Un::Sqrt),
        Rsq => (F32, Un::Rsqrt),
        Rcp => (F32, Un::Rcp),
        Frc => (F32, Un::Fract),
        RoundNe => (F32, Un::RoundEven),
        RoundNi => (F32, Un::Floor),
        RoundPi => (F32, Un::Ceil),
        RoundZ => (F32, Un::Trunc),
        INeg => (I32, Un::Neg),
        Not => (I32, Un::Not),
        CountBits => (I32, Un::CountBits),
        FirstBitHi => (I32, Un::FirstHigh),
        FirstBitLo => (I32, Un::FirstLow),
        FirstBitShi => (I32, Un::FirstHighSigned),
        BfRev => (I32, Un::ReverseBits),
        _ => return None,
    })
}

fn binary(op: Opcode) -> Option<(Type, Bin)> {
    use Type::{F32, I32};
    Some(match op {
        Add => (F32, Bin::Add),
        Mul => (F32, Bin::Mul),
        Div => (F32, Bin::Div),
        Min => (F32, Bin::Min),
        Max => (F32, Bin::Max),
        IAdd => (I32, Bin::Add),
        IMin => (I32, Bin::Min),
        IMax => (I32, Bin::Max),
        UMin => (I32, Bin::MinU),
        UMax => (I32, Bin::MaxU),
        And => (I32, Bin::And),
        Or => (I32, Bin::Or),
        Xor => (I32, Bin::Xor),
        IShl => (I32, Bin::Shl),
        IShr => (I32, Bin::Shr),
        UShr => (I32, Bin::ShrU),
        _ => return None,
    })
}

/// A comparison, and whether its sides change places.
fn compare(op: Opcode) -> Option<(Type, Cmp, bool)> {
    use Type::{F32, F64, I32};
    Some(match op {
        Eq => (F32, Cmp::Eq, false),
        Ne => (F32, Cmp::Ne, false),
        Lt => (F32, Cmp::Lt, false),
        Ge => (F32, Cmp::Le, true),
        IEq => (I32, Cmp::Eq, false),
        INe => (I32, Cmp::Ne, false),
        ILt => (I32, Cmp::Lt, false),
        IGe => (I32, Cmp::Le, true),
        ULt => (I32, Cmp::LtU, false),
        UGe => (I32, Cmp::LeU, true),
        DEq => (F64, Cmp::Eq, false),
        DNe => (F64, Cmp::Ne, false),
        DLt => (F64, Cmp::Lt, false),
        DGe => (F64, Cmp::Le, true),
        _ => return None,
    })
}

fn conversion(op: Opcode) -> Option<(Conv, Type)> {
    use Type::{F32, I32};
    Some(match op {
        FtoI => (Conv::FloatToInt, I32),
        FtoU => (Conv::FloatToUint, I32),
        ItoF => (Conv::IntToFloat, F32),
        UtoF => (Conv::UintToFloat, F32),
        F32toF16 => (Conv::FloatToHalf, I32),
        F16toF32 => (Conv::HalfToFloat, F32),
        _ => return None,
    })
}

/// A result by its type.
pub fn raw(t: Type, v: Value) -> Raw {
    if t == Type::F32 { Raw::Float(v) } else { Raw::Int(v) }
}

fn take(b: &mut Builder, t: Type, s: &Source, c: usize) -> Value {
    if t == Type::F32 { s.float(b, c) } else { s.int(b, c) }
}

impl Body<'_> {
    /// `mad`: one rounding or two, as every shader of this GPU has it.
    fn mad(&self) -> Tri {
        if self.places.fused { Tri::Fma } else { Tri::Mad }
    }

    /// Whether the instruction was one of these.
    pub fn arith(&mut self, b: &mut Builder, i: &Inst) -> Result<bool> {
        if let Some((t, op)) = unary(i.op) {
            self.each(b, i, |b, s, c| {
                let v = take(b, t, &s[0], c);
                raw(t, b.un(op, v))
            })?;
        } else if let Some((t, op)) = binary(i.op) {
            self.each(b, i, |b, s, c| {
                let (x, y) = (take(b, t, &s[0], c), take(b, t, &s[1], c));
                raw(t, b.bin(op, x, y))
            })?;
        } else if let Some((t, op, swap)) = compare(i.op).filter(|c| c.0 != Type::F64) {
            self.each(b, i, |b, s, c| {
                let (x, y) = (take(b, t, &s[0], c), take(b, t, &s[1], c));
                let on = if swap { b.cmp(op, y, x) } else { b.cmp(op, x, y) };
                Raw::Int(truth(b, on))
            })?;
        } else if let Some((op, to)) = conversion(i.op) {
            let from = if matches!(op, Conv::FloatToInt | Conv::FloatToUint | Conv::FloatToHalf) { Type::F32 } else { Type::I32 };
            self.each(b, i, |b, s, c| {
                let mut v = take(b, from, &s[0], c);
                if op == Conv::HalfToFloat {
                    let low = b.i32(0xffff);
                    v = b.bin(Bin::And, v, low);
                }
                raw(to, b.convert(op, to, v))
            })?;
        } else {
            return self.other(b, i);
        }
        Ok(true)
    }

    fn other(&mut self, b: &mut Builder, i: &Inst) -> Result<bool> {
        match i.op {
            Mov => self.each(b, i, |b, s, c| s[0].moved(b, c))?,
            MovC => self.each(b, i, |b, s, c| {
                let on = nonzero(b, &s[0], c);
                let (x, y) = (s[1].moved(b, c), s[2].moved(b, c));
                choose(b, on, x, y)
            })?,
            Mad => {
                let op = self.mad();
                self.each(b, i, |b, s, c| {
                    let [x, y, z] = [0, 1, 2].map(|k| s[k].float(b, c));
                    Raw::Float(b.tri(op, x, y, z))
                })?;
            }
            IMad | UMad => self.each(b, i, |b, s, c| {
                let [x, y, z] = [0, 1, 2].map(|k| s[k].int(b, c));
                Raw::Int(b.tri(Tri::Mad, x, y, z))
            })?,
            Dp2 | Dp3 | Dp4 => {
                let count = i.op as usize - Dp2 as usize + 2;
                let of = (1 << count) - 1;
                let (x, y) = (self.source(b, &i.operands[1], of)?, self.source(b, &i.operands[2], of)?);
                let mut sum = None;
                for c in 0..count {
                    let (x, y) = (x.float(b, c), y.float(b, c));
                    let product = b.bin(Bin::Mul, x, y);
                    sum = Some(sum.map_or(product, |s| b.bin(Bin::Add, s, product)));
                }
                self.finish(b, i, &i.operands[0], [sum.map(Raw::Float); 4])?;
            }
            Ubfe | Ibfe => {
                let op = if i.op == Ubfe { Tri::BitsU } else { Tri::Bits };
                self.each(b, i, |b, s, c| {
                    let [width, first, v] = [0, 1, 2].map(|k| s[k].int(b, c));
                    Raw::Int(b.tri(op, v, first, width))
                })?;
            }
            Bfi => self.each(b, i, |b, s, c| {
                let [width, first, new, old] = [0, 1, 2, 3].map(|k| s[k].int(b, c));
                let one = b.i32(1);
                let bit = b.bin(Bin::Shl, one, width);
                let low = b.bin(Bin::Sub, bit, one);
                let mask = b.bin(Bin::Shl, low, first);
                let new = b.bin(Bin::Shl, new, first);
                let new = b.bin(Bin::And, new, mask);
                let rest = b.un(Un::Not, mask);
                let old = b.bin(Bin::And, old, rest);
                Raw::Int(b.bin(Bin::Or, new, old))
            })?,
            Msad => self.each(b, i, |b, s, c| {
                let [wanted, seen, mut sum] = [0, 1, 2].map(|k| s[k].int(b, c));
                let (eight, zero) = (b.i32(8), b.i32(0));
                for k in 0..4 {
                    let first = b.i32(8 * k);
                    let (w, v) = (b.tri(Tri::BitsU, wanted, first, eight), b.tri(Tri::BitsU, seen, first, eight));
                    let far = b.bin(Bin::Sub, w, v);
                    let far = b.un(Un::Abs, far);
                    let masked = b.cmp(Cmp::Eq, w, zero);
                    let far = b.select(masked, zero, far);
                    sum = b.bin(Bin::Add, sum, far);
                }
                Raw::Int(sum)
            })?,
            SinCos => self.two(b, i, |b, s, c| {
                let v = s[0].float(b, c);
                [b.un(Un::Sin, v), b.un(Un::Cos, v)].map(Raw::Float)
            })?,
            IMul | UMul => {
                let high = if i.op == IMul { Bin::MulHigh } else { Bin::MulHighU };
                self.two(b, i, |b, s, c| {
                    let (x, y) = (s[0].int(b, c), s[1].int(b, c));
                    [b.bin(high, x, y), b.bin(Bin::Mul, x, y)].map(Raw::Int)
                })?;
            }
            UDiv => self.two(b, i, |b, s, c| {
                let (x, y) = (s[0].int(b, c), s[1].int(b, c));
                [b.bin(Bin::DivU, x, y), b.bin(Bin::RemU, x, y)].map(Raw::Int)
            })?,
            UAddC => self.two(b, i, |b, s, c| {
                let (x, y) = (s[0].int(b, c), s[1].int(b, c));
                let sum = b.bin(Bin::Add, x, y);
                let carry = b.cmp(Cmp::LtU, sum, x);
                [sum, bit(b, carry)].map(Raw::Int)
            })?,
            USubB => self.two(b, i, |b, s, c| {
                let (x, y) = (s[0].int(b, c), s[1].int(b, c));
                let borrow = b.cmp(Cmp::LtU, x, y);
                [b.bin(Bin::Sub, x, y), bit(b, borrow)].map(Raw::Int)
            })?,
            SwapC => self.two(b, i, |b, s, c| {
                let on = nonzero(b, &s[0], c);
                let (x, y) = (s[1].moved(b, c), s[2].moved(b, c));
                [choose(b, on, y, x), choose(b, on, x, y)]
            })?,
            DerivRtx | DerivRty | DerivRtxCoarse | DerivRtxFine | DerivRtyCoarse | DerivRtyFine => {
                let (y, fine) = (matches!(i.op, DerivRty | DerivRtyCoarse | DerivRtyFine), matches!(i.op, DerivRtxFine | DerivRtyFine));
                self.each(b, i, |b, s, c| {
                    let value = s[0].float(b, c);
                    Raw::Float(b.one(Op::Slope { y, fine, value }))
                })?;
            }
            _ => return self.double(b, i),
        }
        Ok(true)
    }

    /// Instructions with two results: each component of both, then written.
    fn two(&mut self, b: &mut Builder, i: &Inst, f: impl Fn(&mut Builder, &[Source], usize) -> [Raw; 2]) -> Result<()> {
        let (first, second) = (&i.operands[0], &i.operands[1]);
        let mask = first.mask() | second.mask();
        let mut from = Vec::with_capacity(i.operands.len());
        for o in &i.operands[2..] {
            from.push(self.argument(b, i, o, mask)?);
        }
        let mut out = [[None; 4]; 2];
        for c in components(mask) {
            let [x, y] = f(b, &from, c);
            (out[0][c], out[1][c]) = (Some(x), Some(y));
        }
        self.finish(b, i, first, out[0])?;
        self.finish(b, i, second, out[1])
    }

    fn doubles(&mut self, b: &mut Builder, operands: &[Operand]) -> Result<Vec<Source>> {
        operands.iter().map(|o| self.source(b, o, 15)).collect()
    }

    /// Doubles lie in pairs of components, x and y or z and w. The second comes of
    /// the second pair, or of component y where the source is narrow; results of
    /// 32 bits take the pairs in the order of their components.
    fn double(&mut self, b: &mut Builder, i: &Inst) -> Result<bool> {
        let to = i.operands.first();
        let wide = |mask: u8| (0..2).filter(move |pair| mask >> (2 * pair) & 3 != 0);
        let to_mask = to.map_or(0, Operand::mask);
        let mut out = [None; 4];
        match i.op {
            DAdd | DMax | DMin | DMul | DDiv | DFma | DRcp | DMov | DMovC => {
                let first = usize::from(i.op == DMovC);
                let on = if first == 1 { Some(self.source(b, &i.operands[1], 15)?) } else { None };
                let s = self.doubles(b, &i.operands[1 + first..])?;
                for pair in wide(to_mask) {
                    let mut x = |k: usize| s[k].double(b, pair);
                    let v = match i.op {
                        DAdd | DMax | DMin | DMul | DDiv => {
                            let (x, y) = (x(0), x(1));
                            let op = match i.op {
                                DAdd => Bin::Add,
                                DMax => Bin::Max,
                                DMin => Bin::Min,
                                DMul => Bin::Mul,
                                _ => Bin::Div,
                            };
                            b.bin(op, x, y)
                        }
                        DFma => {
                            let (x, y, z) = (x(0), x(1), x(2));
                            b.tri(Tri::Fma, x, y, z)
                        }
                        DRcp => {
                            let x = x(0);
                            b.un(Un::Rcp, x)
                        }
                        DMov => x(0),
                        _ => {
                            let (x, y) = (x(0), x(1));
                            let on = on.as_ref().map(|on| nonzero(b, on, pair));
                            on.map_or(x, |on| b.select(on, x, y))
                        }
                    };
                    let v = if i.saturate() { within(b, v) } else { v };
                    let [low, high] = split(b, v);
                    (out[2 * pair], out[2 * pair + 1]) = (Some(low), Some(high));
                }
            }
            DEq | DGe | DLt | DNe | DtoF | DtoI | DtoU => {
                let s = self.doubles(b, &i.operands[1..])?;
                for (pair, c) in components(to_mask).take(2).enumerate() {
                    let x = s[0].double(b, pair);
                    out[c] = Some(match compare(i.op) {
                        Some((_, op, swap)) => {
                            let y = s[1].double(b, pair);
                            let on = if swap { b.cmp(op, y, x) } else { b.cmp(op, x, y) };
                            Raw::Int(truth(b, on))
                        }
                        None => match i.op {
                            DtoF => {
                                let v = b.convert(Conv::Narrow, Type::F32, x);
                                Raw::Float(if i.saturate() { b.un(Un::Saturate, v) } else { v })
                            }
                            DtoI => Raw::Int(b.convert(Conv::FloatToInt, Type::I32, x)),
                            _ => Raw::Int(b.convert(Conv::FloatToUint, Type::I32, x)),
                        },
                    });
                }
            }
            FtoD | ItoD | UtoD => {
                let s = self.source(b, &i.operands[1], 15)?;
                for pair in wide(to_mask) {
                    let v = match i.op {
                        FtoD => {
                            let v = s.float(b, pair);
                            b.convert(Conv::Widen, Type::F64, v)
                        }
                        ItoD => {
                            let v = s.int(b, pair);
                            b.convert(Conv::IntToFloat, Type::F64, v)
                        }
                        _ => {
                            let v = s.int(b, pair);
                            b.convert(Conv::UintToFloat, Type::F64, v)
                        }
                    };
                    let v = if i.saturate() { within(b, v) } else { v };
                    let [low, high] = split(b, v);
                    (out[2 * pair], out[2 * pair + 1]) = (Some(low), Some(high));
                }
            }
            _ => return Ok(false),
        }
        self.write(b, &i.operands[0], out)?;
        Ok(true)
    }
}

/// A double cut to 0 to 1; what is no number becomes 0.
fn within(b: &mut Builder, v: Value) -> Value {
    let (zero, one) = (b.one(Op::Const(Type::F64, 0)), b.one(Op::Const(Type::F64, 1f64.to_bits())));
    let v = b.bin(Bin::Max, v, zero);
    b.bin(Bin::Min, v, one)
}

fn nonzero(b: &mut Builder, s: &Source, c: usize) -> Value {
    let (v, zero) = (s.int(b, c), b.i32(0));
    b.cmp(Cmp::Ne, v, zero)
}

fn choose(b: &mut Builder, on: Value, x: Raw, y: Raw) -> Raw {
    let (x, y) = (x.int(b), y.int(b));
    Raw::Int(b.select(on, x, y))
}

/// 1 where it holds.
fn bit(b: &mut Builder, on: Value) -> Value {
    let (one, zero) = (b.i32(1), b.i32(0));
    b.select(on, one, zero)
}
