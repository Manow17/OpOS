//! The data ports: memory by the word, by the block and by the texel, and
//! atomics.

use super::{Message, Seat, World};
use crate::state::format::{read_raw, typed};
use crate::state::surface::{Kind, Surface, bits, extent};
use opos_gputypes::{Error, Format};

/// A message's shared function.
const CONSTANTS: u8 = 9;
const FIRST: u8 = 10;

/// What a message's offsets count from.
enum Space {
    Shared,
    /// From a base, up to an offset.
    Memory { base: u64, end: u64 },
    /// Whole addresses.
    Everything,
    Nothing,
}

/// Where a number lies.
#[derive(Clone, Copy)]
enum Spot {
    Shared(usize),
    Memory(u64),
}

/// Numbers of a texel or a word, each four bytes.
type Four = [u32; 4];

impl World<'_> {
    pub(super) fn data(&self, m: &mut Message, unit: u8, seat: &mut Seat) -> Result<(), Error> {
        let kind = m.bits(18, 14);
        if unit != FIRST && m.bits(29, 29) == 1 || unit == FIRST && kind & 16 == 0 && m.bits(29, 29) == 1 {
            return Err(Error::Unsupported); // offsets of 16 bits
        }
        match (unit, kind) {
            (FIRST, 16..) => self.scratch(m, seat),
            (CONSTANTS | FIRST, 0 | 1) => self.block(m, seat, kind == 1, false),
            (FIRST, 8) => self.block(m, seat, false, true),
            (CONSTANTS | FIRST, 3) | (FIRST, 4 | 0xb | 0xc) => self.scattered(m, seat, kind),
            (FIRST, 7) => fence(m),
            (CONSTANTS | FIRST, _) => Err(Error::Unsupported),
            (_, 1 | 9) => self.untyped(m, seat, kind == 9, false),
            (_, 0x11 | 0x19) => self.untyped(m, seat, kind == 0x19, true),
            (_, 5 | 0xd) => self.typed(m, kind == 0xd),
            (_, 6) => self.typed_atomic(m),
            (_, 2 | 3 | 0x1b | 0x1c) => self.atomic(m, seat, kind),
            (_, 0x12 | 0x1d) => self.long_atomic(m, seat, kind),
            (_, 0x10 | 0x1a) => self.long_scattered(m, seat, kind == 0x1a),
            (_, 0x14 | 0x15) => self.long_block(m, seat, kind == 0x15),
            _ => Err(Error::Unsupported),
        }
    }

    /// What the binding table index means for a message without a type.
    fn space(&self, m: &Message) -> Result<Space, Error> {
        Ok(match m.bits(7, 0) {
            254 => Space::Shared,
            253 | 255 => {
                let buffer = if m.header() { u64::from(m.word(5) & !1023) } else { 0 };
                Space::Memory { base: self.bases.general + buffer, end: self.bases.general_size.saturating_sub(buffer) }
            }
            _ => {
                let surface = self.surface(m)?;
                match surface.kind {
                    Kind::Null => Space::Nothing,
                    Kind::Buffer if surface.format == Format::Unknown && surface.pitch == 1 => {
                        if surface.base % 4 != 0 || surface.size[0] % 4 != 0 {
                            return Err(Error::Invalid("a raw buffer that is not whole words"));
                        }
                        Space::Memory { base: surface.base, end: surface.size[0].into() }
                    }
                    _ => return Err(Error::Invalid("bytes of a surface that is no raw buffer")),
                }
            }
        })
    }

    /// Reads or writes a block of whole registers' halves: a constant's.
    fn block(&self, m: &mut Message, seat: &mut Seat, by_bytes: bool, write: bool) -> Result<(), Error> {
        if !m.header() {
            return Err(Error::Invalid("a block's message without its header"));
        }
        let (words, first) = match m.bits(10, 8) {
            0 => (4, 0),
            1 => (4, 4),
            2 => (8, 0),
            3 => (16, 0),
            4 => (32, 0),
            _ => return Err(Error::Invalid("a block of a reserved size")),
        };
        let registers = usize::div_ceil(words, 8);
        m.expect(if write { 1 + registers } else { 1 }, if write { 0 } else { registers })?;
        let space = self.space(m)?;
        let offset = u64::from(m.word(2)) * if by_bytes { 1 } else { 16 };
        self.words(m, seat, &space, offset, words, first, write, |_| true)
    }

    /// Words one after another, from the message's or the answer's `first` on.
    #[allow(clippy::too_many_arguments)]
    fn words(&self, m: &mut Message, seat: &mut Seat, space: &Space, offset: u64, words: usize, first: usize, write: bool, runs: impl Fn(usize) -> bool) -> Result<(), Error> {
        if offset % 4 != 0 {
            return Err(Error::Invalid("a block that does not start on a word"));
        }
        for n in (0..words).filter(|n| runs(*n)) {
            let spot = space.spot(offset.wrapping_add(n as u64 * 4), 4, seat);
            if write {
                let value = m.word(8 + first + n);
                self.save(seat, spot, &value.to_le_bytes());
            } else {
                let value = self.load(seat, spot);
                m.give_word(first + n, value);
            }
        }
        Ok(())
    }

    /// Whole registers of scratch memory: the offset is in the descriptor.
    fn scratch(&self, m: &mut Message, seat: &mut Seat) -> Result<(), Error> {
        if !m.header() {
            return Err(Error::Invalid("a block's message without its header"));
        }
        let write = m.bits(17, 17) == 1;
        let registers = 1 << m.bits(13, 12);
        m.expect(if write { 1 + registers } else { 1 }, if write { 0 } else { registers })?;
        let base = self.bases.general + u64::from(m.word(5) & !1023);
        let space = Space::Memory { base, end: 1024 << bits(m.word(3), 3, 0) };
        let live = if m.live >> 8 == 0 { m.live | m.live << 8 } else { m.live };
        self.words(m, seat, &space, u64::from(m.bits(11, 0)) * 32, registers * 8, 0, write, |n| live >> (n % 16) & 1 == 1)
    }

    /// One number of 1, 2 or 4 bytes a slot, each in a word of its own.
    fn scattered(&self, m: &mut Message, seat: &mut Seat, kind: u32) -> Result<(), Error> {
        let write = kind >= 0xb;
        let wide = 1 + m.bits(8, 8) as usize;
        let head = usize::from(m.header());
        let by_words = matches!(kind, 3 | 0xb);
        if by_words && m.bits(9, 9) == 0 {
            return Err(Error::Invalid("words scattered without bit 9"));
        }
        let size = match m.bits(11, 10) {
            _ if by_words => 4,
            n @ 0..=2 => 1 << n,
            _ => return Err(Error::Invalid("numbers of a reserved size")),
        };
        m.expect(head + if write { 2 * wide } else { wide }, if write { 0 } else { wide })?;
        let space = self.space(m)?;
        let start = if m.header() { m.word(2) } else { 0 };
        let unit = if by_words { 4 } else { 1 };
        for slot in m.slots().filter(|s| *s < 8 * wide) {
            let at = u64::from(m.word(head * 8 + slot).wrapping_add(start)) * unit;
            let spot = space.spot(at, size, seat);
            if write {
                let value = m.word((head + wide) * 8 + slot).to_le_bytes();
                self.save(seat, spot, &value[..size as usize]);
            } else {
                let mut value = [0; 4];
                self.fetch(seat, spot, &mut value[..size as usize]);
                m.give_word(slot, u32::from_le_bytes(value));
            }
        }
        Ok(())
    }

    /// Up to four words a slot, the channels one after another.
    fn untyped(&self, m: &mut Message, seat: &mut Seat, write: bool, long: bool) -> Result<(), Error> {
        let wide = match m.bits(13, 12) {
            1 => 2,
            2 => 1,
            _ => return Err(Error::Invalid("a message with a reserved number of slots")),
        };
        let head = usize::from(m.header());
        let there = !m.bits(11, 8) & 15;
        let channels = there.count_ones() as usize;
        if channels == 0 {
            return Err(Error::Invalid("a message without a channel"));
        }
        let places = wide * (1 + usize::from(long));
        m.expect(head + places + if write { channels * wide } else { 0 }, if write { 0 } else { channels * wide })?;
        let space = if long { long_space(m, head, wide)? } else { self.space(m)? };
        for slot in m.slots().filter(|s| *s < 8 * wide) {
            let at = place(m, head, slot, long);
            if at % 4 != 0 {
                return Err(Error::Invalid("a word's address between words"));
            }
            for (n, channel) in (0..4).filter(|c| there >> c & 1 == 1).enumerate() {
                let spot = space.spot(at.wrapping_add(channel * 4), 4, seat);
                if write {
                    let value = m.word((head + places + n * wide) * 8 + slot);
                    self.save(seat, spot, &value.to_le_bytes());
                } else {
                    let value = self.load(seat, spot);
                    m.give_word(n * wide * 8 + slot, value);
                }
            }
        }
        Ok(())
    }

    /// One, two or four numbers of 1, 4 or 8 bytes a slot, by whole addresses.
    fn long_scattered(&self, m: &mut Message, seat: &mut Seat, write: bool) -> Result<(), Error> {
        let wide = 1 + m.bits(12, 12) as usize;
        let count = 1usize << m.bits(11, 10);
        let size = match m.bits(9, 8) {
            0 => 1,
            1 => 4,
            2 => 8,
            _ => return Err(Error::Invalid("numbers of a reserved size")),
        };
        // Bytes come up to four in one word, the others each in their own.
        let (parts, each) = if size == 1 { (1, count) } else { (count, size) };
        if count == 8 || each > 8 {
            return Err(Error::Invalid("too many numbers for a slot"));
        }
        let registers = parts * wide * each.div_ceil(4);
        m.expect(2 * wide + if write { registers } else { 0 }, if write { 0 } else { registers })?;
        let space = long_space(m, 0, wide)?;
        let words = each.div_ceil(4);
        for slot in m.slots().filter(|s| *s < 8 * wide) {
            let at = place(m, 0, slot, true);
            if size > 1 && at % size as u64 != 0 {
                return Err(Error::Invalid("a number's address inside another"));
            }
            for part in 0..parts {
                let spot = space.spot(at.wrapping_add((part * each) as u64), each as u64, seat);
                let start = part * wide * words * 8 + slot * words;
                let mut value = [0; 8];
                if write {
                    for (n, to) in value.chunks_exact_mut(4).enumerate().take(words) {
                        to.copy_from_slice(&m.word(2 * wide * 8 + start + n).to_le_bytes());
                    }
                    self.save(seat, spot, &value[..each]);
                } else {
                    self.fetch(seat, spot, &mut value[..each]);
                    for (n, from) in value.as_chunks().0.iter().enumerate().take(words) {
                        m.give_word(start + n, u32::from_le_bytes(*from));
                    }
                }
            }
        }
        Ok(())
    }

    /// Whole registers' halves by a whole address.
    fn long_block(&self, m: &mut Message, seat: &mut Seat, write: bool) -> Result<(), Error> {
        if m.bits(12, 11) != 0 {
            return Err(Error::Unsupported);
        }
        let (words, first) = match m.bits(10, 8) {
            0 => (4, 0),
            1 => (4, 4),
            2 => (8, 0),
            3 => (16, 0),
            4 => (32, 0),
            _ => return Err(Error::Invalid("a block of a reserved size")),
        };
        let registers = usize::div_ceil(words, 8);
        m.expect(if write { 1 + registers } else { 1 }, if write { 0 } else { registers })?;
        let at = u64::from(m.word(0)) | u64::from(m.word(1)) << 32;
        self.words(m, seat, &long_space(m, 0, 0)?, at, words, first, write, |_| true)
    }

    /// Texels.
    fn typed(&self, m: &mut Message, write: bool) -> Result<(), Error> {
        let there = !m.bits(11, 8) & 15;
        let channels = there.count_ones() as usize;
        let head = usize::from(m.header());
        let answers = if write { 0 } else { channels };
        let places = m.length.checked_sub(head + if write { channels } else { 0 }).filter(|n| (1..=4).contains(n));
        let places = places.ok_or(Error::Invalid("a texel's message of a wrong length"))?;
        if channels == 0 || m.answers() != answers {
            return Err(Error::Invalid("an answer of another length than its kind has"));
        }
        let surface = self.surface(m)?;
        if surface.kind != Kind::Null {
            let able = typed(surface.format);
            if !(if write { able.1 } else { able.0 }) {
                return Err(Error::Invalid("a texel of a format no data port knows"));
            }
        }
        let size = surface.bytes() as usize;
        for slot in m.slots().filter(|s| *s < 8) {
            let at = texel(m, &surface, head, places, slot);
            let mut bytes = [0; 16];
            let bytes = &mut bytes[..size];
            if write {
                let mut value: Four = [0; 4];
                let mut given = 0;
                for (n, channel) in (0..4).filter(|c| there >> c & 1 == 1).enumerate() {
                    let to = surface.swizzle[channel] as usize;
                    if to < 4 && given >> to & 1 == 0 {
                        value[to] = m.word((head + places + n) * 8 + slot);
                        given |= 1 << to;
                    }
                }
                let Some(at) = at else { continue };
                if given != 15 {
                    // The channels left out keep what they have.
                    self.memory.read(at, bytes);
                    let old = opos_texture::load(surface.format, bytes);
                    for channel in (0..4).filter(|c| given >> c & 1 == 0) {
                        value[channel] = old[channel];
                    }
                }
                opos_texture::store(surface.format, value, bytes);
                self.memory.write(at, bytes);
            } else {
                if let Some(at) = at {
                    self.memory.read(at, bytes);
                }
                let value = match surface.kind {
                    Kind::Null => [0; 4],
                    _ if read_raw(surface.format) => {
                        let mut word = [0; 4];
                        word[..size].copy_from_slice(bytes);
                        [u32::from_le_bytes(word), 0, 0, 1]
                    }
                    _ => {
                        let texel = opos_texture::load(surface.format, bytes);
                        surface.swizzle.map(|from| super::sampler::channel(surface.format, &texel, from))
                    }
                };
                for (n, channel) in (0..4).filter(|c| there >> c & 1 == 1).enumerate() {
                    m.give_word(n * 8 + slot, value[channel]);
                }
            }
        }
        Ok(())
    }

    fn typed_atomic(&self, m: &mut Message) -> Result<(), Error> {
        let op = m.bits(11, 8);
        let answers = m.bits(13, 13) as usize;
        let head = usize::from(m.header());
        let places = m.length.checked_sub(head + sources(op)).filter(|n| (1..=4).contains(n));
        let places = places.ok_or(Error::Invalid("a texel's message of a wrong length"))?;
        if m.answers() != answers {
            return Err(Error::Invalid("an answer of another length than its kind has"));
        }
        let surface = self.surface(m)?;
        if surface.kind != Kind::Null && !matches!(surface.format, Format::R32Uint | Format::R32Sint) {
            return Err(Error::Invalid("an atomic on texels that are no whole number of 32 bits"));
        }
        for slot in m.slots().filter(|s| *s < 8) {
            let at = texel(m, &surface, head, places, slot);
            let source = |n: usize| u64::from(m.word((head + places + n) * 8 + slot));
            let given = [if sources(op) > 0 { source(0) } else { 0 }, if sources(op) > 1 { source(1) } else { 0 }];
            let was = at.map_or(0, |at| self.memory.swap(at, 4, |old| whole(op, old, given, 4)));
            if answers == 1 {
                m.give_word(slot, before(op, was, 4) as u32);
            }
        }
        Ok(())
    }

    /// Atomics on words and halves of them, whole numbers and floats.
    fn atomic(&self, m: &mut Message, seat: &mut Seat, kind: u32) -> Result<(), Error> {
        // Here, unlike everywhere else, a set bit means the fewer slots.
        let wide = 2 - m.bits(12, 12) as usize;
        let float = kind >= 0x1b;
        let size = if matches!(kind, 3 | 0x1c) { 2 } else { 4 };
        self.change(m, seat, Change { wide, float, size, long: false })
    }

    fn long_atomic(&self, m: &mut Message, seat: &mut Seat, kind: u32) -> Result<(), Error> {
        let float = kind == 0x1d;
        let eight = if float { m.bits(11, 11) == 1 } else { m.bits(12, 12) == 1 };
        if float && (eight || m.bits(12, 12) == 1) {
            return Err(Error::Unsupported);
        }
        self.change(m, seat, Change { wide: 1, float, size: if eight { 8 } else { 4 }, long: true })
    }

    fn change(&self, m: &mut Message, seat: &mut Seat, c: Change) -> Result<(), Error> {
        let op = if c.float { m.bits(10, 8) } else { m.bits(11, 8) };
        let count = match op {
            1 | 2 if c.float => 1,
            3 if c.float => 2,
            _ if c.float => return Err(Error::Invalid("an atomic of a reserved kind")),
            _ => sources(op),
        };
        if op == 0 && !c.float {
            return Err(Error::Unsupported); // two numbers at once
        }
        let head = usize::from(m.header());
        let places = c.wide * (1 + usize::from(c.long));
        let words = c.size.div_ceil(4);
        let answers = m.bits(13, 13) as usize * c.wide * words;
        m.expect(head + places + count * c.wide * words, answers)?;
        let space = if c.long { long_space(m, head, c.wide)? } else { self.space(m)? };
        for slot in m.slots().filter(|s| *s < 8 * c.wide) {
            let at = place(m, head, slot, c.long);
            if at % c.size as u64 != 0 {
                return Err(Error::Invalid("an atomic between two numbers"));
            }
            let mut given = [0; 2];
            for (n, to) in given.iter_mut().enumerate().take(count) {
                let start = (head + places + n * c.wide * words) * 8 + slot * words;
                *to = (0..words).map(|w| u64::from(m.word(start + w)) << (32 * w)).sum();
            }
            let new = |old: u64| match c.float {
                true if c.size == 4 => u64::from(single(op, old as u32, given.map(|g| g as u32))),
                true => u64::from(half(op, old as u16, given.map(|g| g as u16))),
                false => whole(op, old, given, c.size),
            };
            let was = match space.spot(at, c.size as u64, seat) {
                None => 0,
                Some(Spot::Memory(at)) => self.memory.swap(at, c.size, new),
                Some(Spot::Shared(at)) => {
                    let mut bytes = [0; 8];
                    let shared = &mut seat.shared[at..at + c.size];
                    bytes[..c.size].copy_from_slice(shared);
                    let old = u64::from_le_bytes(bytes);
                    shared.copy_from_slice(&new(old).to_le_bytes()[..c.size]);
                    old
                }
            };
            if answers != 0 {
                let was = if c.float { was } else { before(op, was, c.size) };
                for w in 0..words {
                    m.give_word(slot * words + w, (was >> (32 * w)) as u32);
                }
            }
        }
        Ok(())
    }

    fn fetch(&self, seat: &Seat, spot: Option<Spot>, out: &mut [u8]) {
        match spot {
            Some(Spot::Memory(at)) => self.memory.read(at, out),
            Some(Spot::Shared(at)) => out.copy_from_slice(&seat.shared[at..at + out.len()]),
            None => out.fill(0),
        }
    }

    fn load(&self, seat: &Seat, spot: Option<Spot>) -> u32 {
        let mut bytes = [0; 4];
        self.fetch(seat, spot, &mut bytes);
        u32::from_le_bytes(bytes)
    }

    fn save(&self, seat: &mut Seat, spot: Option<Spot>, bytes: &[u8]) {
        match spot {
            Some(Spot::Memory(at)) => self.memory.write(at, bytes),
            Some(Spot::Shared(at)) => seat.shared[at..at + bytes.len()].copy_from_slice(bytes),
            None => {}
        }
    }
}

/// How an atomic's message lies.
struct Change {
    wide: usize, // eights of slots
    float: bool,
    size: usize,
    long: bool,
}

impl Space {
    /// None where the memory ends before it.
    fn spot(&self, offset: u64, size: u64, seat: &Seat) -> Option<Spot> {
        let within = |end: u64| offset.checked_add(size).is_some_and(|last| last <= end);
        match *self {
            Space::Nothing => None,
            // The bits above the 48 repeat the last of them; what lies
            // elsewhere is outside (9:605).
            Space::Everything => ((offset as i64) << 16 >> 16 == offset as i64).then_some(Spot::Memory(offset)),
            Space::Shared => within(seat.shared.len() as u64).then_some(Spot::Shared(offset as usize)),
            Space::Memory { base, end } => within(end).then_some(Spot::Memory(base.wrapping_add(offset))),
        }
    }
}

/// For slots with whole addresses behind `head` registers. The chip takes the
/// upper half of one for all (14H:11).
fn long_space(m: &Message, head: usize, wide: usize) -> Result<Space, Error> {
    let mut halves = m.slots().filter(|s| *s < 8 * wide).map(|s| m.word(head * 8 + s * 2 + 1));
    if halves.next().is_some_and(|first| halves.any(|h| h != first)) {
        return Err(Error::Invalid("whole addresses in two regions of 4 GiB"));
    }
    if m.header() && !matches!(m.bits(18, 14), 0x14 | 0x15) {
        return Err(Error::Invalid("whole addresses and a header"));
    }
    match m.bits(7, 0) {
        253 | 255 => Ok(Space::Everything),
        _ => Err(Error::Invalid("whole addresses in a surface")),
    }
}

/// A slot's address or offset.
fn place(m: &Message, head: usize, slot: usize, long: bool) -> u64 {
    match long {
        true => u64::from(m.word(head * 8 + slot * 2)) | u64::from(m.word(head * 8 + slot * 2 + 1)) << 32,
        false => m.word(head * 8 + slot).into(),
    }
}

/// The address of the texel a slot names, if the surface has it.
fn texel(m: &Message, s: &Surface, head: usize, places: usize, slot: usize) -> Option<u64> {
    let at = |n: usize| if n < places { m.word((head + n) * 8 + slot) } else { 0 };
    let [u, v, r, lod] = [at(0), at(1), at(2), at(3)];
    if s.kind == Kind::Null {
        return None;
    }
    if s.kind == Kind::Buffer {
        return (u < s.size[0]).then(|| s.address([u, 0], 0, 0, 0));
    }
    let mip = s.first_mip.checked_add(lod)?;
    let size = s.size.map(|side| extent(side, mip));
    let (y, slice) = match s.kind {
        Kind::D1 => (0, if s.array { v } else { 0 }),
        Kind::D2 if !s.array => (v, 0),
        _ => (v, r),
    };
    let height = if s.kind == Kind::D1 { 1 } else { size[1] };
    // Of a surface with depth the extent says how many depths are reached.
    let slices = match s.kind {
        Kind::D3 => s.extent.min(size[2].saturating_sub(s.first_layer)),
        _ => s.layers,
    };
    (lod <= s.mip && u < size[0] && y < height && slice < slices).then(|| s.address([u, y], s.first_layer + slice, mip, 0))
}

fn fence(m: &Message) -> Result<(), Error> {
    // One thread's messages are done in their order as they come.
    m.expect(1, 1).or_else(|_| m.expect(1, 0))
}

/// How many numbers an atomic takes beside memory's.
fn sources(op: u32) -> usize {
    match op {
        5 | 6 | 15 => 0,
        14 => 2,
        0 => 4,
        _ => 1,
    }
}

/// What an atomic on `size` bytes leaves.
fn whole(op: u32, old: u64, [a, b]: [u64; 2], size: usize) -> u64 {
    let up = 64 - 8 * size as u32;
    let mask = u64::MAX >> up;
    let signed = |v: u64| (v << up) as i64;
    let (a, b) = (a & mask, b & mask);
    match op {
        1 => old & a,
        2 => old | a,
        3 => old ^ a,
        4 => a,
        5 => old.wrapping_add(1),
        6 | 15 => old.wrapping_sub(1),
        7 => old.wrapping_add(a),
        8 => old.wrapping_sub(a),
        9 => a.wrapping_sub(old),
        10 => if signed(old) > signed(a) { old } else { a },
        11 => if signed(old) < signed(a) { old } else { a },
        12 => old.max(a),
        13 => old.min(a),
        // 14: compared with the first, replaced by the second.
        _ => if old == a { b } else { old },
    }
}

/// What an atomic gives back: what was there, but the count after one that
/// counts down first.
fn before(op: u32, was: u64, size: usize) -> u64 {
    if op == 15 { was.wrapping_sub(1) & u64::MAX >> (64 - 8 * size) } else { was }
}

fn single(op: u32, old: u32, [a, b]: [u32; 2]) -> u32 {
    let (x, y) = (f32::from_bits(old), f32::from_bits(a));
    match op {
        1 => x.max(y).to_bits(),
        2 => x.min(y).to_bits(),
        _ => if x == y { b } else { old },
    }
}

fn half(op: u32, old: u16, [a, b]: [u16; 2]) -> u16 {
    let wide = |h: u16| {
        let (sign, bits) = (if h >> 15 == 1 { -1.0 } else { 1.0 }, i32::from(h & 0x7fff));
        // In their order, that of the numbers; not the numbers themselves.
        if bits > 0x7c00 { f32::NAN } else { sign * bits as f32 }
    };
    let (x, y) = (wide(old), wide(a));
    match op {
        1 => if x.is_nan() || y > x { a } else { old },
        2 => if x.is_nan() || y < x { a } else { old },
        _ => if x == y { b } else { old },
    }
}
