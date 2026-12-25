//! Where a shader finds its constants and textures: the caller's [`Places`],
//! asked by these registers of our own.
//!
//! | Register | What |
//! |---|---|
//! | b0 | [`Constants`](crate::Constants): c#, i# and b# of the stage |
//! | b1 | what the shader reads of the device's state |
//! | t#, s# | texture and sampler number # |

use crate::code::Four;
use opos_gputypes::ROOT_WORDS;
use opos_gputypes::front::{Binding, Class, Places, Refused, Where};
use opos_gputypes::shader::*;
use opos_shader::Builder;

pub const CONSTANTS: u32 = 0;
pub const STATE: u32 = 1;

/// A block of constants and where it is.
#[derive(Clone, Copy)]
pub struct Numbers(Where);

/// An entry of a heap: `root[word] + index`.
#[derive(Clone, Copy)]
pub struct Entry {
    pub word: u32,
    pub index: u32,
}

#[derive(Clone, Copy)]
pub struct Texture {
    pub view: Entry,
    pub sampler: Entry,
}

/// Where the first binding with this register has it, if there are such root
/// words.
fn find(places: &Places, class: Class, register: u32) -> Result<Where, Refused> {
    let within = |b: &&Binding| b.class == class && b.space == 0 && register.checked_sub(b.first).is_some_and(|n| n < b.count);
    let place = |b: &Binding| {
        let into = register - b.first;
        let (at, words) = match b.to {
            Where::Table { word, first } => (Where::Table { word, first: first.checked_add(into)? }, word.checked_add(1)?),
            _ if into > 0 => return None,
            Where::Address { word, .. } => (b.to, word.checked_add(2)?),
            Where::Root { word, words } => (b.to, word.checked_add(words)?),
        };
        (words as usize <= ROOT_WORDS).then_some(at)
    };
    places.bindings.iter().find(within).and_then(place).ok_or(Refused::Unbound(class, 0, register))
}

pub fn numbers(places: &Places, register: u32) -> Result<Numbers, Refused> {
    find(places, Class::Constants, register).map(Numbers)
}

pub fn texture(places: &Places, number: u32) -> Result<Texture, Refused> {
    let entry = |class| match find(places, class, number)? {
        Where::Table { word, first } => Ok(Entry { word, index: first }),
        _ => Err(Refused::Unbound(class, 0, number)),
    };
    Ok(Texture { view: entry(Class::View)?, sampler: entry(Class::Sampler)? })
}

impl Numbers {
    fn words(&self, b: &mut Builder, t: Type, byte: usize, count: u8) -> Four {
        match self.0 {
            Where::Root { word, words } => {
                let mut v = [b.one(Op::Const(t, 0)); 4];
                for (n, v) in (byte as u32 / 4..).zip(&mut v).take(count.into()).filter(|(n, _)| *n < words) {
                    [*v, ..] = b.op_as(t, 1, Op::RootWord(word + n));
                }
                v
            }
            Where::Address { bytes, .. } if bytes != 0 && byte as u32 + 4 * u32::from(count) > bytes => [b.one(Op::Const(t, 0)); 4],
            _ => {
                let at = b.i32(byte as i32);
                let from = self.place(b);
                b.op_as(t, count, Op::Load { from, at })
            }
        }
    }

    fn place(&self, b: &mut Builder) -> Place {
        match self.0 {
            Where::Address { word, .. } | Where::Root { word, .. } => Place::Root(word),
            Where::Table { word, first } => Place::View(Bound { table: word, index: b.i32(first as i32), varies: false }),
        }
    }

    /// `count` floats from byte `byte` on.
    pub fn load(&self, b: &mut Builder, byte: usize, count: u8) -> Four {
        self.words(b, Type::F32, byte, count)
    }

    pub fn whole(&self, b: &mut Builder, byte: usize) -> Value {
        self.words(b, Type::I32, byte, 1)[0]
    }

    /// A float at a byte worked out by the shader, which lies below `most`:
    /// that much the caller of the translation has bound.
    pub fn at(&self, b: &mut Builder, byte: Value, most: u32) -> Value {
        match self.0 {
            // Root words have no index: one after the other is asked.
            Where::Root { words, .. } => {
                let mut v = b.f32(0.0);
                for n in 0..words.min(most / 4) {
                    let [here, ..] = self.words(b, Type::F32, 4 * n as usize, 1);
                    let place = b.i32(4 * n as i32);
                    let on = b.cmp(Cmp::Eq, byte, place);
                    v = b.select(on, here, v);
                }
                v
            }
            Where::Address { bytes, .. } if bytes != 0 && bytes < most => {
                let (end, zero) = (b.i32(bytes as i32), b.i32(0));
                let inside = b.cmp(Cmp::LtU, byte, end);
                let byte = b.select(inside, byte, zero);
                let v = self.loaded(b, byte);
                let none = b.f32(0.0);
                b.select(inside, v, none)
            }
            _ => self.loaded(b, byte),
        }
    }

    fn loaded(&self, b: &mut Builder, at: Value) -> Value {
        let from = self.place(b);
        b.op_as(Type::F32, 1, Op::Load { from, at })[0]
    }
}
