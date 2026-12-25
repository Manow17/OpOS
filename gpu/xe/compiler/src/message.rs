//! What memory, texture and output messages share: where a view is, lanes that
//! want different ones, and fences.

use crate::code::{Arg, Line, Step, flag, test};
use crate::select::{Known, Select};
use crate::{HEAPS, ROOT_SAMPLERS, ROOT_VIEWS, USES_WRITES};
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_shader::*;
use opos_xe_isa::{Desc, Num, Opcode, sync};

// The units, as the manual numbers them.
pub const SAMPLER: u8 = 2;
pub const GATEWAY: u8 = 3;
pub const RENDER: u8 = 5;
pub const URB: u8 = 6;
pub const SPAWNER: u8 = 7;
pub const DATA0: u8 = 0xa;
pub const DATA1: u8 = 0xc;

// Places a data message names instead of one in a table.
pub const BINDLESS: u32 = 252;
pub const STATELESS: u32 = 253;
pub const SHARED: u32 = 254;

/// The first words of a surface's state: its kind.
pub mod surface {
    pub const LINE: u32 = 0;
    pub const VOLUME: u32 = 2;
    pub const CUBE: u32 = 3;
    pub const BUFFER: u32 = 4;
}

const U: Num = Num::Ud;

/// The place of a view or sampler, and whether the lanes differ in it.
#[derive(Clone, Copy)]
pub struct Slot {
    pub at: Arg,
    pub varies: bool,
    /// The lanes choose it, though all the same.
    chosen: bool,
    /// The first of its table: what is named where no lane runs, as after a
    /// loop that all have left for good.
    table: Arg,
}

impl Slot {
    /// Not a place but another number that lanes of one message have to share.
    pub fn number(at: Arg) -> Slot {
        Slot { at, varies: at.is_each(), chosen: at.is_each(), table: Arg::ud(0) }
    }
}

impl Select<'_> {
    /// Copies numbers into registers one after another, for `width` lanes from
    /// `first` on.
    pub fn gather_for(&mut self, to: Arg, words: &[Arg], width: u8, first: u8) {
        for (i, a) in words.iter().enumerate() {
            let to = to.skip(i as u16 * u16::from(width) * 4).of(U);
            self.put(Step::new(Opcode::Mov, width).first(first).to(to).from(&[a.of(U).from_lane(first)]));
        }
    }

    pub fn gather(&mut self, to: Arg, words: &[Arg]) {
        self.gather_for(to, words, self.lanes, 0);
    }

    /// A message's numbers in a row, and how many registers they are. One alone
    /// is sent from where it is.
    pub fn pack(&mut self, words: &[Arg], width: u8, first: u8) -> (Arg, u8) {
        let size = words.len() as u8 * (width / 8);
        if let [a] = words && a.is_each() {
            return (a.of(U).from_lane(first), size);
        }
        let to = Arg::each(self.code.group(size), 0, U);
        self.gather_for(to, words, width, first);
        (to, size)
    }

    /// Room for `count` numbers a lane, one after another.
    pub fn room(&mut self, count: u8) -> (Arg, Vec<Arg>) {
        let each = self.lanes / 8;
        let to = Arg::each(self.code.group(count * each), 0, U);
        (to, (0..count).map(|k| to.skip(u16::from(k * each) * 32)).collect())
    }

    /// Zeros where a message may leave some lanes out.
    pub fn empty(&mut self, words: &[Arg]) {
        for &w in words {
            self.into(w, Opcode::Mov, &[Arg::ud(0)]);
        }
    }

    /// The lanes of both flags.
    pub fn also(&mut self, a: Option<u8>, b: Option<u8>) -> Option<u8> {
        let (Some(x), Some(y)) = (a, b) else { return a.or(b) };
        // Only the first operand may be a flag.
        let other = self.new_one(Num::Uw);
        self.put(Step::new(Opcode::Mov, 1).all().to(other).from(&[Arg::flag(y)]));
        self.put(Step::new(Opcode::And, 1).all().to(Arg::flag(flag::BOTH)).from(&[Arg::flag(x), other]));
        Some(flag::BOTH)
    }

    // ------------------------------------------------ views and samplers ----

    /// Where a table begins, counted from HEAPS: it lies in a bound heap, which
    /// a word of its own places.
    fn table(&mut self, table: u32, heap: u32) -> Arg {
        let what = Known::Table(table, heap);
        if let Some([at, _]) = self.known(what) {
            return at;
        }
        let at = self.new_one(U);
        self.put(Step::new(Opcode::Add, 1).all().to(at).from(&[self.came.root(table), self.came.root(heap)]));
        self.known.push((what, [at, Arg::ud(0)]));
        at
    }

    pub fn view(&mut self, b: &Bound) -> Slot {
        self.slot(b, ROOT_VIEWS)
    }

    pub fn sampler(&mut self, b: &Bound) -> Slot {
        self.slot(b, ROOT_SAMPLERS)
    }

    fn slot(&mut self, b: &Bound, heap: u32) -> Slot {
        let index = self.get(b.index).of(U);
        let what = Known::Slot(heap, b.table, index, b.varies);
        if let Some([at, _]) = self.known(what) {
            let table = self.table(b.table, heap);
            return Slot { at, varies: b.varies && at.is_each(), chosen: index.is_each(), table };
        }
        let table = self.table(b.table, heap);
        let slot = if !index.is_each() {
            if index.imm() == Some(0) {
                return Slot { at: table, varies: false, chosen: false, table };
            }
            let at = self.new_one(U);
            self.put(Step::new(Opcode::Add, 1).all().to(at).from(&[table, index]));
            Slot { at, varies: false, chosen: false, table }
        } else {
            let at = self.op(Opcode::Add, U, &[index, table]);
            // All lanes that run have the same: the greatest is any of them.
            let at = if b.varies { at } else { self.greatest(at, table, None) };
            Slot { at, varies: b.varies, chosen: true, table }
        };
        if !self.changes(index) {
            self.known.push((what, [slot.at, Arg::ud(0)]));
        }
        slot
    }

    /// The greatest number of the lanes that run, or of a flag's among them;
    /// none is less than `least`.
    fn greatest(&mut self, a: Arg, least: Arg, only: Option<u8>) -> Arg {
        let all = self.new(U);
        self.put(Step::new(Opcode::Mov, self.lanes).all().to(all).from(&[least]));
        self.put(Step::new(Opcode::Mov, self.lanes).to(all).from(&[a]).within(only));
        let mut from = all;
        let mut lanes = self.lanes / 2;
        while lanes > 0 {
            let to = self.new_one(U);
            let row = |a: Arg| if lanes == 1 { a.region(0, 1, 0) } else { a.region(lanes, lanes, 1) };
            let far = from.skip(u16::from(lanes) * 4);
            self.put(Step::new(Opcode::Sel, lanes).all().to(to.region(8, 8, 1)).from(&[row(from), row(far)]).test(test::NOT_LESS, flag::TEST));
            (from, lanes) = (to, lanes / 2);
        }
        from
    }

    /// Does `f` with the places of these views and samplers, which it gets as
    /// one number each. Where lanes differ it runs once for each combination,
    /// for the lanes of the flag it is given. `got` is what it fills. Pixel
    /// and vertex threads run in pairs, whose messages are sent as one and have
    /// to name one place (9:523): not where lanes have chosen it.
    pub fn for_each_slot(&mut self, slots: &[Slot], got: &[Arg], f: &mut dyn FnMut(&mut Self, &[Arg], Option<u8>)) {
        let lanes = self.lanes;
        if slots.iter().all(|s| !s.varies) {
            let at: Vec<Arg> = slots.iter().map(|s| s.at).collect();
            self.alone = slots.iter().any(|s| s.chosen);
            f(self, &at, None);
            self.alone = false;
            return;
        }
        self.empty(got);
        let known = self.known.len();
        let start = self.code.label();
        self.code.lines.push(Line::Turn(start));
        self.forget();
        let mut some = None;
        let at: Vec<Arg> = slots
            .iter()
            .map(|s| {
                if !s.varies {
                    return s.at;
                }
                // Of the lanes that agree in those before it.
                let one = self.greatest(s.at, s.table, some);
                self.put(Step::new(Opcode::Cmp, lanes).to(Arg::null(U)).from(&[s.at, one]).test(test::EQUAL, flag::SOME).within(some));
                some = Some(flag::SOME);
                one
            })
            .collect();
        self.alone = true;
        f(self, &at, Some(flag::SOME));
        self.alone = false;
        // These are done.
        self.put(Step::new(Opcode::While, lanes).when(flag::SOME, true).jump(start, start).lasting());
        self.forget();
        self.known.truncate(known);
    }

    /// The extended descriptor for a view: its place in units of 64 bytes from
    /// bit 12 on, the length of the second part, the unit.
    pub fn bindless(&mut self, view: Arg, unit: u8, second: u8) -> Desc {
        let at = self.new_one(U);
        self.put(Step::new(Opcode::Shl, 1).all().to(at).from(&[view, Arg::ud(12)]));
        self.put(Step::new(Opcode::Or, 1).all().to(Arg::address(2)).from(&[at, Arg::ud(u32::from(second) << 6 | u32::from(unit))]));
        Desc::Address(2)
    }

    /// Word `n` of the state of a view's surface. The shader's form does not say
    /// what kind of view it has, and messages want to know.
    pub fn state(&mut self, n: u32, slot: Slot) -> Arg {
        if let Some([a, _]) = self.known(Known::State(n, slot.at)) {
            return a;
        }
        self.states(n, 1, slot)[0]
    }

    /// `count` words of it from `n` on.
    pub fn states(&mut self, n: u32, count: u8, slot: Slot) -> Vec<Arg> {
        let low = self.op(Opcode::Shl, U, &[slot.at, Arg::ud(6)]);
        let low = if n == 0 { low } else { self.op(Opcode::Add, U, &[low, Arg::ud(4 * n)]) };
        let (to, words) = self.room(count);
        self.long(0x11, low, Arg::ud((HEAPS >> 32) as u32), &[], count, Some(to), None);
        self.known.extend((n..).zip(&words).map(|(n, &w)| (Known::State(n, slot.at), [w, Arg::ud(0)])));
        words
    }

    /// The kind of surface a view has: `surface`'s numbers.
    pub fn kind(&mut self, slot: Slot) -> Arg {
        let word = self.state(0, slot);
        self.op(Opcode::Shr, U, &[word, Arg::ud(29)])
    }

    // -------------------------------------------------------- the others ----

    /// Waits until all that the thread wrote can be seen, by its group in the
    /// memory they share, or by everyone.
    pub fn fence(&mut self, shared: bool) {
        let done = Arg::each(self.code.group(1), 0, U);
        let header = Arg::each(self.came.header, 0, U);
        let descriptor = 7 << 14 | 1 << 13 | 1 << 19 | if shared { SHARED } else { 0 };
        self.put(Step::send(DATA0, 8, descriptor, Desc::Imm(0), [1, 0], 1).all().to(done).from(&[header]).lasting());
        self.put(Step::new(Opcode::Mov, 8).all().from(&[done]).lasting());
    }

    fn barrier(&mut self, group: bool, memory: bool) {
        if memory {
            if self.s.shared > 0 {
                self.fence(true);
            }
            if self.uses & USES_WRITES != 0 {
                self.fence(false);
            }
        }
        if group && self.s.stage == Stage::Compute {
            // Its number, from the header.
            let ask = Arg::each(self.code.group(1), 0, U);
            self.put(Step::new(Opcode::Mov, 8).all().to(ask).from(&[Arg::ud(0)]));
            let number = Arg::one(self.came.header, 8, U);
            self.put(Step::new(Opcode::And, 1).all().to(ask.skip(8)).from(&[number, Arg::ud(0x7f00_0000)]));
            self.put(Step::send(GATEWAY, 8, 4, Desc::Imm(0), [1, 0], 0).all().from(&[ask]).lasting());
            self.put(Step::new(Opcode::Sync, 1).all().function(sync::BAR).lasting());
        }
    }

    /// Everything that is not worked out in the thread itself.
    pub fn message(&mut self, op: &Op, count: u8) -> Result<Vec<Arg>, Error> {
        Ok(match op {
            Op::Load { from, at } => self.load(from, *at, count),
            Op::Store { to, at, values, count } => {
                self.store(to, *at, &values[..usize::from(*count)]);
                Vec::new()
            }
            Op::Atomic { op, on, at, value, compare } => self.atomic(*op, on, *at, *value, *compare),
            Op::Counter { view, add } => self.counter(view, *add),
            Op::Sample { view, sampler, at, lod, offset, compare, .. } => self.sample(view, sampler, at, lod, *offset, *compare, count),
            Op::Gather { view, sampler, at, channel, offset, compare } => self.gather_texels(view, sampler, at, *channel, *offset, *compare),
            Op::LodOf { slopes: Some(_), .. } => return Err(Error::Unsupported),
            Op::LodOf { view, sampler, at, slopes: None } => self.lod_of(view, sampler, at),
            Op::Fetch { view, at, lod, sample } => self.fetch(view, at, *lod, *sample),
            Op::Size { view, lod } => self.size(view, *lod),
            Op::Write { view, at, values } => {
                self.write(view, at, values);
                Vec::new()
            }
            Op::AtomicTexel { op, view, at, value, compare } => self.atomic_texel(*op, view, at, *value, *compare),
            Op::Barrier { group, memory } => {
                self.barrier(*group, *memory);
                Vec::new()
            }
            _ => unreachable!("selection does the others"),
        })
    }
}
