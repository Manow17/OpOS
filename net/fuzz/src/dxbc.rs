//! The bytecode of shader models 4.0 to 5.1 in its container (`opos-dxbc`):
//! what Microsoft's compiler made of the shaders in the crate's tests, with
//! instructions, operands, declarations and signatures changed. What is taken
//! must be written back the same, and what is translated must be valid.

use crate::engine::{Memory, Target, bucket, mutate, sig, variant};
use crate::rng::Rng;
use opos_dxbc::{Code, Declare, Dimension, File, Index, Inst, Opcode, Operand, Range, Select, Token, decode, encode, parse};
use opos_dxcontainer::{Container, Part, write};
use opos_gputypes::front::{Binding, Class, Facts, Places, Where};
use opos_shader::{Shader, check};

static RECORDS: &[u8] = include_bytes!("../../../gpu/d3d/dxbc/tests/data/records.z");

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Bytecode { seeds: seeds() })]
}

struct Seed {
    parts: Vec<([u8; 4], Vec<u8>)>,
    code: Code,
}

struct Bytecode {
    seeds: Vec<Seed>,
}

/// The containers among the records, found by their first word and their size.
fn seeds() -> Vec<Seed> {
    let (size, packed) = RECORDS.split_at(4);
    let mut all = vec![0; u32::from_le_bytes(size.try_into().unwrap()) as usize];
    opos_inflate::inflate::zlib(packed, &mut all).expect("the crate's own data");
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(next) = all[at..].windows(4).position(|w| w == b"DXBC") {
        at += next;
        let size = all.get(at + 24..at + 28).map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap()) as usize);
        let Some(bytes) = all.get(at..at + size).filter(|b| b.len() > 32) else {
            at += 4;
            continue;
        };
        if let Ok(c) = Container::read(bytes)
            && let Some(Ok(code)) = c.tokens().map(decode)
        {
            found.push(Seed { parts: c.parts().map(|p| (p.name, p.data.to_vec())).collect(), code });
        }
        at += size;
    }
    found
}

fn operand(r: &mut Rng, o: &mut Operand, other: &Operand) {
    match r.below(9) {
        0 => o.file = *r.pick(&[File::Temp, File::IndexableTemp, File::Input, File::Output, File::ConstantBuffer, File::ImmediateConstantBuffer, File::Null, other.file]),
        1 => o.select = [Select::None, Select::One, Select::Mask(r.byte() & 15), Select::Swizzle(core::array::from_fn(|_| r.byte() & 3)), Select::Of(r.byte() & 3), other.select][r.below(6)],
        2 => o.index = other.index.clone(),
        3 => {
            let n = r.edgy(32) as u32;
            if let Some(i) = o.index.last_mut() {
                i.base = if r.one_in(2) { n } else { n % 40 };
            }
        }
        4 => {
            let by = if other.index.len() < 3 { other.clone() } else { Operand::new(File::Temp, Select::Of(0), vec![Index::at(0)]) };
            if let Some(i) = o.index.last_mut() {
                *i = Index::by(i.base, by);
            }
        }
        5 => o.words.iter_mut().for_each(|w| *w = r.edgy(32) as u32),
        6 => o.negate = !o.negate,
        7 => o.absolute = !o.absolute,
        _ => *o = other.clone(),
    }
}

fn range(r: &mut Rng, of: &mut Range) {
    *(match r.below(4) {
        0 => &mut of.id,
        1 => &mut of.low,
        2 => &mut of.high,
        _ => &mut of.space,
    }) = r.edgy(32) as u32;
}

fn declare(r: &mut Rng, d: &mut Declare) {
    let n = r.edgy(32) as u32;
    match d {
        Declare::Temps(count) => *count = n,
        Declare::IndexableTemp { register, size, components } => *[register, size, components][r.below(3)] = n,
        Declare::ConstantBuffer { range: of, .. } | Declare::ResourceRaw(of) => range(r, of),
        Declare::Group(size) => size[r.below(3)] = n,
        Declare::SharedRaw { bytes, .. } => *bytes = n,
        Declare::Flags(f) => *f ^= 1 << (11 + r.below(9)),
        _ => {}
    }
}

/// Changes one thing in a shader; some come from `other`.
fn change(r: &mut Rng, code: &mut Code, other: &Code) {
    if code.tokens.is_empty() {
        return;
    }
    let (i, j) = (r.below(code.tokens.len()), r.below(code.tokens.len()));
    match r.below(12) {
        0 => drop(code.tokens.remove(i)),
        1 => code.tokens.insert(i, code.tokens[j].clone()),
        2 => code.tokens.swap(i, j),
        3 => code.tokens.insert(i, r.pick(&other.tokens).clone()),
        4 => code.tokens[i] = r.pick(&other.tokens).clone(),
        // A block that nothing has yet.
        5 => {
            let (i, j) = (i.min(j), i.max(j));
            let (open, end) = *r.pick(&[(Opcode::Loop, Opcode::EndLoop), (Opcode::If, Opcode::EndIf), (Opcode::Switch, Opcode::EndSwitch)]);
            let on = if open == Opcode::Loop { vec![] } else { vec![Operand::new(File::Temp, Select::Of(0), vec![Index::at(0)])] };
            code.tokens.insert(j, Token::Do(Inst::new(end, vec![])));
            code.tokens.insert(i, Token::Do(Inst::new(open, on)));
        }
        _ => {
            let given = other.tokens.iter().filter_map(|t| if let Token::Do(i) = t { Some(&i.operands[..]) } else { None }).flatten().nth(r.below(64)).cloned();
            match &mut code.tokens[i] {
                Token::Do(i) => match r.below(6) {
                    0 => i.op = *r.pick(Opcode::ALL),
                    1 => i.controls ^= 1 << (11 + r.below(13)),
                    2 => i.resource = i.resource.map(|(_, stride)| (*r.pick(&Dimension::ALL), stride)),
                    _ => {
                        if !i.operands.is_empty() {
                            let k = r.below(i.operands.len());
                            let other = given.unwrap_or_else(|| i.operands[0].clone());
                            operand(r, &mut i.operands[k], &other);
                        }
                    }
                },
                Token::Declare(d) => declare(r, d),
                Token::Constants(words) => words.truncate(r.below(words.len() + 1)),
                Token::Data(..) => {}
            }
        }
    }
}

/// A place for everything a shader declares, in tables or by address.
fn bindings(facts: &Facts, tables: bool) -> Vec<Binding> {
    let one = |(k, r): (usize, &opos_gputypes::front::Resource)| {
        let word = 2 + 2 * (k as u32 % 32);
        let to = if tables || r.class != Class::Constants { Where::Table { word, first: 0 } } else { Where::Address { word, bytes: 256 } };
        Binding { class: r.class, space: r.space, first: r.first, count: r.count, to }
    };
    facts.resources.iter().enumerate().map(one).collect()
}

/// The kinds of operations a shader has.
fn shape(s: &Shader) -> Vec<u64> {
    let mut kinds: Vec<u64> = s.blocks.iter().flatten().map(|i| variant(&format!("{:?}", i.op))).collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds.push(sig(&[bucket(s.blocks.len()), s.stage as u64]));
    kinds
}

impl Target for Bytecode {
    fn name(&self) -> &'static str {
        "dxbc"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let (seed, other) = (r.pick(&self.seeds), r.pick(&self.seeds));
        let mut code = seed.code.clone();
        (0..r.below(5)).for_each(|_| change(r, &mut code, &other.code));
        let words = encode(&code);
        let mut parts = seed.parts.clone();
        for (name, data) in &mut parts {
            if matches!(&*name, b"SHDR" | b"SHEX") {
                *data = if r.one_in(8) { mutate(r, &words, data) } else { words.clone() };
            } else if r.one_in(8) {
                *data = mutate(r, data, &other.parts[0].1);
            }
        }
        write(&parts.iter().map(|(name, data)| Part { name: *name, data }).collect::<Vec<_>>())
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let wrong = |e: &dyn core::fmt::Debug| vec![sig(&format!("{e:?}").bytes().map(u64::from).collect::<Vec<_>>())];
        let p = match parse(input) {
            Ok(p) => p,
            Err(e) => return wrong(&e),
        };
        assert_eq!(decode(&encode(p.code())).as_ref(), Ok(p.code()), "not the same when written and read again");
        let _ = p.code().show();
        let tables = input.len() & 4 != 0;
        let bound = bindings(p.facts(), tables);
        let places = Places { bindings: &bound, zero: None, data: Some(0), fused: tables };
        match p.translate(&places) {
            Ok(f) => [Some(&f.shader), f.patch.as_ref()].into_iter().flatten().flat_map(|s| {
                assert_eq!(check(s), Ok(()), "an invalid shader was made");
                shape(s)
            }).collect(),
            Err(e) => wrong(&e),
        }
    }

    fn max_input(&self) -> usize {
        64 << 10
    }

    /// The translator stops at 2^18 values, which take up to 66 MiB.
    fn memory(&self) -> Memory {
        Memory::PerInput(96 << 20)
    }
}
