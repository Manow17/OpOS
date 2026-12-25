//! A [`Code`] to words: for tests, and for programs that no compiler of
//! today writes. What it is given has to fit into the words' fields.

use crate::token::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

fn operand(o: &Operand, out: &mut Vec<u32>) {
    let choice = match o.select {
        Select::None => 0,
        Select::One => 1,
        Select::Mask(m) => 2 | u32::from(m) << 4,
        Select::Swizzle(s) => (0..4).fold(2 | 1 << 2, |w, k| w | u32::from(s[k]) << (4 + 2 * k)),
        Select::Of(c) => 2 | 2 << 2 | u32::from(c) << 4,
    };
    let how = |i: &Index| match (&i.plus, i.written) {
        (None, _) => 0,
        (Some(_), false) => 2,
        (Some(_), true) => 3,
    };
    let more = o.negate || o.absolute || o.precision != 0 || o.non_uniform;
    let mut w = choice | (o.file as u32) << 12 | (o.index.len() as u32) << 20 | u32::from(more) << 31;
    for (d, i) in o.index.iter().enumerate() {
        w |= how(i) << (22 + 3 * d);
    }
    out.push(w);
    if more {
        out.push(1 | u32::from(o.negate) << 6 | u32::from(o.absolute) << 7 | u32::from(o.precision) << 14 | u32::from(o.non_uniform) << 17);
    }
    out.extend_from_slice(&o.words);
    for i in &o.index {
        if i.written || i.plus.is_none() {
            out.push(i.base);
        }
        if let Some(p) = &i.plus {
            operand(p, out);
        }
    }
}

struct Writer {
    ranges: bool,
}

const EVERY: Select = Select::Swizzle([0, 1, 2, 3]);

impl Writer {
    fn all(&self) -> Select {
        if self.ranges { EVERY } else { Select::None }
    }

    fn range(&self, file: File, select: Select, r: &Range, out: &mut Vec<u32>) {
        let index = if self.ranges { vec![Index::at(r.id), Index::at(r.low), Index::at(r.high)] } else { vec![Index::at(r.id)] };
        operand(&Operand::new(file, select, index), out);
    }

    fn space(&self, r: &Range, out: &mut Vec<u32>) {
        if self.ranges {
            out.push(r.space);
        }
    }

    /// The first word without its length, and the words after it.
    fn declare(&self, d: &Declare, out: &mut Vec<u32>) -> u32 {
        let bits = |number: u32, bits: u32| number | bits << 11;
        let returns = |r: &[Return; 4]| (0..4).fold(0, |w, k| w | (r[k] as u32) << (4 * k));
        match d {
            Declare::Flags(f) => 106 | f,
            Declare::Resource { range, dimension, samples, returns: r } => {
                self.range(File::Resource, self.all(), range, out);
                out.push(returns(r));
                self.space(range, out);
                bits(88, *dimension as u32 | u32::from(*samples) << 5)
            }
            Declare::ResourceRaw(range) => {
                self.range(File::Resource, self.all(), range, out);
                self.space(range, out);
                161
            }
            Declare::ResourceStructured { range, stride } => {
                self.range(File::Resource, self.all(), range, out);
                out.push(*stride);
                self.space(range, out);
                162
            }
            Declare::Storage { range, dimension, returns: r, flags } => {
                self.range(File::Storage, self.all(), range, out);
                out.push(returns(r));
                self.space(range, out);
                bits(156, *dimension as u32) | flags
            }
            Declare::StorageRaw { range, flags } => {
                self.range(File::Storage, self.all(), range, out);
                self.space(range, out);
                157 | flags
            }
            Declare::StorageStructured { range, stride, flags } => {
                self.range(File::Storage, self.all(), range, out);
                out.push(*stride);
                self.space(range, out);
                158 | flags
            }
            Declare::ConstantBuffer { range, size, dynamic } => {
                if self.ranges {
                    self.range(File::ConstantBuffer, EVERY, range, out);
                    out.push(*size);
                    self.space(range, out);
                } else {
                    operand(&Operand::new(File::ConstantBuffer, EVERY, vec![Index::at(range.id), Index::at(*size)]), out);
                }
                bits(89, u32::from(*dynamic))
            }
            Declare::Sampler { range, mode } => {
                self.range(File::Sampler, self.all(), range, out);
                self.space(range, out);
                bits(90, u32::from(*mode))
            }
            Declare::Input { register, interpolation, given } => {
                operand(register, out);
                let first = if interpolation.is_some() { 98 } else { 95 };
                bits(first + given_word(given, out), interpolation.map_or(0, |i| i as u32))
            }
            Declare::Output { register, given } => {
                operand(register, out);
                101 + given_word(given, out)
            }
            Declare::IndexRange { first, count } => {
                operand(first, out);
                out.push(*count);
                91
            }
            Declare::IndexableTemp { register, size, components } => {
                out.extend_from_slice(&[*register, *size, *components]);
                105
            }
            Declare::GsInput(n) => bits(93, *n),
            Declare::GsOutput(n) => bits(92, *n),
            Declare::Stream(o) => {
                operand(o, out);
                143
            }
            Declare::FunctionTable { id, bodies } => {
                out.extend_from_slice(&[*id, bodies.len() as u32]);
                out.extend_from_slice(bodies);
                145
            }
            Declare::Interface { id, dynamic, functions, count, tables } => {
                out.extend_from_slice(&[*id, *functions, count << 16 | tables.len() as u32]);
                out.extend_from_slice(tables);
                bits(146, u32::from(*dynamic))
            }
            Declare::InputPoints(n) => bits(147, *n),
            Declare::OutputPoints(n) => bits(148, *n),
            Declare::Domain(n) => bits(149, *n),
            Declare::Partitioning(n) => bits(150, *n),
            Declare::TessellatorOutput(n) => bits(151, *n),
            Declare::Group(n) => {
                out.extend_from_slice(n);
                155
            }
            Declare::SharedRaw { register, bytes } => {
                operand(&Operand::new(File::Shared, Select::None, vec![Index::at(*register)]), out);
                out.push(*bytes);
                159
            }
            Declare::SharedStructured { register, stride, count } => {
                operand(&Operand::new(File::Shared, Select::None, vec![Index::at(*register)]), out);
                out.extend_from_slice(&[*stride, *count]);
                160
            }
            Declare::Temps(n) => one(104, *n, out),
            Declare::MostVertices(n) => one(94, *n, out),
            Declare::GsInstances(n) => one(206, *n, out),
            Declare::FunctionBody(n) => one(144, *n, out),
            Declare::GreatestFactor(n) => one(152, *n, out),
            Declare::ForkInstances(n) => one(153, *n, out),
            Declare::JoinInstances(n) => one(154, *n, out),
        }
    }
}

fn one(number: u32, n: u32, out: &mut Vec<u32>) -> u32 {
    out.push(n);
    number
}

fn given_word(given: &Given, out: &mut Vec<u32>) -> u32 {
    match given {
        Given::Plain => 0,
        Given::Made(n) => one(1, *n as u32, out),
        Given::Read(n) => one(2, *n as u32, out),
    }
}

fn inst(i: &Inst, out: &mut Vec<u32>) -> u32 {
    let mut more = Vec::new();
    if let Some(o) = i.offset {
        more.push((0..3).fold(1, |w, k| w | (o[k] as u32 & 15) << (9 + 4 * k)));
    }
    if let Some((d, stride)) = i.resource {
        more.push(2 | (d as u32) << 6 | stride << 11);
    }
    if let Some(r) = i.returns {
        more.push((0..4).fold(3, |w, k| w | (r[k] as u32) << (6 + 4 * k)));
    }
    let count = more.len();
    out.extend(more.iter().enumerate().map(|(k, w)| w | u32::from(k + 1 < count) << 31));
    if i.op == crate::Opcode::InterfaceCall {
        out.push(i.function);
    }
    i.operands.iter().for_each(|o| operand(o, out));
    out.extend(i.spare);
    i.op as u32 | i.controls | u32::from(count > 0) << 31
}

/// The bytes of a `SHDR` or `SHEX` part.
pub fn encode(p: &Code) -> Vec<u8> {
    let kind = match p.stage {
        Stage::Pixel => 0,
        Stage::Vertex => 1,
        Stage::Geometry => 2,
        Stage::Hull => 3,
        Stage::Domain => 4,
        Stage::Compute => 5,
    };
    let mut all = vec![kind << 16 | u32::from(p.major) << 4 | u32::from(p.minor), 0];
    let w = Writer { ranges: p.has_ranges() };
    for t in &p.tokens {
        let mut rest = Vec::new();
        let data = |class: u32, words: &Vec<u32>, all: &mut Vec<u32>| {
            all.extend_from_slice(&[53 | class << 11, words.len() as u32 + 2]);
            all.extend_from_slice(words);
        };
        let first = match t {
            Token::Constants(words) => {
                data(3, words, &mut all);
                continue;
            }
            Token::Data(class, words) => {
                data(*class, words, &mut all);
                continue;
            }
            Token::Do(i) => inst(i, &mut rest),
            Token::Declare(d) => w.declare(d, &mut rest),
        };
        if rest.len() > 126 {
            all.extend_from_slice(&[first | 1 << 31, rest.len() as u32 + 2]);
        } else {
            all.push(first | (rest.len() as u32 + 1) << 24);
        }
        all.extend_from_slice(&rest);
    }
    all[1] = all.len() as u32;
    all.iter().flat_map(|w| w.to_le_bytes()).collect()
}
