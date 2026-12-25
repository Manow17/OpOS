//! Textures: samples, texels, sizes.

use super::value::{Four, Raw, Source, truth};
use super::{Body, Result};
use crate::Opcode::{self, *};
use crate::token::{Dimension, File, Inst, Operand};
use opos_gputypes::front::Refused::Broken;
use opos_shader::{Bin, Bound, Builder, Cmp, Conv, Lod, Op, Tri, Type, Un, Value};

/// What a status register holds: all of it is mapped, always.
const MAPPED: u32 = u32::MAX;

/// Where the samples of 1, 2, 4, 8 and 16 lie in a pixel, as Direct3D's
/// standard patterns say: eight a word, first x then y in sixteenths, each
/// four bits with a sign. The word of sample k of n is `n + k >> 3`, but for few.
const STANDARD: [(u32, [[i8; 2]; 8]); 6] = [
    (1, [[0, 0]; 8]),
    (2, [[4, 4], [-4, -4], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0]]),
    (4, [[-2, -6], [6, -2], [-6, 2], [2, 6], [0, 0], [0, 0], [0, 0], [0, 0]]),
    (8, [[1, -3], [-1, 3], [5, 1], [-3, -5], [-5, 5], [-7, -1], [3, 7], [7, -7]]),
    (16, [[1, 1], [-1, -3], [-3, 2], [4, -1], [-5, -2], [2, 5], [5, 3], [3, -5]]),
    (24, [[-2, 6], [0, -7], [-4, -6], [-6, 4], [-8, 0], [7, -4], [6, 7], [-7, -8]]),
];

/// How an instruction of the family `sample` picks its mip.
#[derive(Clone, Copy, PartialEq)]
enum Mip {
    Auto,
    Bias,
    Exact,
    Zero,
    Gradient,
}

/// Mip, whether it compares, whether it says what is mapped, and whether its
/// last operand is the least mip.
fn sampling(op: Opcode) -> Option<(Mip, bool, bool, bool)> {
    Some(match op {
        Sample => (Mip::Auto, false, false, false),
        SampleB => (Mip::Bias, false, false, false),
        SampleL => (Mip::Exact, false, false, false),
        SampleD => (Mip::Gradient, false, false, false),
        SampleC => (Mip::Auto, true, false, false),
        SampleCLz => (Mip::Zero, true, false, false),
        SampleLS => (Mip::Exact, false, true, false),
        SampleCLzS => (Mip::Zero, true, true, false),
        SampleClS => (Mip::Auto, false, true, true),
        SampleBClS => (Mip::Bias, false, true, true),
        SampleDClS => (Mip::Gradient, false, true, true),
        SampleCClS => (Mip::Auto, true, true, true),
        _ => return None,
    })
}

/// Whether it compares, takes an offset from a register, and gives a status.
fn gathering(op: Opcode) -> Option<(bool, bool, bool)> {
    Some(match op {
        Gather4 => (false, false, false),
        Gather4C => (true, false, false),
        Gather4Po => (false, true, false),
        Gather4PoC => (true, true, false),
        Gather4S => (false, false, true),
        Gather4CS => (true, false, true),
        Gather4PoS => (false, true, true),
        Gather4PoCS => (true, true, true),
        _ => return None,
    })
}

/// How many of a texture's coordinates count, the layer too.
fn mask(d: Dimension) -> u8 {
    (1 << (d.coordinates() + usize::from(d.layered()))) - 1
}

/// Coordinates as the form has them: x, y, z, layer.
fn place<T: Copy>(d: Dimension, zero: T, mut at: impl FnMut(usize) -> T) -> [T; 4] {
    let n = d.coordinates();
    core::array::from_fn(|k| match k {
        3 if d.layered() => at(n),
        0..=2 if k < n => at(k),
        _ => zero,
    })
}

impl Body<'_> {
    /// The status an instruction with `_s` gives as its second result.
    pub fn mapped(&mut self, b: &mut Builder, i: &Inst, status: bool) -> Result<()> {
        if status { self.write(b, &i.operands[1], [Some(Raw::Word(MAPPED)); 4]) } else { Ok(()) }
    }

    /// Writes a texel, in the order the resource's swizzle asks for.
    fn texel_out(&mut self, b: &mut Builder, i: &Inst, from: &Operand, got: [Raw; 4], status: bool) -> Result<()> {
        let all: Four = core::array::from_fn(|c| Some(got[from.component(c)]));
        self.finish(b, i, &i.operands[0], all)?;
        self.mapped(b, i, status)
    }

    fn texture_of(&mut self, b: &mut Builder, o: &Operand) -> Result<(Bound, Dimension)> {
        let (view, seen) = self.view(b, o)?;
        if matches!(seen.dimension, Dimension::Raw | Dimension::Structured | Dimension::Unknown) {
            return Err(Broken("a buffer where a texture belongs"));
        }
        Ok((view, seen.dimension))
    }

    fn sampler_of(&mut self, b: &mut Builder, o: &Operand) -> Result<Bound> {
        if o.file != File::Sampler {
            return Err(Broken("an operand that is no sampler"));
        }
        Ok(self.view(b, o)?.0)
    }

    fn coordinates(&mut self, b: &mut Builder, o: &Operand, d: Dimension) -> Result<[Value; 4]> {
        let at = self.source(b, o, mask(d))?;
        let zero = b.f32(0.0);
        Ok(place(d, zero, |c| at.float(b, c)))
    }

    /// Whole coordinates, moved by the instruction's own offset.
    pub fn texel(&mut self, b: &mut Builder, o: &Operand, d: Dimension, offset: Option<[i8; 3]>) -> Result<[Value; 4]> {
        let at = self.source(b, o, mask(d))?;
        let zero = b.i32(0);
        Ok(place(d, zero, |c| {
            let v = at.int(b, c);
            match offset.and_then(|o| o.get(c).copied()).filter(|&by| by != 0 && c < d.coordinates()) {
                Some(by) => {
                    let by = b.i32(by.into());
                    b.bin(Bin::Add, v, by)
                }
                None => v,
            }
        }))
    }

    fn sample(&mut self, b: &mut Builder, i: &Inst, (mip, compares, status, least): (Mip, bool, bool, bool)) -> Result<()> {
        let mut rest = i.operands[1 + usize::from(status)..].iter();
        let mut next = || rest.next().ok_or(Broken("an operand is missing"));
        let (at, from, sampler) = (next()?, next()?, next()?);
        let (view, d) = self.texture_of(b, from)?;
        let sampler = self.sampler_of(b, sampler)?;
        let at = self.coordinates(b, at, d)?;
        let mut one = |t: &mut Self, b: &mut Builder| -> Result<(Value, Option<u32>)> {
            let s = t.source(b, next()?, 1)?;
            Ok((s.float(b, 0), s.known(0)))
        };
        let compare = if compares { Some(one(self, b)?.0) } else { None };
        let lod = match mip {
            Mip::Auto => Lod::Auto,
            Mip::Bias => Lod::Bias(one(self, b)?.0),
            Mip::Exact => Lod::Exact(one(self, b)?.0),
            Mip::Zero => Lod::Exact(b.f32(0.0)),
            Mip::Gradient => {
                let used = (1 << d.coordinates()) - 1;
                let zero = b.f32(0.0);
                let slope = |s: Source, b: &mut Builder| -> [Value; 3] { core::array::from_fn(|k| if k < d.coordinates() { s.float(b, k) } else { zero }) };
                let (x, y) = (next()?, next()?);
                let (x, y) = (self.source(b, x, used)?, self.source(b, y, used)?);
                Lod::Gradient(slope(x, b), slope(y, b))
            }
        };
        // No mip lies below 0: nothing to hold back.
        let least = if least {
            let s = self.source(b, next()?, 1)?;
            if s.known(0) == Some(0) { None } else { Some(s.float(b, 0)) }
        } else {
            None
        };
        let got = b.op(4, Op::Sample { view, sampler, at, lod, least, offset: i.offset.unwrap_or_default(), compare });
        self.texel_out(b, i, from, got.map(Raw::Float), status)
    }

    fn gather(&mut self, b: &mut Builder, i: &Inst, (compares, moved, status): (bool, bool, bool)) -> Result<()> {
        let mut rest = i.operands[1 + usize::from(status)..].iter();
        let mut next = || rest.next().ok_or(Broken("an operand is missing"));
        let at = next()?;
        let by = if moved { Some(next()?) } else { None };
        let (from, sampler) = (next()?, next()?);
        let channel = sampler.component(0) as u8;
        let (view, d) = self.texture_of(b, from)?;
        let sampler = self.sampler_of(b, sampler)?;
        let mut at = self.coordinates(b, at, d)?;
        let mut offset = i.offset.unwrap_or_default();
        if let Some(by) = by {
            let by = self.source(b, by, 3)?;
            // Six bits of it count, one the sign.
            if let (Some(x), Some(y)) = (by.known(0), by.known(1)) {
                offset = [x, y, 0].map(|v| ((v as i32) << 26 >> 26) as i8);
            } else {
                let lod = b.i32(0);
                let size = b.op_as(Type::I32, 4, Op::Size { view, lod });
                for c in 0..2 {
                    let (v, first, width) = (by.int(b, c), b.i32(0), b.i32(6));
                    let v = b.tri(Tri::Bits, v, first, width);
                    let (v, size) = (b.convert(Conv::IntToFloat, Type::F32, v), b.convert(Conv::UintToFloat, Type::F32, size[c]));
                    let far = b.bin(Bin::Div, v, size);
                    at[c] = b.bin(Bin::Add, at[c], far);
                }
            }
        }
        let compare = if compares { Some(self.source(b, next()?, 1)?.float(b, 0)) } else { None };
        let got = b.op_as(Type::I32, 4, Op::Gather { view, sampler, at, channel, offset, compare });
        self.texel_out(b, i, from, got.map(Raw::Int), status)
    }

    /// `ld` and its like: `at`, the resource, the sample.
    fn fetch(&mut self, b: &mut Builder, i: &Inst, status: bool) -> Result<()> {
        let first = 1 + usize::from(status);
        let (at, from) = (&i.operands[first], &i.operands[first + 1]);
        let (view, d) = self.texture_of(b, from)?;
        let place = self.texel(b, at, d, i.offset)?;
        let zero = b.i32(0);
        let many = matches!(d, Dimension::Texture2DMs | Dimension::Texture2DMsArray);
        let has_mips = from.file == File::Resource && !many && d != Dimension::Buffer;
        let lod = if has_mips { self.source(b, at, 8)?.int(b, 3) } else { zero };
        let sample = match i.operands.get(first + 2) {
            Some(o) if many => self.source(b, o, 1)?.int(b, 0),
            _ => zero,
        };
        let got = b.op_as(Type::I32, 4, Op::Fetch { view, at: place, lod, sample });
        self.texel_out(b, i, from, got.map(Raw::Int), status)
    }

    fn size(&mut self, b: &mut Builder, i: &Inst) -> Result<()> {
        let from = &i.operands[2];
        let (view, d) = self.texture_of(b, from)?;
        let lod = self.source(b, &i.operands[1], 1)?.int(b, 0);
        let got = b.op(4, Op::Size { view, lod });
        let n = d.coordinates().min(if matches!(d, Dimension::Cube | Dimension::CubeArray) { 2 } else { 3 });
        let zero = b.i32(0);
        let all: [Raw; 4] = core::array::from_fn(|k| {
            let (v, layers) = match k {
                3 => (got[3], true),
                _ if k < n => (got[k], false),
                _ if k == n && d.layered() => (got[2], true),
                _ => (zero, true),
            };
            match i.returns_as() {
                2 => Raw::Int(v),
                form => {
                    let v = b.convert(Conv::UintToFloat, Type::F32, v);
                    // Of sizes only, not of layers and mips.
                    Raw::Float(if form == 1 && !layers { b.un(Un::Rcp, v) } else { v })
                }
            }
        });
        self.texel_out(b, i, from, all, false)
    }

    /// How many samples a texture or the target has.
    fn samples(&mut self, b: &mut Builder, o: &Operand) -> Result<Value> {
        let view = if o.file == File::Rasterizer { None } else { Some(self.texture_of(b, o)?.0) };
        Ok(b.one(Op::Samples { view }))
    }

    fn sample_place(&mut self, b: &mut Builder, i: &Inst) -> Result<()> {
        let from = &i.operands[1];
        let count = self.samples(b, from)?;
        let index = self.source(b, &i.operands[2], 1)?.int(b, 0);
        // The pattern of n samples has the number n; the second half of 16 has 24.
        let (eight, zero) = (b.i32(8), b.i32(0));
        let half = b.bin(Bin::And, index, eight);
        let number = b.bin(Bin::Add, count, half);
        let mut words = [zero; 2];
        for (n, places) in STANDARD {
            let n = b.i32(n as i32);
            let here = b.cmp(Cmp::Eq, number, n);
            for (axis, word) in words.iter_mut().enumerate() {
                let packed = places.iter().rev().fold(0, |w, p| w << 4 | (p[axis] & 15) as u32);
                let packed = b.i32(packed as i32);
                *word = b.select(here, packed, *word);
            }
        }
        let inside = b.cmp(Cmp::LtU, index, count);
        let (seven, four) = (b.i32(7), b.i32(4));
        let low = b.bin(Bin::And, index, seven);
        let first = b.bin(Bin::Mul, low, four);
        let [x, y] = words.map(|w| {
            let v = b.tri(Tri::Bits, w, first, four);
            let v = b.select(inside, v, zero);
            let (v, sixteenth) = (b.convert(Conv::IntToFloat, Type::F32, v), b.f32(1.0 / 16.0));
            Raw::Float(b.bin(Bin::Mul, v, sixteenth))
        });
        self.texel_out(b, i, from, [x, y, Raw::Word(0), Raw::Word(0)], false)
    }

    /// Whether the instruction was one of these.
    pub fn texture(&mut self, b: &mut Builder, i: &Inst) -> Result<bool> {
        if let Some(how) = sampling(i.op) {
            self.sample(b, i, how)?;
            return Ok(true);
        }
        if let Some(how) = gathering(i.op) {
            self.gather(b, i, how)?;
            return Ok(true);
        }
        match i.op {
            Ld | LdMs | LdUavTyped => self.fetch(b, i, false)?,
            LdS | LdMsS | LdUavTypedS => self.fetch(b, i, true)?,
            StoreUavTyped => {
                let (view, d) = self.texture_of(b, &i.operands[0])?;
                let at = self.texel(b, &i.operands[1], d, None)?;
                let s = self.source(b, &i.operands[2], 15)?;
                let values = core::array::from_fn(|c| s.moved(b, c).int(b));
                b.op(0, Op::Write { view, at, values });
            }
            ResInfo => self.size(b, i)?,
            SampleInfo => {
                let from = &i.operands[1];
                let n = self.samples(b, from)?;
                let n = if i.returns_as() == 1 { Raw::Int(n) } else { Raw::Float(b.convert(Conv::UintToFloat, Type::F32, n)) };
                self.texel_out(b, i, from, [n, Raw::Word(0), Raw::Word(0), Raw::Word(0)], false)?;
            }
            SamplePos => self.sample_place(b, i)?,
            Lod => {
                let from = &i.operands[2];
                let (view, d) = self.texture_of(b, from)?;
                let sampler = self.sampler_of(b, &i.operands[3])?;
                let at = self.coordinates(b, &i.operands[1], if d.layered() { flat(d) } else { d })?;
                let got = b.op(2, Op::LodOf { view, sampler, at, slopes: None });
                self.texel_out(b, i, from, [Raw::Float(got[0]), Raw::Float(got[1]), Raw::Word(0), Raw::Word(0)], false)?;
            }
            CheckAccessFullyMapped => self.each(b, i, |b, s, c| {
                let (v, zero) = (s[0].int(b, c), b.i32(0));
                let on = b.cmp(Cmp::Ne, v, zero);
                Raw::Int(truth(b, on))
            })?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Without layers: they have no say in the mip.
fn flat(d: Dimension) -> Dimension {
    match d {
        Dimension::Texture1DArray => Dimension::Texture1D,
        Dimension::Texture2DArray => Dimension::Texture2D,
        Dimension::CubeArray => Dimension::Cube,
        d => d,
    }
}
