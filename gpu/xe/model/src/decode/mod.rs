//! What a batch says: each command's words as the fields the manual names,
//! or the rule of the manual it breaks.
//!
//! The tables (`mi`, `three`, `compute`, `copy`, `state`) hold where each
//! field lies. A bit that no field covers is reserved and has to be zero,
//! which one check does for all of them; what one field asks of another is in
//! `rules`. Numbers such as "2a:120" are a volume of Intel's manual of
//! Tiger Lake and a page of its file.

mod compute;
mod copy;
mod mi;
pub mod order;
mod rules;
pub mod state;
mod three;

use crate::{Breach, Packet};
use alloc::vec::Vec;

/// The engines, as bits: a command names those that take it.
pub const RENDER: u8 = 1;
pub const COMPUTE: u8 = 2;
pub const COPY: u8 = 4;
const ALL: u8 = RENDER | COMPUTE | COPY;

#[derive(Clone, Copy)]
enum Kind {
    Plain,
    /// The value is the whole address: the bits below the field are zero.
    Address,
    /// Only the encodings whose bits are set are given a meaning.
    Among(u32),
    /// Memory kinds: an index in bits 6:1.
    Memory,
    /// Reserved, and not said to be zero: neither checked nor named.
    Loose,
}

#[derive(Clone, Copy)]
pub struct Field {
    bit: u16,
    width: u8,
    name: &'static str,
    kind: Kind,
}

const fn field(word: u16, hi: u8, lo: u8, name: &'static str, kind: Kind) -> Field {
    Field { bit: word * 32 + lo as u16, width: hi - lo + 1, name, kind }
}
const fn bits(word: u16, hi: u8, lo: u8, name: &'static str) -> Field {
    field(word, hi, lo, name, Kind::Plain)
}
const fn flag(word: u16, bit: u8, name: &'static str) -> Field {
    field(word, bit, bit, name, Kind::Plain)
}
const fn at(word: u16, hi: u8, lo: u8, name: &'static str) -> Field {
    field(word, hi, lo, name, Kind::Address)
}
const fn mocs(word: u16, hi: u8, lo: u8, name: &'static str) -> Field {
    field(word, hi, lo, name, Kind::Memory)
}
const fn loose(word: u16, hi: u8, lo: u8) -> Field {
    field(word, hi, lo, "", Kind::Loose)
}
impl Field {
    const fn among(mut self, encodings: u32) -> Field {
        self.kind = Kind::Among(encodings);
        self
    }
}

/// How many words a command has.
#[derive(Clone, Copy)]
enum Words {
    /// One, with no length in it.
    One,
    /// The length is in `bits` low bits of the first word and has one value.
    Fixed { bits: u8, words: u16 },
    /// As above, at least `least`, then a multiple of `step` more.
    More { bits: u8, least: u16, step: u16 },
}

#[derive(Clone, Copy)]
struct Group {
    bit: u16,
    /// Bits from one to the next.
    every: u16,
    /// Zero: up to the end of the command.
    count: u16,
    fields: &'static [Field],
}

type Check = fn(&View) -> Result<(), &'static str>;

pub struct Command {
    name: &'static str,
    place: &'static str,
    engines: u8,
    mask: u32,
    opcode: u32,
    words: Words,
    head: &'static [Field],
    /// From the second word on.
    body: &'static [Field],
    /// The same fields again and again.
    group: Option<Group>,
    check: Option<Check>,
}

impl Command {
    const fn new(name: &'static str, place: &'static str, mask: u32, opcode: u32, words: Words) -> Command {
        Command { name, place, engines: ALL, mask, opcode, words, head: &[], body: &[], group: None, check: None }
    }
    const fn on(mut self, engines: u8) -> Command {
        self.engines = engines;
        self
    }
    const fn compute(self) -> Command {
        self.on(RENDER | COMPUTE)
    }
    const fn head(mut self, fields: &'static [Field]) -> Command {
        self.head = fields;
        self
    }
    const fn body(mut self, fields: &'static [Field]) -> Command {
        self.body = fields;
        self
    }
    const fn group(mut self, bit: u16, every: u16, count: u16, fields: &'static [Field]) -> Command {
        self.group = Some(Group { bit, every, count, fields });
        self
    }
    const fn check(mut self, check: Check) -> Command {
        self.check = Some(check);
        self
    }
}

/// A command's fields, for the rules.
pub struct View<'a> {
    pub words: &'a [u32],
    fields: &'a [(&'static str, u64)],
    engine: u8,
    /// What the command can have, so that no rule asks for what it cannot.
    #[cfg(test)]
    names: Vec<&'static str>,
}

#[cfg(test)]
fn names(tables: &[&'static [Field]]) -> Vec<&'static str> {
    tables.iter().flat_map(|t| t.iter()).map(|f| f.name).collect()
}

impl View<'_> {
    /// The field of this name; zero if the command has none.
    fn get(&self, name: &str) -> u64 {
        self.all(name).next().unwrap_or(0)
    }
    fn on(&self, name: &str) -> bool {
        self.get(name) != 0
    }
    /// The fields of this name, one from each group.
    fn all<'b>(&'b self, name: &'b str) -> impl Iterator<Item = u64> + 'b {
        #[cfg(test)]
        assert!(self.names.contains(&name), "no field is called {name:?}");
        self.fields.iter().filter(move |f| f.0 == name).map(|f| f.1)
    }
}

/// The bits `at .. at + width` of `words`; what lies past the end is zero.
fn extract(words: &[u32], at: usize, width: usize) -> u64 {
    let mut value = 0u64;
    let mut got = 0;
    while got < width {
        let bit = at + got;
        let word = words.get(bit / 32).copied().unwrap_or(0) as u64;
        let take = (32 - bit % 32).min(width - got);
        value |= ((word >> (bit % 32)) & ((1u64 << take) - 1)) << got;
        got += take;
    }
    value
}

/// Reads fields off words, and keeps which bits were named.
struct Reader<'a> {
    words: &'a [u32],
    known: Vec<u32>,
    out: Vec<(&'static str, u64)>,
}

impl<'a> Reader<'a> {
    fn new(words: &'a [u32], room: usize) -> Self {
        Reader { words, known: alloc::vec![0; words.len()], out: Vec::with_capacity(room) }
    }

    fn cover(&mut self, at: usize, width: usize) {
        for bit in at..at + width {
            if let Some(word) = self.known.get_mut(bit / 32) {
                *word |= 1 << (bit % 32);
            }
        }
    }

    fn read(&mut self, base: usize, fields: &[Field]) -> Result<(), (&'static str, u64)> {
        for f in fields {
            let at = base + f.bit as usize;
            let raw = extract(self.words, at, f.width as usize);
            self.cover(at, f.width as usize);
            let value = match f.kind {
                Kind::Loose => continue,
                Kind::Plain => raw,
                Kind::Among(encodings) if encodings >> raw & 1 == 0 => return Err((f.name, raw)),
                Kind::Among(_) => raw,
                Kind::Address => {
                    let value = raw << (at % 32);
                    if at % 32 + f.width as usize == 64 && !canonical(value) {
                        return Err((f.name, value));
                    }
                    value
                }
                Kind::Memory if raw & 1 != 0 || raw >> 1 >= 62 => return Err((f.name, raw)),
                Kind::Memory => raw,
            };
            self.out.push((f.name, value));
        }
        Ok(())
    }

    /// The first word with a bit set that no field covers.
    fn stray(&self) -> Option<u64> {
        self.words.iter().zip(&self.known).map(|(w, k)| (w & !k) as u64).find(|&s| s != 0)
    }
}

/// Bits 63:48 of an address repeat bit 47 (vol 6).
pub fn canonical(address: u64) -> bool {
    ((address << 16) as i64 >> 16) as u64 == address
}

const BAD_FIELD: &str = "this field has a value that is reserved";
const RESERVED: &str = "reserved bits have to be zero";

fn find(engine: u8, first: u32) -> Option<&'static Command> {
    let tables = [mi::COMMANDS, three::COMMANDS, compute::COMMANDS, copy::COMMANDS];
    tables.into_iter().flatten().find(|c| c.engines & engine != 0 && first & c.mask == c.opcode)
}

/// The words a command says it has, by its first.
pub fn length(engine: u8, first: u32) -> Option<usize> {
    Some(match find(engine, first)?.words {
        Words::One => 1,
        Words::Fixed { bits, .. } | Words::More { bits, .. } => extract(&[first], 0, bits as usize) as usize + 2,
    })
}

/// One command at the start of `words`, as `engine` (one bit) takes it.
/// `address` is where it lies.
pub fn command(engine: u8, address: u64, words: &[u32]) -> Result<Packet, Breach> {
    let breach = |name, place, rule, value| Breach { name, place, rule, address, value };
    let Some(&first) = words.first() else {
        return Err(breach("", "", "a batch ends with MI_BATCH_BUFFER_END", 0));
    };
    let Some(c) = find(engine, first) else {
        return Err(breach("", "9:12", "this engine has no such command", first as u64));
    };
    let mut length = None;
    let total = match c.words {
        Words::One => 1,
        Words::Fixed { bits, words } => {
            length = Some(bits);
            if extract(&[first], 0, bits as usize) + 2 != words as u64 {
                return Err(breach(c.name, c.place, "the command has another length", first as u64));
            }
            words as usize
        }
        Words::More { bits, least, step } => {
            length = Some(bits);
            let total = extract(&[first], 0, bits as usize) as usize + 2;
            if total < least as usize || !(total - least as usize).is_multiple_of(step as usize) {
                return Err(breach(c.name, c.place, "the command has another length", first as u64));
            }
            total
        }
    };
    let Some(words) = words.get(..total) else {
        return Err(breach(c.name, c.place, "the batch ends inside the command", first as u64));
    };
    let mut reader = Reader::new(words, c.head.len() + c.body.len() + 1);
    reader.known[0] |= c.mask;
    if let Some(bits) = length {
        reader.cover(0, bits as usize);
        reader.out.push(("DWord Length", total as u64 - 2));
    }
    let bad = |(name, value): (&'static str, u64)| breach(name, c.place, BAD_FIELD, value);
    reader.read(0, c.head).map_err(bad)?;
    reader.read(32, c.body).map_err(bad)?;
    if let Some(g) = c.group {
        let (from, every) = (g.bit as usize, g.every as usize);
        let count = if g.count == 0 { (total * 32 - from) / every } else { g.count as usize };
        for i in 0..count {
            reader.read(from + i * every, g.fields).map_err(bad)?;
        }
    }
    if let Some(stray) = reader.stray() {
        return Err(breach(c.name, c.place, RESERVED, stray));
    }
    let fields = reader.out;
    if let Some(check) = c.check {
        let view = View {
            words,
            fields: &fields,
            engine,
            #[cfg(test)]
            names: names(&[c.head, c.body, c.group.map_or(&[], |g| g.fields)]),
        };
        check(&view).map_err(|rule| breach(c.name, c.place, rule, first as u64))?;
    }
    Ok(Packet { name: c.name, address, words: words.to_vec(), fields })
}

/// A whole batch's words, one command after another, up to the end the batch
/// has itself. Nothing is followed: see [`crate::Model::step`] for that.
pub fn batch(engine: u8, address: u64, words: &[u32]) -> Result<Vec<Packet>, Breach> {
    let mut out = Vec::new();
    let mut done = 0;
    while done < words.len() {
        let packet = command(engine, address + done as u64 * 4, &words[done..])?;
        done += packet.words.len();
        let end = packet.name == "MI_BATCH_BUFFER_END";
        out.push(packet);
        if end {
            return Ok(out);
        }
    }
    command(engine, address + done as u64 * 4, &[]).map(|_| out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift: the same numbers each time.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as u32
        }
    }

    fn header(c: &Command, extra: u32) -> (u32, usize) {
        match c.words {
            Words::One => (c.opcode, 1),
            Words::Fixed { words, .. } => (c.opcode | (words as u32 - 2), words as usize),
            Words::More { least, step, bits } => {
                let total = (least as u32 + extra * step as u32).min((1 << bits) + 1);
                let total = total - (total - least as u32) % step as u32;
                (c.opcode | (total - 2), total as usize)
            }
        }
    }

    /// Words that keep the tables' own rules, so that the rules of `rules`
    /// are reached with every kind of value.
    fn fill(dice: &mut Dice, words: &mut [u32], base: usize, fields: &[Field]) {
        for f in fields {
            let width = f.width as usize;
            let any = (dice.roll() as u64) << 32 | dice.roll() as u64;
            let any = if dice.roll() & 1 == 0 { any & any >> 7 & 0xFF } else { any } & (u64::MAX >> (64 - width));
            let value = match f.kind {
                Kind::Among(e) => (any..any + 32).map(|v| v & 31).find(|v| e >> v & 1 != 0).unwrap(),
                Kind::Memory => (any >> 1) % 62 << 1,
                Kind::Address if width > 40 => any & ((1 << 35) - 1),
                _ => any,
            };
            for i in 0..width {
                let bit = base + f.bit as usize + i;
                if let Some(w) = words.get_mut(bit / 32) {
                    *w |= ((value >> i & 1) as u32) << (bit % 32);
                }
            }
        }
    }

    #[test]
    fn rules_name_only_fields_there_are_and_never_panic() {
        let mut dice = Dice(0x1234_5678_9ABC_DEF1);
        let mut kept = 0;
        for c in [mi::COMMANDS, three::COMMANDS, compute::COMMANDS, copy::COMMANDS].into_iter().flatten() {
            for round in 0..400 {
                let (first, total) = header(c, round % 5);
                let mut words = alloc::vec![0; total];
                words[0] = first;
                fill(&mut dice, &mut words, 0, c.head);
                fill(&mut dice, &mut words, 32, c.body);
                if let Some(g) = c.group {
                    let every = g.every as usize;
                    let count = if g.count == 0 { (total * 32 - g.bit as usize) / every } else { g.count as usize };
                    (0..count).for_each(|i| fill(&mut dice, &mut words, g.bit as usize + i * every, g.fields));
                }
                for engine in [RENDER, COMPUTE, COPY].into_iter().filter(|e| c.engines & e != 0) {
                    match command(engine, 0, &words) {
                        Ok(p) => {
                            assert_eq!((p.name, p.words.len()), (c.name, total));
                            kept += 1;
                        }
                        Err(b) => assert!(b.rule != RESERVED && b.rule != BAD_FIELD, "{}: {b:x?}: {words:x?}", c.name),
                    }
                }
            }
        }
        for s in state::ALL {
            for _ in 0..400 {
                let mut words = alloc::vec![0; s.words];
                fill(&mut dice, &mut words, 0, s.fields);
                if let Err(b) = s.read(0, &words) {
                    assert!(b.rule != RESERVED && b.rule != BAD_FIELD, "{b:x?}");
                }
            }
        }
        assert!(kept > 10_000, "{kept} commands kept every rule");
    }

    #[test]
    fn no_opcode_is_two_commands() {
        let tables = [mi::COMMANDS, three::COMMANDS, compute::COMMANDS, copy::COMMANDS];
        let all: Vec<&Command> = tables.into_iter().flatten().collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                let both = a.mask & b.mask;
                assert!(a.engines & b.engines == 0 || a.opcode & both != b.opcode & both, "{} and {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn random_words_give_errors_and_no_panic() {
        let mut dice = Dice(7);
        for _ in 0..200_000 {
            let mut words = [0; 24].map(|_| dice.roll());
            words[0] &= !0xF0;
            let engine = [RENDER, COMPUTE, COPY][dice.roll() as usize % 3];
            let _ = batch(engine, 0, &words);
        }
    }
}
