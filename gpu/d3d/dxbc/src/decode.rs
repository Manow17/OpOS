//! Words to a [`Code`]. Every number is checked; a program takes at most a
//! fixed multiple of its words' memory.

use crate::token::*;
use crate::Opcode;
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

/// The registers of a constant buffer that a shader carries itself, at most.
const CONSTANTS: usize = 4096;
/// Operands within the index of another, at most.
const NESTED: u32 = 3;

/// The word at `at` is wrong, and why.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Error {
    pub at: u32,
    pub what: &'static str,
}

struct Words<'a> {
    all: &'a [u32],
    at: usize,
    end: usize, // of the instruction
    ranges: bool,
}

type Result<T> = core::result::Result<T, Error>;

impl Words<'_> {
    fn bad<T>(&self, what: &'static str) -> Result<T> {
        Err(Error { at: self.at as u32, what })
    }

    fn word(&mut self) -> Result<u32> {
        if self.at >= self.end {
            return self.bad("an instruction ends too soon");
        }
        self.at += 1;
        Ok(self.all[self.at - 1])
    }

    fn rest(&mut self) -> &[u32] {
        let from = core::mem::replace(&mut self.at, self.end);
        &self.all[from..self.end]
    }

    fn operand(&mut self, nested: u32) -> Result<Operand> {
        let w = self.word()?;
        let Some(&file) = File::ALL.get((w >> 12 & 255) as usize) else { return self.bad("no such file of registers") };
        let select = match (w & 3, w >> 2 & 3) {
            (0, _) => Select::None,
            (1, _) => Select::One,
            (2, 0) => Select::Mask((w >> 4 & 15) as u8),
            (2, 1) => Select::Swizzle(core::array::from_fn(|k| (w >> (4 + 2 * k) & 3) as u8)),
            (2, 2) => Select::Of((w >> 4 & 3) as u8),
            _ => return self.bad("no such choice of components"),
        };
        let mut o = Operand::new(file, select, Vec::new());
        let mut more = w >> 31 != 0;
        while more {
            let x = self.word()?;
            more = x >> 31 != 0;
            match x & 63 {
                0 => {}
                1 => {
                    (o.negate, o.absolute) = (x >> 6 & 1 != 0, x >> 7 & 1 != 0);
                    if x >> 8 & 63 != 0 {
                        return self.bad("no such change of an operand");
                    }
                    o.precision = (x >> 14 & 7) as u8;
                    if !matches!(o.precision, 0 | 1 | 2 | 4 | 5) {
                        return self.bad("no such precision");
                    }
                    o.non_uniform = x >> 17 & 1 != 0;
                }
                _ => return self.bad("no such addition to an operand"),
            }
        }
        match file {
            File::Immediate32 | File::Immediate64 => {
                let n = if o.select == Select::One { 1 } else { 4 } * if file == File::Immediate64 && o.select == Select::One { 2 } else { 1 };
                for _ in 0..n {
                    let w = self.word()?;
                    o.words.push(w);
                }
            }
            _ => {
                for d in 0..w >> 20 & 3 {
                    let how = w >> (22 + 3 * d) & 7;
                    let base = match how {
                        0 | 3 => self.word()?,
                        1 | 4 => {
                            if self.word()? != 0 {
                                return self.bad("an index is too large");
                            }
                            self.word()?
                        }
                        2 => 0,
                        _ => return self.bad("no such kind of index"),
                    };
                    let plus = if how >= 2 {
                        if nested == NESTED {
                            return self.bad("indices nest too deep");
                        }
                        Some(Box::new(self.operand(nested + 1)?))
                    } else {
                        None
                    };
                    o.index.push(Index { base, plus, written: how != 2 });
                }
            }
        }
        Ok(o)
    }

    /// An operand that names one register of a file, and its number.
    fn register(&mut self, file: File) -> Result<u32> {
        let o = self.operand(0)?;
        match &o.index[..] {
            [i] if o.file == file && i.plus.is_none() => Ok(i.base),
            _ => self.bad("a declaration names no register of its kind"),
        }
    }

    /// The registers of a resource; its space comes last, see [`Self::space`].
    fn range(&mut self, file: File) -> Result<Range> {
        if !self.ranges {
            return Ok(Range::one(self.register(file)?));
        }
        let o = self.operand(0)?;
        match &o.index[..] {
            [id, low, high] if o.file == file && o.index.iter().all(|i| i.plus.is_none()) => Ok(Range { id: id.base, low: low.base, high: high.base, space: 0 }),
            _ => self.bad("a declaration names no range of its kind"),
        }
    }

    fn space(&mut self, range: Range) -> Result<Range> {
        Ok(Range { space: if self.ranges { self.word()? } else { 0 }, ..range })
    }

    fn dimension(&mut self, n: u32) -> Result<Dimension> {
        match Dimension::ALL.get(n as usize) {
            Some(&d) => Ok(d),
            None => self.bad("no such kind of resource"),
        }
    }

    fn returns(&mut self, w: u32) -> Result<[Return; 4]> {
        let mut r = [Return::Unused; 4];
        for (k, r) in r.iter_mut().enumerate() {
            match Return::ALL.get((w >> (4 * k) & 15).wrapping_sub(1) as usize) {
                Some(&t) => *r = t,
                None => return self.bad("no such type of texel"),
            }
        }
        Ok(r)
    }

    fn name(&mut self) -> Result<Name> {
        let n = self.word()?;
        match Name::ALL.get(n as usize) {
            Some(&n) => Ok(n),
            None => self.bad("no such system value"),
        }
    }

    fn one_of(&self, n: u32, from: u32, to: u32) -> Result<u32> {
        if (from..=to).contains(&n) { Ok(n) } else { self.bad("a declaration has no such choice") }
    }

    /// A declaration; `None` where the number is none.
    fn declare(&mut self, number: u32, w: u32) -> Result<Option<Declare>> {
        let bits = w >> 11 & 0x1fff;
        Ok(Some(match number {
            88 => {
                let range = self.range(File::Resource)?;
                let dimension = self.dimension(bits & 31)?;
                let r = self.word()?;
                let returns = self.returns(r)?;
                Declare::Resource { range: self.space(range)?, dimension, samples: (bits >> 5 & 127) as u8, returns }
            }
            89 => {
                let dynamic = bits & 1 != 0;
                if self.ranges {
                    let range = self.range(File::ConstantBuffer)?;
                    let size = self.word()?;
                    Declare::ConstantBuffer { range: self.space(range)?, size, dynamic }
                } else {
                    let o = self.operand(0)?;
                    match &o.index[..] {
                        [id, size] if o.file == File::ConstantBuffer && id.plus.is_none() && size.plus.is_none() => Declare::ConstantBuffer { range: Range::one(id.base), size: size.base, dynamic },
                        _ => return self.bad("a declaration names no constant buffer"),
                    }
                }
            }
            90 => {
                let mode = self.one_of(bits & 15, 0, 2)? as u8;
                let range = self.range(File::Sampler)?;
                Declare::Sampler { range: self.space(range)?, mode }
            }
            91 => Declare::IndexRange { first: self.operand(0)?, count: self.word()? },
            92 => Declare::GsOutput(self.one_of(bits & 127, 0, 5)?),
            93 => Declare::GsInput(self.one_of(bits & 63, 0, 39)?),
            94 => Declare::MostVertices(self.word()?),
            95..=100 => {
                let interpolation = if number >= 98 { Some(Interpolation::ALL[(self.one_of(bits & 15, 0, 7)?) as usize]) } else { None };
                let register = self.operand(0)?;
                let given = match number {
                    95 | 98 => Given::Plain,
                    96 | 99 => Given::Made(self.name()?),
                    _ => Given::Read(self.name()?),
                };
                Declare::Input { register, interpolation, given }
            }
            101..=103 => {
                let register = self.operand(0)?;
                let given = match number {
                    101 => Given::Plain,
                    102 => Given::Made(self.name()?),
                    _ => Given::Read(self.name()?),
                };
                Declare::Output { register, given }
            }
            104 => Declare::Temps(self.word()?),
            105 => Declare::IndexableTemp { register: self.word()?, size: self.word()?, components: self.word()? },
            106 => Declare::Flags(w & 0xff_f800),
            143 => Declare::Stream(self.operand(0)?),
            144 => Declare::FunctionBody(self.word()?),
            145 => {
                let (id, count) = (self.word()?, self.word()? as usize);
                let bodies = self.rest().to_vec();
                if bodies.len() != count {
                    return self.bad("a table of functions has another length");
                }
                Declare::FunctionTable { id, bodies }
            }
            146 => {
                let (id, functions, counts) = (self.word()?, self.word()?, self.word()?);
                let tables = self.rest().to_vec();
                if tables.len() != (counts & 0xffff) as usize {
                    return self.bad("an interface has another count of tables");
                }
                Declare::Interface { id, dynamic: bits & 1 != 0, functions, count: counts >> 16, tables }
            }
            147 => Declare::InputPoints(self.one_of(bits & 63, 0, 32)?),
            148 => Declare::OutputPoints(self.one_of(bits & 63, 0, 32)?),
            149 => Declare::Domain(self.one_of(bits & 3, 0, 3)?),
            150 => Declare::Partitioning(self.one_of(bits & 7, 0, 4)?),
            151 => Declare::TessellatorOutput(self.one_of(bits & 7, 0, 4)?),
            152 => Declare::GreatestFactor(self.word()?),
            153 => Declare::ForkInstances(self.word()?),
            154 => Declare::JoinInstances(self.word()?),
            155 => Declare::Group([self.word()?, self.word()?, self.word()?]),
            156 => {
                let range = self.range(File::Storage)?;
                let dimension = self.dimension(bits & 31)?;
                let r = self.word()?;
                let returns = self.returns(r)?;
                Declare::Storage { range: self.space(range)?, dimension, returns, flags: w & 0x83_0000 }
            }
            157 => {
                let range = self.range(File::Storage)?;
                Declare::StorageRaw { range: self.space(range)?, flags: w & 0x83_0000 }
            }
            158 => {
                let range = self.range(File::Storage)?;
                let stride = self.word()?;
                Declare::StorageStructured { range: self.space(range)?, stride, flags: w & 0x83_0000 }
            }
            159 => Declare::SharedRaw { register: self.register(File::Shared)?, bytes: self.word()? },
            160 => Declare::SharedStructured { register: self.register(File::Shared)?, stride: self.word()?, count: self.word()? },
            161 => {
                let range = self.range(File::Resource)?;
                Declare::ResourceRaw(self.space(range)?)
            }
            162 => {
                let range = self.range(File::Resource)?;
                let stride = self.word()?;
                Declare::ResourceStructured { range: self.space(range)?, stride }
            }
            206 => Declare::GsInstances(self.word()?),
            _ => return Ok(None),
        }))
    }

    fn inst(&mut self, op: Opcode, w: u32) -> Result<Inst> {
        let mut i = Inst::new(op, Vec::new());
        i.controls = w & 0xff_f800;
        let mut more = w >> 31 != 0;
        while more {
            let x = self.word()?;
            more = x >> 31 != 0;
            match x & 63 {
                0 => {}
                1 => i.offset = Some(core::array::from_fn(|k| ((x >> (9 + 4 * k) << 4) as i8) >> 4)),
                2 => i.resource = Some((self.dimension(x >> 6 & 31)?, x >> 11 & 0xfff)),
                3 => i.returns = Some(self.returns(x >> 6)?),
                _ => return self.bad("no such addition to an instruction"),
            }
        }
        if op == Opcode::InterfaceCall {
            i.function = self.word()?;
        }
        let (to, from) = op.operands();
        for _ in 0..to + from {
            let o = self.operand(0)?;
            i.operands.push(o);
        }
        if matches!(op, Opcode::SampleLS | Opcode::SampleCLzS | Opcode::SampleClS | Opcode::SampleBClS | Opcode::SampleDClS | Opcode::SampleCClS | Opcode::SamplePos) && self.at < self.end {
            i.spare = Some(self.word()?);
        }
        Ok(i)
    }

    /// The instruction or declaration at `at`; all of its words are used up.
    fn token(&mut self) -> Result<Token> {
        let w = self.all[self.at];
        let number = w & 0x7ff;
        let length = |n: usize| self.all.get(self.at + n).map_or(0, |&l| l as usize);
        // Long lists have their length in a word of its own.
        let own = number == 53 || matches!(number, 145 | 146) && w >> 31 != 0;
        let length = if own { length(1) } else { (w >> 24 & 127) as usize };
        if length < 1 + usize::from(own) || length > self.all.len() - self.at {
            return self.bad("an instruction has an impossible length");
        }
        (self.end, self.at) = (self.at + length, self.at + 1 + usize::from(own));
        let token = if number == 53 {
            let words = self.rest().to_vec();
            if w >> 11 != 3 {
                Token::Data(w >> 11, words)
            } else if words.len() % 4 == 0 && words.len() <= 4 * CONSTANTS {
                Token::Constants(words)
            } else {
                return self.bad("a shader's own constants have an impossible size");
            }
        } else if let Some(op) = Opcode::from_number(number) {
            Token::Do(self.inst(op, w)?)
        } else if let Some(d) = self.declare(number, w)? {
            Token::Declare(d)
        } else {
            return self.bad("no such instruction");
        };
        if self.at == self.end { Ok(token) } else { self.bad("an instruction is too long") }
    }
}

/// Reads the bytecode of a `SHDR` or `SHEX` part.
pub fn decode(bytes: &[u8]) -> Result<Code> {
    let all: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
    let fail = |at, what| Err(Error { at, what });
    let &[version, length, ..] = &all[..] else { return fail(0, "the bytecode has no header") };
    let stage = match version >> 16 {
        0 => Stage::Pixel,
        1 => Stage::Vertex,
        2 => Stage::Geometry,
        3 => Stage::Hull,
        4 => Stage::Domain,
        5 => Stage::Compute,
        _ => return fail(0, "no such kind of shader"),
    };
    let (major, minor) = ((version >> 4 & 15) as u8, (version & 15) as u8);
    if version >> 8 & 255 != 0 || !matches!((major, minor), (4, 0 | 1) | (5, 0 | 1)) {
        return fail(0, "no shader model from 4.0 to 5.1");
    }
    let Some(all) = all.get(..length as usize).filter(|a| a.len() >= 2) else { return fail(1, "the bytecode ends too soon") };
    let mut words = Words { all, at: 2, end: 2, ranges: (major, minor) == (5, 1) };
    let mut tokens = Vec::new();
    while words.at < all.len() {
        tokens.push(words.token()?);
    }
    Ok(Code { stage, major, minor, tokens })
}
