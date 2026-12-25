//! Direct3D: the bytecode of shader models 6 (`opos-dxil`). Our own shaders,
//! broken in two ways: byte by byte, and number by number in the records of
//! their bitcode, which are then written anew, so that the reader's and the
//! translator's later steps see them too. What is translated passes the
//! form's checker, and a second translation is the same.

use crate::engine::{Memory, Target, bucket, features, sig};
use crate::rng::Rng;
use opos_dxil::bits::{Item, Stream};
use opos_dxil::{Program, list, parse};
use opos_gputypes::front::{Binding, Class, Places, Refused, Where};
use opos_shader::check;
use std::sync::OnceLock;

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Bytecode)]
}

struct Bytecode;

/// The shaders that `opos-dxil`'s tests compare with Windows.
fn shaders() -> &'static [&'static [u8]] {
    static ALL: OnceLock<Vec<&[u8]>> = OnceLock::new();
    ALL.get_or_init(|| {
        let file: &[u8] = include_bytes!("../../../gpu/d3d/dxil/tests/windows.bin");
        let mut all = Vec::new();
        let mut at = 0;
        while let Some(next) = file[at..].windows(4).position(|w| w == b"DXBC") {
            at += next;
            let size = u32::from_le_bytes(file[at + 24..at + 28].try_into().expect("four bytes")) as usize;
            all.push(&file[at..at + size]);
            at += size;
        }
        all
    })
}

/// Where the bitcode begins, which is the container's last part here.
fn bitcode(shader: &[u8]) -> Option<usize> {
    shader.windows(4).rposition(|w| w == b"BC\xc0\xde")
}

/// A piece of bitcode, without its abbreviations.
enum Piece {
    Block(u32, Vec<Piece>),
    Record(u32, Vec<u64>),
}

fn pieces(from: &mut Stream) -> Option<Vec<Piece>> {
    let mut all = Vec::new();
    loop {
        match from.next().ok()? {
            Item::End => return Some(all),
            Item::Block(id) => all.push(Piece::Block(id, pieces(from)?)),
            Item::Record(code) => all.push(Piece::Record(code, from.record.clone())),
        }
    }
}

/// Bits, the lowest first.
#[derive(Default)]
struct Pen {
    out: Vec<u8>,
    free: u32, // bits of the last byte
}

impl Pen {
    fn fixed(&mut self, v: u64, n: u32) {
        for i in 0..n {
            if self.free == 0 {
                self.out.push(0);
                self.free = 8;
            }
            let last = self.out.len() - 1;
            self.out[last] |= ((v >> i & 1) as u8) << (8 - self.free);
            self.free -= 1;
        }
    }

    fn vbr(&mut self, mut v: u64, n: u32) {
        let more = 1 << (n - 1);
        while v >= more {
            self.fixed(v & (more - 1) | more, n);
            v >>= n - 1;
        }
        self.fixed(v, n);
    }

    fn align(&mut self) {
        self.free = 0;
        self.out.resize(self.out.len().next_multiple_of(4), 0);
    }

    fn pieces(&mut self, all: &[Piece], width: u32) {
        for piece in all {
            match piece {
                Piece::Block(id, inside) => {
                    self.fixed(1, width);
                    self.vbr((*id).into(), 8);
                    self.vbr(3, 4);
                    self.align();
                    let at = self.out.len();
                    self.out.extend([0; 4]);
                    self.pieces(inside, 3);
                    self.fixed(0, 3);
                    self.align();
                    let words = (self.out.len() - at - 4) as u32 / 4;
                    self.out[at..at + 4].copy_from_slice(&words.to_le_bytes());
                }
                Piece::Record(code, numbers) => {
                    self.fixed(3, width);
                    self.vbr((*code).into(), 6);
                    self.vbr(numbers.len() as u64, 6);
                    numbers.iter().for_each(|&v| self.vbr(v, 6));
                }
            }
        }
    }
}

/// Every list of pieces, from the outermost in.
fn lists<'a>(all: &'a mut Vec<Piece>, f: &mut dyn FnMut(&mut Vec<Piece>)) {
    f(all);
    for piece in all {
        if let Piece::Block(_, inside) = piece {
            lists(inside, f);
        }
    }
}

/// One change of a number, a record or a block, anywhere.
fn change(r: &mut Rng, all: &mut Vec<Piece>) {
    let mut count = 0;
    lists(all, &mut |l| count += l.len());
    let mut left = r.below(count);
    lists(all, &mut |l| {
        if left >= l.len() {
            left = left.wrapping_sub(l.len());
            return;
        }
        let (i, j) = (left, r.below(l.len()));
        left = usize::MAX;
        match (&mut l[i], r.below(12)) {
            (_, 0) => drop(l.remove(i)),
            (_, 1) => l.swap(i, j),
            (Piece::Record(code, _), 2) => *code = r.below(64) as u32,
            (Piece::Record(code, numbers), 3) => {
                let again = Piece::Record(*code, numbers.clone());
                l.insert(j, again);
            }
            (Piece::Record(_, numbers), 4) => numbers.truncate(r.below(numbers.len() + 1)),
            (Piece::Record(_, numbers), 5) => numbers.push(r.edgy(32)),
            (Piece::Record(_, numbers), how) if !numbers.is_empty() => {
                let k = r.below(numbers.len());
                numbers[k] = match how {
                    6 | 7 => numbers[k].wrapping_add([1, 2, 3, !0, !1][r.below(5)]),
                    8 => numbers[r.below(numbers.len())],
                    9 => r.edgy(64),
                    _ => r.below(64) as u64,
                };
            }
            _ => {}
        }
    });
}

/// The shader with some of its records changed.
fn rewritten(r: &mut Rng, shader: &[u8]) -> Option<Vec<u8>> {
    let at = bitcode(shader)?;
    let mut all = pieces(&mut Stream::new(&shader[at..]).ok()?)?;
    for _ in 0..r.below(4) {
        change(r, &mut all);
    }
    let mut pen = Pen { out: b"BC\xc0\xde".to_vec(), free: 0 };
    pen.pieces(&all, 2);
    // The sizes before it: of the bitcode, of the part, of the container.
    let mut out = shader[..at].to_vec();
    out.extend(&pen.out);
    let mut put = |at: usize, v: usize| out[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
    let header = 24;
    put(at - 4, pen.out.len());
    put(at - header, (header + pen.out.len()) / 4);
    put(at - header - 4, header + pen.out.len());
    put(24, at + pen.out.len());
    Some(out)
}

/// Everything bound, in each of the ways there are.
fn bindings() -> [Binding; 8] {
    let bind = |class, space, first, count, to| Binding { class, space, first, count, to };
    [
        bind(Class::Constants, 0, 0, 1, Where::Table { word: 0, first: 0 }),
        bind(Class::Constants, 0, 1, 1, Where::Root { word: 2, words: 8 }),
        bind(Class::Constants, 0, 2, 1, Where::Address { word: 10, bytes: 256 }),
        bind(Class::View, 0, 0, 40, Where::Table { word: 0, first: 1 }),
        bind(Class::View, 0, 40, 1, Where::Address { word: 12, bytes: 1024 }),
        bind(Class::View, 1, 0, u32::MAX, Where::Table { word: 16, first: 0 }),
        bind(Class::Access, 0, 0, 20, Where::Table { word: 0, first: 41 }),
        bind(Class::Sampler, 0, 0, 8, Where::Table { word: 1, first: 0 }),
    ]
}

fn error(e: &Refused) -> Vec<u64> {
    vec![sig(&format!("{e:?}").bytes().map(u64::from).collect::<Vec<_>>())]
}

fn shape(program: &Program, blocks: usize, values: usize) -> Vec<u64> {
    let facts = program.facts();
    vec![facts.stage as u64, bucket(blocks), bucket(values), bucket(program.module().values.len())]
}

impl Target for Bytecode {
    fn name(&self) -> &'static str {
        "dxil"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let shader = *r.pick(shaders());
        let new = if r.one_in(8) { None } else { rewritten(r, shader) };
        new.unwrap_or_else(|| shader.to_vec())
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let program = match parse(input) {
            Ok(p) => p,
            Err(e) => return error(&e),
        };
        list::list(program.module());
        let bindings = bindings();
        // A front end's own places, and as little as a caller may give.
        let whole = Places { bindings: &bindings, zero: Some(17), data: Some(18), fused: true };
        let least = Places { bindings: &[], zero: None, data: None, fused: false };
        if let Ok(front) = program.translate(&least) {
            assert_eq!(check(&front.shader), Ok(()), "an invalid shader");
        }
        let front = match program.translate(&whole) {
            Ok(front) => front,
            Err(e) => return error(&e),
        };
        for shader in [Some(&front.shader), front.patch.as_ref()].into_iter().flatten() {
            assert_eq!(check(shader), Ok(()), "an invalid shader");
        }
        assert_eq!(program.translate(&whole).map(|f| f.shader), Ok(front.shader.clone()), "another shader the second time");
        features(&shape(&program, front.shader.blocks.len(), front.shader.values.len()))
    }

    fn max_input(&self) -> usize {
        64 * 1024
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(64 << 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_are_translated_and_some_refused() {
        let mut r = Rng::new(5);
        let good = (0..400).filter(|_| {
            let shader = Bytecode.generate(&mut r);
            Bytecode.run(&shader);
            parse(&shader).is_ok()
        });
        assert!((100..350).contains(&good.count()));
    }

    #[test]
    fn records_written_anew_are_the_same_shader() {
        for shader in shaders() {
            let at = bitcode(shader).unwrap();
            let read = |b: &[u8]| opos_dxil::module::Module::read(b).unwrap();
            let mut pen = Pen { out: b"BC\xc0\xde".to_vec(), free: 0 };
            pen.pieces(&pieces(&mut Stream::new(&shader[at..]).unwrap()).unwrap(), 2);
            assert_eq!(read(&pen.out), read(&shader[at..]));
        }
    }
}
