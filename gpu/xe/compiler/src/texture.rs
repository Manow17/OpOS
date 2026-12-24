//! Textures: samples, texels, sizes, and writes to them.
//!
//! A shader's form gives x, y, z and a layer and says nothing of the view's
//! kind; the sampler wants a line's layer second, a flat texture's third, a
//! cube's fourth, and a cube's direction with 1 as its longest side. Where the
//! constants among the four do not settle it, the kind is read from the
//! surface's own state ([`Select::kind`]). The same goes for texels of a
//! texture that may have several samples.

use crate::code::{Arg, Step, flag, test};
use crate::memory::number;
use crate::message::{BINDLESS, DATA1, SAMPLER, Slot, surface};
use crate::select::Select;
use crate::STATE_ELEMENT;
use alloc::vec::Vec;
use opos_shader::*;
use opos_xe_isa::{Num, Opcode};

const U: Num = Num::Ud;
const F: Num = Num::F;

/// The sampler's messages.
mod ask {
    pub const SAMPLE: u32 = 0;
    pub const BIAS: u32 = 1;
    pub const LEVEL: u32 = 2;
    pub const SLOPES: u32 = 4;
    pub const COMPARE: u32 = 3; // the first three again, compared
    pub const BIAS_COMPARE: u32 = 5;
    pub const LEVEL_COMPARE: u32 = 6;
    pub const TEXEL: u32 = 7;
    pub const GATHER: u32 = 8;
    pub const LEVEL_OF: u32 = 9;
    pub const SIZE: u32 = 0xa;
    pub const GATHER_COMPARE: u32 = 0x10;
    pub const SLOPES_COMPARE: u32 = 0x14;
    pub const SAMPLE_OF: u32 = 0x1c;
    pub const PACKED: u32 = 0x1d; // where a texel's samples are
}

/// What a header adds: a sampler, and the bits of its third word.
#[derive(Clone, Copy)]
struct Header {
    sampler: Arg,
    bits: u32,
}

fn offsets(offset: [i8; 3]) -> u32 {
    let four = |x: i8| x as u32 & 15;
    four(offset[0]) << 8 | four(offset[1]) << 4 | four(offset[2])
}

/// Zero of either sign.
fn zero(a: Arg) -> bool {
    a.imm().is_some_and(|b| b << 1 == 0)
}

impl Select<'_> {
    /// Asks the sampler for `count` numbers, sixteen lanes at once where the
    /// message can be so long.
    #[allow(clippy::too_many_arguments)]
    fn asked(&mut self, kind: u32, view: Arg, header: Option<Header>, asks: &[Arg], count: u8, to: &[Arg], some: Option<(u8, bool)>) {
        let mut asks = asks.to_vec();
        while asks.len() > 1 && asks.last().is_some_and(|a| a.imm() == Some(0)) {
            asks.pop();
        }
        let slopes = matches!(kind, ask::SLOPES | ask::SLOPES_COMPARE);
        let whole = self.lanes == 8 || asks.len() <= 5 && !slopes && !matches!(kind, ask::SAMPLE_OF | ask::PACKED);
        let width = if whole { self.lanes } else { 8 };
        let header = header.map(|h| {
            let to = Arg::each(self.code.group(1), 0, U);
            let from = Arg::each(self.came.header, 0, U);
            self.put(Step::new(Opcode::Mov, 8).all().to(to).from(&[from]));
            // Channels nobody asked for are not sent.
            let bits = h.bits | (0xf << count & 0xf) << 12;
            self.put(Step::new(Opcode::Mov, 1).all().to(to.skip(8)).from(&[Arg::ud(bits)]));
            let at = self.new_one(U);
            self.put(Step::new(Opcode::Shl, 1).all().to(at).from(&[h.sampler, Arg::ud(4)]));
            self.put(Step::new(Opcode::Or, 1).all().to(to.skip(12)).from(&[at, Arg::ud(1)]));
            to
        });
        for first in (0..self.lanes).step_by(width.into()) {
            let (data, size) = self.pack(&asks, width, first);
            let (src, length) = if let Some(h) = header { (Vec::from([h, data]), [1, size]) } else { (Vec::from([data]), [size, 0]) };
            let extended = self.bindless(view, SAMPLER, length[1]);
            let mode = if width == 16 { 2 } else { 1 };
            let descriptor = kind << 12 | mode << 17 | u32::from(header.is_some()) << 19 | BINDLESS;
            // An answer to eight of sixteen lanes is put where it belongs after.
            let each = width / 8;
            let got = if whole { to[0] } else { Arg::each(self.code.group(count), 0, U) };
            let mut step = Step::send(SAMPLER, width, descriptor, extended, length, count * each).first(first).to(got).from(&src);
            if let Some((flag, not)) = some {
                step = step.when(flag, not);
            }
            self.put(step);
            if !whole {
                for (k, to) in to.iter().enumerate().take(count.into()) {
                    let mut step = Step::new(Opcode::Mov, 8).first(first).to(to.from_lane(first)).from(&[got.skip(k as u16 * 32)]);
                    if let Some((flag, not)) = some {
                        step = step.when(flag, not);
                    }
                    self.put(step);
                }
            }
        }
    }

    /// A cube's direction made as long as the sampler wants it.
    fn onto_cube(&mut self, at: [Arg; 3]) -> [Arg; 3] {
        let at = at.map(|a| self.reg(a));
        let mut most = at[0].abs();
        for a in &at[1..] {
            let to = self.new(F);
            self.put(Step::new(Opcode::Sel, self.lanes).to(to).from(&[most, a.abs()]).test(test::NOT_LESS, flag::TEST));
            most = to;
        }
        let by = self.inverse(most);
        at.map(|a| self.op(Opcode::Mul, F, &[a, by]))
    }

    /// Where a sample is taken, as the sampler wants it.
    fn place(&mut self, view: Slot, at: &[Value; 4]) -> Vec<Arg> {
        let [x, y, z, layer] = at.map(|v| self.get(v).of(F));
        if zero(z) && zero(layer) {
            return Vec::from([x, y]);
        }
        if zero(z) && !zero(y) {
            return Vec::from([x, y, layer]);
        }
        let kind = self.kind(view);
        if zero(z) {
            self.compare(test::EQUAL, U, kind, Arg::ud(surface::LINE));
            return Vec::from([x, self.choose(layer, y).of(F), layer]);
        }
        let cube = self.onto_cube([x, y, z]);
        let third = if zero(layer) {
            z
        } else {
            self.compare(test::EQUAL, U, kind, Arg::ud(surface::VOLUME));
            self.choose(z, layer).of(F)
        };
        self.compare(test::EQUAL, U, kind, Arg::ud(surface::CUBE));
        let mut r: Vec<Arg> = [(cube[0], x), (cube[1], y), (cube[2], third)].map(|(a, b)| self.choose(a, b).of(F)).into();
        if !zero(layer) {
            r.push(layer);
        }
        r
    }

    /// The same for whole texels. A cube's sides count as layers.
    fn texel(&mut self, view: Slot, at: &[Value; 4]) -> [Arg; 3] {
        let [x, y, z, layer] = at.map(|v| self.get(v).of(U));
        let none = |a: Arg| a.imm() == Some(0);
        match (none(z), none(layer)) {
            (_, true) => [x, y, z],
            (true, false) if none(y) => {
                let kind = self.kind(view);
                self.compare(test::EQUAL, U, kind, Arg::ud(surface::LINE));
                [x, self.choose(layer, y), layer]
            }
            (true, false) => [x, y, layer],
            _ => {
                let side = self.binary_int(Bin::Mul, layer, Arg::ud(6)).of(U);
                [x, y, self.sum(U, side, z)]
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sample(&mut self, view: &Bound, sampler: &Bound, at: &[Value; 4], lod: &Lod, offset: [i8; 3], compare: Option<Value>, count: u8) -> Vec<Arg> {
        let (view, sampler) = (self.view(view), self.sampler(sampler));
        let mut place = self.place(view, at);
        let with = compare.map(|c| self.get(c).of(F));
        let mut asks: Vec<Arg> = with.into_iter().collect();
        let either = |plain, compared| if compare.is_some() { compared } else { plain };
        let kind = match lod {
            Lod::Auto => either(ask::SAMPLE, ask::COMPARE),
            Lod::Bias(b) => {
                asks.push(self.get(*b).of(F));
                either(ask::BIAS, ask::BIAS_COMPARE)
            }
            Lod::Exact(l) => {
                asks.push(self.get(*l).of(F));
                either(ask::LEVEL, ask::LEVEL_COMPARE)
            }
            Lod::Gradient(..) => either(ask::SLOPES, ask::SLOPES_COMPARE),
        };
        // Compared ones answer with one number.
        let some = if compare.is_some() { 1 } else { count };
        let (_, words) = self.room(count);
        if count > some {
            self.empty(&words[some.into()..]);
        }
        let mut cube = None;
        if let Lod::Gradient(x, y) = lod {
            let slopes = [x, y].map(|d| d.map(|v| self.get(v).of(F)));
            if !zero(self.get(at[2])) {
                // On a cube slopes would have to be a side's own.
                let mut asks = asks.clone();
                asks.push(self.cube_level(view, &place, slopes));
                asks.extend(&place);
                cube = Some((either(ask::LEVEL, ask::LEVEL_COMPARE), asks));
            }
            // A volume's z may be 0 and grow all the same.
            if place.len() == 2 && !slopes.iter().all(|d| zero(d[2])) {
                place.push(Arg::f(0.0));
            }
            for (i, a) in place.iter().enumerate() {
                asks.push(*a);
                if i < 3 {
                    // A layer has no slope.
                    let layer = i == 2 && !zero(self.get(at[3])) && zero(self.get(at[2]));
                    asks.extend(slopes.map(|d| if layer { Arg::f(0.0) } else { d[i] }));
                }
            }
        } else {
            asks.extend(place);
        }
        let is_cube = cube.is_some().then(|| self.kind(view));
        self.for_each_slot(&[view, sampler], &words, &mut |c, slots, some_lanes| {
            let header = Some(Header { sampler: slots[1], bits: offsets(offset) });
            let Some((level, on_cube)) = &cube else {
                return c.asked(kind, slots[0], header, &asks, some, &words, some_lanes.map(|f| (f, false)));
            };
            let is_cube = is_cube.expect("it goes with the other");
            for (by, kind, asks) in [(test::EQUAL, *level, on_cube), (test::UNEQUAL, kind, &asks)] {
                c.compare(by, U, is_cube, Arg::ud(surface::CUBE));
                let lanes = c.also(some_lanes, Some(flag::TEST));
                c.asked(kind, slots[0], header, asks, some, &words, lanes.map(|f| (f, false)));
            }
        });
        words
    }

    /// The mip whose texels are as large as these slopes on a cube's side.
    fn cube_level(&mut self, view: Slot, on: &[Arg], slopes: [[Arg; 3]; 2]) -> Arg {
        let on = [on[0], on[1], on[2]];
        let (_, size) = self.room(1);
        self.for_each_slot(&[view], &size, &mut |c, slots, some| c.asked(ask::SIZE, slots[0], None, &[Arg::ud(0)], 1, &size, some.map(|f| (f, false))));
        let longest = slopes.map(|d| {
            let d = d.map(|a| self.reg(a));
            // How the longest side grows: it is 1 or -1 on the cube.
            let mut grows = self.op(Opcode::Mul, F, &[d[2], on[2]]);
            for i in [1, 0] {
                let own = self.op(Opcode::Mul, F, &[d[i], on[i]]);
                self.compare(test::EQUAL, F, on[i].abs(), Arg::f(1.0));
                grows = self.choose(own, grows).of(F);
            }
            let mut sum = Arg::f(0.0);
            for i in 0..3 {
                let part = self.op(Opcode::Mul, F, &[on[i], grows]);
                let part = self.op(Opcode::Add, F, &[d[i], part.neg()]);
                let part = self.op(Opcode::Mul, F, &[part, part]);
                sum = self.sum(F, part, sum);
            }
            sum
        });
        let most = self.new(F);
        self.put(Step::new(Opcode::Sel, self.lanes).to(most).from(&longest).test(test::NOT_LESS, flag::TEST));
        // Half the logarithm of the square; a side is 2 long.
        let size = self.op(Opcode::Mov, F, &[size[0]]);
        let size = self.op(Opcode::Mul, F, &[size, Arg::f(0.5)]);
        let size = self.op(Opcode::Mul, F, &[size, size]);
        let most = self.op(Opcode::Mul, F, &[most, size]);
        let level = self.logarithm(most);
        self.op(Opcode::Mul, F, &[level, Arg::f(0.5)])
    }

    pub fn gather_texels(&mut self, view: &Bound, sampler: &Bound, at: &[Value; 4], channel: u8, offset: [i8; 3], compare: Option<Value>) -> Vec<Arg> {
        let (view, sampler) = (self.view(view), self.sampler(sampler));
        let mut asks: Vec<Arg> = compare.into_iter().map(|c| self.get(c).of(F)).collect();
        asks.extend(self.place(view, at));
        let (_, words) = self.room(4);
        let (kind, channel) = if compare.is_some() { (ask::GATHER_COMPARE, 0) } else { (ask::GATHER, u32::from(channel)) };
        self.for_each_slot(&[view, sampler], &words, &mut |c, slots, some| {
            let header = Some(Header { sampler: slots[1], bits: channel << 16 | offsets(offset) });
            c.asked(kind, slots[0], header, &asks, 4, &words, some.map(|f| (f, false)));
        });
        words
    }

    /// The mip as the view and the sampler allow it, and as it would be.
    pub fn lod_of(&mut self, view: &Bound, sampler: &Bound, at: &[Value; 4]) -> Vec<Arg> {
        let (view, sampler) = (self.view(view), self.sampler(sampler));
        let asks = self.place(view, at);
        let (_, words) = self.room(2);
        self.for_each_slot(&[view, sampler], &words, &mut |c, slots, some| {
            c.asked(ask::LEVEL_OF, slots[0], Some(Header { sampler: slots[1], bits: 0 }), &asks, 2, &words, some.map(|f| (f, false)));
        });
        words
    }

    pub fn fetch(&mut self, view: &Bound, at: &[Value; 4], lod: Value, sample: Value) -> Vec<Arg> {
        let slot = self.view(view);
        let [x, y, z] = self.texel(slot, at);
        let (lod, which) = (self.get(lod).of(U), self.get(sample).of(U));
        let (_, words) = self.room(4);
        // Another sample than the first: there are several. Else the surface says
        // it.
        let several = which.imm() != Some(0);
        let samples = (!several).then(|| {
            let state = self.state(4, slot);
            self.op(Opcode::And, U, &[state, Arg::ud(7 << 3)])
        });
        self.for_each_slot(&[slot], &words, &mut |c, slots, some| {
            let one = |c: &mut Self, several: bool, some: Option<(u8, bool)>| {
                if several {
                    let (_, packed) = c.room(4);
                    c.asked(ask::PACKED, slots[0], None, &[x, y, z, lod], 4, &packed, some);
                    c.asked(ask::SAMPLE_OF, slots[0], None, &[which, packed[0], packed[1], x, y, z, lod], 4, &words, some);
                } else {
                    c.asked(ask::TEXEL, slots[0], None, &[x, y, lod, z], 4, &words, some);
                }
            };
            let Some(samples) = samples else { return one(c, several, some.map(|f| (f, false))) };
            for (by, several) in [(test::EQUAL, false), (test::UNEQUAL, true)] {
                c.compare(by, U, samples, Arg::ud(0));
                let some = c.also(some, Some(flag::TEST));
                one(c, several, some.map(|f| (f, false)));
            }
        });
        words
    }

    /// Width, height, depth or layers, mips.
    pub fn size(&mut self, view: &Bound, lod: Value) -> Vec<Arg> {
        let slot = self.view(view);
        let lod = self.get(lod).of(U);
        let (_, words) = self.room(4);
        // The answers are wrong where lanes side by side ask for different mips
        // (14H:24).
        self.for_each_slot(&[slot, Slot::number(lod)], &words, &mut |c, at, some| {
            c.asked(ask::SIZE, at[0], None, &[at[1]], 4, &words, some.map(|f| (f, false)));
        });
        let kind = self.kind(slot);
        // A line's layers come second.
        let lines = self.op(Opcode::Mov, U, &[words[1]]);
        let one = self.op(Opcode::Mov, U, &[words[1]]);
        self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(U)).from(&[one, Arg::ud(1)]).test(test::GREATER, flag::TEST));
        self.into_when(flag::TEST, false, one, Opcode::Mov, &[Arg::ud(1)]);
        self.compare(test::EQUAL, U, kind, Arg::ud(surface::LINE));
        let (height, depth) = (self.choose(one, words[1]), self.choose(lines, words[2]));
        // Of a buffer it is bytes, and only them.
        let bytes = self.state(STATE_ELEMENT, slot);
        let bytes = self.op(Opcode::Shr, U, &[bytes, Arg::ud(6)]);
        let bytes = self.op(Opcode::And, U, &[bytes, Arg::ud(0xfff)]);
        let count = self.binary_int(Bin::DivU, words[0], bytes);
        self.compare(test::EQUAL, U, kind, Arg::ud(surface::BUFFER));
        let count = self.choose(count, words[0]);
        let rest = [height, depth, words[3]].map(|a| self.choose(Arg::ud(0), a));
        Vec::from([count, rest[0], rest[1], rest[2]])
    }

    pub fn write(&mut self, view: &Bound, at: &[Value; 4], values: &[Value; 4]) {
        let slot = self.view(view);
        let at = self.texel(slot, at);
        let values = values.map(|v| self.get(v).of(U));
        self.typed(slot, 0xd, 0, &at, &values, None);
    }

    pub fn atomic_texel(&mut self, op: AtomicOp, view: &Bound, at: &[Value; 4], value: Value, compare: Option<Value>) -> Vec<Arg> {
        let slot = self.view(view);
        let at = self.texel(slot, at);
        let data: Vec<Arg> = compare.into_iter().chain([value]).map(|v| self.get(v).of(U)).collect();
        let (_, words) = self.room(1);
        self.empty(&words);
        self.typed(slot, 6, number(op), &at, &data, Some(words[0]));
        words
    }

    /// A message to texels, for eight lanes at a time.
    fn typed(&mut self, slot: Slot, kind: u32, how: u32, at: &[Arg], data: &[Arg], to: Option<Arg>) {
        let alive = self.alive();
        let got: Vec<Arg> = to.into_iter().collect();
        self.for_each_slot(&[slot], &got, &mut |c, slots, some| {
            let some = c.also(some, alive);
            c.eights(|c, first| {
                let (at, size) = c.pack(at, 8, first);
                let (data, second) = c.pack(data, 8, first);
                let extended = c.bindless(slots[0], DATA1, second);
                let half = u32::from(first / 8);
                let how = if to.is_some() { 1 << 13 | half << 12 | how << 8 } else { (1 + half) << 12 };
                let step = Step::send(DATA1, 8, kind << 14 | how | BINDLESS, extended, [size, second], u8::from(to.is_some()));
                let step = step.first(first).from(&[at, data]).within(some).lasting();
                c.put(if let Some(to) = to { step.to(to.from_lane(first)) } else { step });
            });
        });
    }
}
