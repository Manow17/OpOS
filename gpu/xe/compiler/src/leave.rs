//! How a thread ends: its outputs, and the message that lets it go. That
//! message's registers have to be among the last 16.

use crate::code::{Arg, Step};
use crate::message::{RENDER, SPAWNER, URB};
use crate::select::Select;
use crate::*;
use alloc::vec::Vec;
use opos_xe_isa::{Desc, Num, Opcode};

/// The first register of a thread's last message.
const LAST: u8 = 112;

/// The slots a vertex shader hands on, in their order. What the rasterizer
/// alone reads is in the vertex's header.
pub fn handed(s: &Shader) -> Vec<u32> {
    let header = |io: &Io| matches!(io.system, Some(Sys::Position | Sys::PointSize | Sys::Layer | Sys::ViewportIndex));
    (0..s.outputs.len() as u32).filter(|&i| s.stage == Stage::Vertex && s.outputs[i as usize].mask != 0 && !header(&s.outputs[i as usize])).collect()
}

impl Select<'_> {
    pub fn leave(&mut self) {
        if self.uses & USES_WRITES != 0 {
            self.fence(false);
        }
        match self.s.stage {
            Stage::Vertex => self.vertex(),
            Stage::Pixel => self.pixel(),
            _ => {
                let last = Arg::each(self.code.group_at(1, LAST, false), 0, Num::Ud);
                let header = Arg::each(self.came.header, 0, Num::Ud);
                self.put(Step::new(Opcode::Mov, 8).all().to(last).from(&[header]));
                self.last(Step::send(SPAWNER, 8, 0, Desc::Imm(0), [1, 0], 0).all().from(&[last]));
            }
        }
    }

    /// The thread's last message. The accumulator is not cleared for the next
    /// thread, which may be another program's (14H:9, 14U:48): all of it is
    /// here.
    fn last(&mut self, message: Step) {
        self.put(Step::new(Opcode::Mov, 16).all().to(Arg::accumulator(Num::F)).from(&[Arg::f(0.0)]).lasting());
        self.put(message.ends());
    }

    /// What was put out, or 0.
    fn put_out(&self, slot: u32, component: u32) -> Arg {
        self.outputs.get((slot * 4 + component) as usize).copied().flatten().unwrap_or(Arg::ud(0))
    }

    /// A vertex in units of 16 bytes: nothing, layer, viewport, point size; the
    /// position; up to eight distances to clip and to cull by, in two units, if
    /// there are any; then the slots of [`handed`].
    fn vertex(&mut self) {
        let s = self.s;
        let of = |what: Sys| s.outputs.iter().position(|io| io.system == Some(what)).map(|i| i as u32);
        let first = |c: &Self, what| of(what).map_or(Arg::ud(0), |slot| c.put_out(slot, 0));
        let mut units = alloc::vec![[Arg::ud(0), first(self, Sys::Layer), first(self, Sys::ViewportIndex), first(self, Sys::PointSize)]];
        let all = |c: &Self, slot: u32| [0, 1, 2, 3].map(|k| c.put_out(slot, k));
        units.push(of(Sys::Position).map_or([Arg::ud(0); 4], |slot| all(self, slot)));
        let mut distances = Vec::new();
        for what in [Sys::ClipDistance, Sys::CullDistance] {
            for (slot, io) in s.outputs.iter().enumerate().filter(|(_, io)| io.system == Some(what)) {
                distances.extend((0..4).filter(|k| io.mask >> k & 1 != 0).map(|k| self.put_out(slot as u32, k)));
            }
        }
        if !distances.is_empty() {
            distances.resize(8, Arg::ud(0));
            units.extend(distances.as_chunks::<4>().0);
        }
        units.extend(handed(s).into_iter().map(|slot| all(self, slot)));

        let handles = self.came.handles();
        let count = units.len().div_ceil(2);
        for (i, pair) in units.chunks(2).enumerate() {
            let end = i + 1 == count;
            let words: Vec<Arg> = pair.iter().flatten().copied().collect();
            let size = words.len() as u8;
            let (header, data) = if end {
                let header = Arg::each(self.code.group_at(1, LAST, false), 0, Num::Ud);
                self.put(Step::new(Opcode::Mov, 8).all().to(header).from(&[handles]));
                (header, Arg::each(self.code.group_at(size, LAST + 1, false), 0, Num::Ud))
            } else {
                (handles, Arg::each(self.code.group(size), 0, Num::Ud))
            };
            self.gather(data, &words);
            // SIMD8 write, with a header, from this unit on.
            let descriptor = 7 | (2 * i as u32) << 4 | 1 << 19;
            let step = Step::send(URB, 8, descriptor, Desc::Imm(0), [1, size], 0).from(&[header, data]);
            if end { self.last(step) } else { self.put(step.lasting()) }
        }
    }

    fn pixel(&mut self) {
        let (key, lanes) = (self.key, self.lanes);
        let each = lanes / 8;
        let killed = self.alive().filter(|_| self.uses & USES_KILL != 0);
        let depth = self.outputs[8 * 4];
        let coverage = self.outputs[9 * 4];
        self.uses |= if depth.is_some() { USES_DEPTH_OUT } else { 0 } | if coverage.is_some() { USES_COVERAGE_OUT } else { 0 };
        let targets = if key.dual { 1 } else { key.targets.min(8) };
        let count = targets.max(1);
        // Two colours for one target go eight lanes at a time.
        let parts = if key.dual { each } else { 1 };
        for target in 0..count {
            for part in 0..parts {
                let end = target + 1 == count && part + 1 == parts;
                let (width, first) = if key.dual { (8, part * 8) } else { (lanes, 0) };
                let regs = width / 8;
                // Alpha to coverage goes by the first target's alpha.
                let alpha = key.samples > 1 && target > 0;
                let colors = if key.dual { 8 } else { 4 };
                let size = regs * (colors + u8::from(alpha) + u8::from(depth.is_some())) + u8::from(coverage.is_some());
                let group = if end { self.code.group_at(size, LAST, false) } else { self.code.group(size) };
                let mut at = 0u16;
                let mut add = |c: &mut Self, words: &[Arg]| {
                    c.gather_for(Arg::each(group, at, Num::Ud), words, width, first);
                    at += words.len() as u16 * u16::from(regs) * 32;
                    at
                };
                if alpha {
                    add(self, &[self.put_out(0, 3)]);
                }
                if let Some(coverage) = coverage {
                    // 16 bits a lane, all lanes of the thread in one register.
                    let from = add(self, &[]);
                    self.eights(|c, lane| {
                        let to = Arg::each(group, from + u16::from(lane) * 2, Num::Uw);
                        c.put(Step::new(Opcode::Mov, 8).first(lane).to(to).from(&[coverage.from_lane(lane).halves(0)]));
                    });
                }
                let at = at + if coverage.is_some() { 32 } else { 0 };
                let color = |k: u8| if targets == 0 { Arg::ud(0) } else { self.put_out(if key.dual { k / 4 } else { target }.into(), (k % 4).into()) };
                let words: Vec<Arg> = (0..colors).map(color).chain(depth).collect();
                self.gather_for(Arg::each(group, at, Num::Ud), &words, width, first);
                let kind = match (key.dual, part, lanes) {
                    (true, 0, _) => 2,
                    (true, ..) => 3,
                    (false, _, 16) => 0,
                    _ => 4,
                };
                let sampled = u32::from(self.uses & USES_SAMPLE_RATE != 0);
                let descriptor = 0xc << 14 | sampled << 13 | u32::from(end) << 12 | kind << 8 | u32::from(target);
                let extended = u32::from(targets == 0) << 20 | u32::from(alpha) << 15 | u32::from(target) << 12;
                let step = Step::send(RENDER, width, descriptor, Desc::Imm(extended), [size, 0], 0).first(first).from(&[Arg::each(group, 0, Num::Ud)]).within(killed);
                if end { self.last(step) } else { self.put(step.lasting()) }
            }
        }
    }
}
