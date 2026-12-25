//! What a thread finds in its registers when it starts, in the order the
//! hardware puts it there.
//!
//! * **Pixel:** r0 and r1, the two numbers of each way to interpolate, the
//!   depth, W and coverage if asked for; then the root words; then two registers
//!   for each input: of x, how it grows to the second and to the third corner,
//!   nothing, its value at the first; the same of y, z and w.
//! * **Vertex:** r0, r1 with the places its lanes write to; the root words; four
//!   registers for each input. The vertex's and the instance's number are x
//!   and y of one input more.
//! * **Compute:** r0; the root words; the lanes' X, Y and Z, 16 bits each, in a
//!   register each.

use crate::code::{Arg, Code, Step, test};
use crate::select::{Known, Select, has};
use crate::*;
use alloc::vec::Vec;
use core::cell::Cell;
use opos_xe_isa::{Num, Opcode};

/// How an input is interpolated: its place in 3DSTATE_WM's six bits.
fn way(kind: Interpolate, samples: u32) -> Option<usize> {
    let way = match kind {
        Interpolate::Flat => return None,
        Interpolate::Smooth => 0,
        Interpolate::Centroid => 1,
        Interpolate::Sample => 2,
        Interpolate::Linear => 3,
        Interpolate::LinearCentroid => 4,
        Interpolate::LinearSample => 5,
    };
    // With one sample everything is worked out at the pixel's centre.
    Some(if samples > 1 { way } else { way / 3 * 3 })
}

/// The header says it, so it is no input.
fn told(io: &Io) -> bool {
    matches!(io.system, Some(Sys::Layer | Sys::ViewportIndex))
}

pub struct Came {
    pub header: u32,
    second: u32, // r1
    pub covered: Arg,
    pub uses: u32,
    pub root: Vec<u32>,
    words: u32,
    pub payload: u8,
    pub inputs: Vec<u32>,
    slots: Vec<Option<u32>>,
    pub barycentrics: u8,
    ways: [u32; 6],
    depth: u32,
    w: u32,
    coverage: u32,
    pub local_ids: bool,
    ids: u32,
}

impl Came {
    pub fn new(s: &Shader, key: &Key, lanes: u8, code: &mut Code) -> Result<Came, Error> {
        let next = Cell::new(0u8);
        let mut full = false;
        let mut take = |code: &mut Code, size: usize| {
            let at = next.get();
            // The last registers are for the thread's last message.
            full |= usize::from(at) + size > 112;
            next.set(at.saturating_add(size as u8).min(112));
            code.group_at(size as u8, at, true)
        };
        let asks = |v: SysValue| has(s, |op| *op == Op::System(v));
        let read = |slot: usize| has(s, |op| matches!(op, Op::Input { slot: n, .. } if *n as usize == slot));
        let each = usize::from(lanes / 8);
        let header = take(code, 1);
        code.groups[header as usize].keep = true;
        let mut uses = 0;
        let (mut second, mut ways, mut barycentrics, mut depth, mut w, mut coverage) = (header, [0; 6], 0, 0, 0, 0);
        let pixel = s.stage == Stage::Pixel;
        if s.stage != Stage::Compute {
            second = take(code, 1);
        }
        if pixel {
            for (slot, io) in s.inputs.iter().enumerate() {
                if let (true, false, Some(way)) = (read(slot), told(io), way(io.kind, key.samples)) {
                    barycentrics |= 1 << way;
                }
            }
            for (i, way) in ways.iter_mut().enumerate() {
                if barycentrics >> i & 1 != 0 {
                    *way = take(code, 2 * each);
                }
            }
            for (v, bit, to) in [(SysValue::PositionZ, USES_DEPTH_IN, &mut depth), (SysValue::PositionW, USES_W_IN, &mut w), (SysValue::Coverage, USES_COVERAGE_IN, &mut coverage)] {
                if asks(v) {
                    uses |= bit;
                    *to = take(code, each);
                }
            }
            let sampled = s.per_sample || asks(SysValue::SampleIndex) || barycentrics & 0b10_0100 != 0;
            for (yes, bit) in [(asks(SysValue::PositionX) || asks(SysValue::PositionY), USES_POSITION), (sampled && key.samples > 1, USES_SAMPLE_RATE), (asks(SysValue::PrimitiveId), USES_PRIMITIVE_ID)] {
                uses |= if yes { bit } else { 0 };
            }
        }
        let payload = next.get();

        let mut root = Vec::new();
        let mut word = |n: u32| {
            if !root.contains(&n) {
                root.push(n);
            }
        };
        for inst in s.blocks.iter().flatten() {
            let mut place = |p: &Place| match p {
                Place::View(b) => [b.table, ROOT_VIEWS].into_iter().for_each(&mut word),
                Place::Root(n) => (*n..n + 2).for_each(&mut word),
                _ => {}
            };
            match &inst.op {
                Op::RootWord(n) => word(*n),
                Op::Load { from: p, .. } | Op::Store { to: p, .. } | Op::Atomic { on: p, .. } => place(p),
                Op::Sample { view, sampler, .. } | Op::Gather { view, sampler, .. } | Op::LodOf { view, sampler, .. } => {
                    [view.table, ROOT_VIEWS, sampler.table, ROOT_SAMPLERS].into_iter().for_each(&mut word);
                }
                Op::Fetch { view, .. } | Op::Write { view, .. } | Op::AtomicTexel { view, .. } | Op::Counter { view, .. } | Op::Size { view, .. } => [view.table, ROOT_VIEWS].into_iter().for_each(&mut word),
                _ => {}
            }
        }
        root.sort_unstable();
        let words = if root.is_empty() { header } else { take(code, root.len().div_ceil(8)) };

        let mut inputs: Vec<u32> = (0..s.inputs.len()).filter(|&i| read(i) && !(pixel && told(&s.inputs[i]))).map(|i| i as u32).collect();
        // As the vertices have them, so that the hardware need not sort them.
        if pixel {
            inputs.sort_by_key(|&i| key.inputs.get(i as usize).copied().unwrap_or(i));
        }
        let mut slots = alloc::vec![None; s.inputs.len()];
        for &i in &inputs {
            slots[i as usize] = Some(take(code, if pixel { 2 } else { 4 }));
        }
        let mut ids = header;
        let mut local_ids = false;
        match s.stage {
            Stage::Vertex => {
                for (v, bit) in [(SysValue::VertexId, USES_VERTEX_ID), (SysValue::InstanceId, USES_INSTANCE_ID)] {
                    uses |= if asks(v) { bit } else { 0 };
                }
                if uses != 0 {
                    ids = take(code, 4);
                }
            }
            Stage::Pixel if uses & USES_PRIMITIVE_ID != 0 => ids = take(code, 2),
            Stage::Compute => {
                local_ids = [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ].into_iter().any(asks);
                if local_ids {
                    ids = take(code, 3);
                }
            }
            _ => {}
        }
        if full {
            return Err(Error::Invalid("a shader with more inputs than registers"));
        }
        Ok(Came { header, second, covered: Arg::one(second, 30, Num::Uw), uses, root, words, payload, inputs, slots, barycentrics, ways, depth, w, coverage, local_ids, ids })
    }

    pub fn root(&self, n: u32) -> Arg {
        let at = self.root.iter().position(|&r| r == n).expect("all of them were looked up");
        Arg::one(self.words, at as u16 * 4, Num::Ud)
    }

    /// Where a vertex shader's lanes write to.
    pub fn handles(&self) -> Arg {
        Arg::each(self.second, 0, Num::Ud)
    }
}

impl Select<'_> {
    pub fn input(&mut self, slot: u32, component: u32) -> Arg {
        if let Some([a, _]) = self.known(Known::Input(slot, component)) {
            return a;
        }
        let io = self.s.inputs[slot as usize];
        let at = component as u16;
        let r = if self.s.stage == Stage::Vertex {
            Arg::each(self.came.slots[slot as usize].expect("it is read"), at * 32, Num::Ud)
        } else if told(&io) {
            if component != 0 {
                return Arg::ud(0);
            }
            // The layer in bits 16 to 26, the viewport in 27 to 30.
            let word = Arg::one(self.came.second, 4, Num::Ud);
            let (from, width) = if io.system == Some(Sys::Layer) { (16, 0x7ff) } else { (27, 15) };
            let r = self.op(Opcode::Shr, Num::Ud, &[word, Arg::ud(from)]);
            self.op(Opcode::And, Num::Ud, &[r, Arg::ud(width)])
        } else {
            let of = |n: u16| Arg::one(self.came.slots[slot as usize].expect("it is read"), at * 16 + n * 4, Num::F);
            let (across, down, start) = (of(0), of(1), of(3));
            match way(io.kind, self.key.samples) {
                None => return start.of(Num::Ud),
                Some(way) => {
                    let pair = self.came.ways[way];
                    let (half, r) = (self.new(Num::F), self.new(Num::F));
                    self.eights(|c, first| {
                        let number = |n: u16| Arg::each(pair, u16::from(first) * 8 + n * 32, Num::F);
                        c.put(Step::new(Opcode::Mad, 8).first(first).to(half.from_lane(first)).from(&[start, across, number(0)]));
                        c.put(Step::new(Opcode::Mad, 8).first(first).to(r.from_lane(first)).from(&[half.from_lane(first), down, number(1)]));
                    });
                    r
                }
            }
        };
        self.known.push((Known::Input(slot, component), [r.of(Num::Ud), Arg::ud(0)]));
        r.of(Num::Ud)
    }

    pub fn system(&mut self, v: SysValue) -> Arg {
        if let Some([a, _]) = self.known(Known::System(v)) {
            return a;
        }
        let (header, second, ids) = (self.came.header, self.came.second, self.came.ids);
        let group = |at| Arg::one(header, at, Num::Ud);
        let r = match v {
            SysValue::VertexId => Arg::each(ids, 0, Num::Ud),
            SysValue::InstanceId => Arg::each(ids, 32, Num::Ud),
            SysValue::PositionX | SysValue::PositionY => self.position(v == SysValue::PositionY),
            SysValue::PositionZ => Arg::each(self.came.depth, 0, Num::Ud),
            SysValue::PositionW => Arg::each(self.came.w, 0, Num::Ud),
            SysValue::Coverage => Arg::each(self.came.coverage, 0, Num::Ud),
            SysValue::FrontFace => {
                let back = self.new_one(Num::Ud);
                self.put(Step::new(Opcode::And, 1).all().to(back).from(&[Arg::one(second, 4, Num::Ud), Arg::ud(1 << 15)]));
                self.compare(test::EQUAL, Num::Ud, back, Arg::ud(0))
            }
            SysValue::SampleIndex if self.key.samples <= 1 => return Arg::ud(0),
            // Four bits for each quad.
            SysValue::SampleIndex => {
                let r = self.new(Num::Ud);
                for quad in 0..self.lanes / 4 {
                    let first = quad * 4;
                    self.put(Step::new(Opcode::Shr, 4).first(first).to(r.from_lane(first)).from(&[Arg::one(second, 0, Num::Ud), Arg::ud(first.into())]));
                }
                self.op(Opcode::And, Num::Ud, &[r, Arg::ud(15)])
            }
            SysValue::PrimitiveId => return Arg::one(ids, 12, Num::Ud),
            // `opos_shader::plain` refused them.
            SysValue::InvocationId | SysValue::DomainX | SysValue::DomainY | SysValue::DomainZ | SysValue::LaneIndex | SysValue::LaneCount => return Arg::ud(0),
            SysValue::GroupX => return group(4),
            SysValue::GroupY => return group(24),
            SysValue::GroupZ => return group(28),
            SysValue::LocalX | SysValue::LocalY | SysValue::LocalZ => {
                let at = (v as u16 - SysValue::LocalX as u16) * 32;
                self.op(Opcode::Mov, Num::Ud, &[Arg::each(ids, at, Num::Uw)])
            }
            // Discarding changes it: not to be kept.
            SysValue::LaneAlive => {
                let Some(alive) = self.alive().filter(|_| self.s.stage == Stage::Pixel) else { return Arg::ud(!0) };
                let r = self.op(Opcode::Mov, Num::Ud, &[Arg::ud(0)]);
                self.into_when(alive, false, r, Opcode::Mov, &[Arg::ud(!0)]);
                return r;
            }
        };
        self.known.push((Known::System(v), [r, Arg::ud(0)]));
        r
    }

    /// The middle of each lane's pixel: r1 has the corner of each quad.
    fn position(&mut self, y: bool) -> Arg {
        let f = Num::F;
        let inside = self.new(f);
        let at = |bytes: u16, h: u8| inside.skip(bytes).region(h * 4, 4, h);
        self.put(Step::new(Opcode::Mov, self.lanes).all().to(inside).from(&[Arg::f(0.5)]));
        for half in 0..u16::from(self.lanes / 8) {
            let mut far = |lanes: u8, to: Arg| self.put(Step::new(Opcode::Mov, lanes).all().to(to).from(&[Arg::f(1.5)]));
            if y {
                far(2, at(half * 32 + 8, 1));
                far(2, at(half * 32 + 24, 1));
            } else {
                far(4, at(half * 32 + 4, 2));
            }
        }
        let corner = Arg::one(self.came.second, 8 + 2 * u16::from(y), Num::Uw).region(2, 4, 0);
        let corner = self.op(Opcode::Mov, f, &[corner]);
        self.op(Opcode::Add, f, &[corner, inside]).of(Num::Ud)
    }
}
