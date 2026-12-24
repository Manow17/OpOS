//! Draws and dispatches whose numbers lie in memory. What they set besides,
//! the engine copies into constants and commands behind it before it comes to
//! them (8:56).
//!
//! Afterwards all that they set is 0 or nothing, as in Direct3D 12.

use crate::caches::{self, flush};
use crate::compute::{Compute, Constants, Groups};
use crate::draw::{Drawing, Range, dirty, vertex_buffer};
use crate::forms::*;
use crate::graphics::Graphics;
use crate::list::List;
use crate::numbers::{self, Do, Keep, copy_word, load, reg, set, store};
use crate::surface::kind;
use alloc::vec::Vec;
use opos_gputypes::*;

/// DXGI's number for indices of 32 bits.
const WIDE: u64 = 42;

/// Where each argument lies, in words from the start of its command's.
fn places(layout: &[IndirectArg]) -> impl Iterator<Item = (IndirectArg, u64)> {
    layout.iter().scan(0, |at, &arg| {
        let here = *at;
        *at += match arg {
            IndirectArg::Draw | IndirectArg::Vertices { .. } | IndirectArg::Indices => 4,
            IndirectArg::DrawIndexed => 5,
            IndirectArg::Dispatch => 3,
            IndirectArg::Root { count, .. } => u64::from(count),
        };
        Some((arg, here * 4))
    })
}

/// A word of a command that is written shortly before it runs: the command that
/// writes it, and the word of that which says where to.
struct Late {
    writer: usize,
    word: usize,
}

/// What a draw's commands get from memory.
#[derive(Default)]
struct Written {
    constants: Option<[u64; 2]>,
    /// The four words of a buffer's state, each slot's.
    vertices: Vec<(u8, [Late; 4])>,
    /// The cut index; four words of 3DSTATE_INDEX_BUFFER.
    indices: Option<[Late; 5]>,
}

impl List<'_> {
    /// Copies the root's words that arguments give over a program's constants.
    fn root_words(&mut self, layout: &[IndirectArg], from: u64, root: &[u32], to: u64) {
        for (arg, place) in places(layout) {
            let IndirectArg::Root { first, count, .. } = arg else { continue };
            for (k, _) in root.iter().enumerate().filter(|(_, n)| (u32::from(first)..u32::from(first) + u32::from(count)).contains(n)) {
                let word = u64::from(root[k] - u32::from(first));
                copy_word(&mut self.engine.batch, from + place + 4 * word, to + 4 * k as u64);
            }
        }
    }

    pub fn indirect_groups(&mut self, layout: &[IndirectArg], from: &dyn Fn(u32) -> u64, most: u32, counted: bool) -> Result<(), Error> {
        let Some(made) = self.computing.clone() else { return Ok(()) };
        let Some(p) = made.any().downcast_ref::<Compute>() else { return Ok(()) };
        self.prepare_groups(p)?;
        let own = layout.len() > 1;
        let mut constants: Vec<Constants> = Vec::new();
        for i in 0..if own { most } else { 1 } {
            let c = p.constants(&mut self.engine.batch, |n| self.root.word(n))?;
            self.root_words(layout, from(i), &p.program.kernel.root, c.address);
            constants.push(c);
        }
        flush(&mut self.engine.batch, self.engine.scrap, caches::WAIT | caches::CONSTANT);
        let place = places(layout).last().map_or(0, |(_, place)| place);
        for i in 0..most {
            if counted {
                self.counted(i);
            }
            self.groups(from(i) + place);
            let asked = counted || self.asked;
            p.walk(&mut self.engine.batch, constants[if own { i as usize } else { 0 }], Groups::Told, asked);
        }
        for arg in layout {
            if let IndirectArg::Root { first, count, .. } = arg {
                self.root.set(*first, &[0; ROOT_WORDS][..usize::from(*count)]);
            }
        }
        Ok(())
    }

    /// Loads how many groups there are: none if a side is longer than Direct3D
    /// has it.
    fn groups(&mut self, from: u64) {
        let mut n = self.numbers();
        for side in 0..3 {
            n.load_word(side, from + 4 * u64::from(side));
        }
        n.work(3, 0, Do::Or, 1, Keep::Result);
        n.work(3, 3, Do::Or, 2, Keep::Result);
        n.is(4, 0xffff_0000);
        n.work(3, 3, Do::And, 4, Keep::Zero);
        for side in 0..3 {
            n.work(side, side, Do::And, 3, Keep::Result);
            numbers::copy(n.batch, n.base + 8 * u32::from(side), reg::GROUPS + 4 * u32::from(side));
        }
    }

    pub fn indirect_draws(&mut self, layout: &[IndirectArg], from: &dyn Fn(u32) -> u64, most: u32, counted: bool) -> Result<(), Error> {
        let Some(made) = self.drawing.pipeline.clone() else { return Ok(()) };
        let Some(p) = made.any().downcast_ref::<Graphics>() else { return Ok(()) };
        if !self.prepare_draw()? {
            return Ok(());
        }
        let own = layout.len() > 1;
        let mut written = Vec::new();
        if own {
            for i in 0..most {
                written.push(self.written(p, layout, from(i))?);
            }
            flush(&mut self.engine.batch, self.engine.scrap, caches::WAIT | caches::CONSTANT);
            if written.iter().any(|w| !w.vertices.is_empty() || w.indices.is_some()) {
                self.read_anew();
            }
        }
        let place = places(layout).last().map_or(0, |(_, place)| place);
        let indexed = layout.last() == Some(&IndirectArg::DrawIndexed);
        let topology = self.draws();
        let mut written = written.into_iter();
        for i in 0..most {
            let late = written.next().unwrap_or_default();
            if late.constants.is_some() {
                self.drawing.given = late.constants;
                self.drawing.dirty |= dirty::ROOT;
            }
            self.prepare_draw()?;
            for (slot, words) in late.vertices {
                let at = self.engine.batch.put(&vertex_buffers::FORM, |f| f.0[1] = 0);
                debug_assert!(slot < 32);
                self.fill_late(words, at + 1);
            }
            if let Some([cut, rest @ ..]) = late.indices {
                let at = self.engine.batch.put(&vf::FORM, |f| {
                    f.set(vf::INDEXED_DRAW_CUT_INDEX_ENABLE, u32::from(p.cut));
                });
                self.fill_late([cut], at + 1);
                let at = self.engine.batch.put(&index_buffer::FORM, |_| ());
                self.fill_late(rest, at + 1);
            }
            if counted {
                self.counted(i);
            }
            self.told(from(i) + place, indexed);
            let asked = counted || self.asked;
            self.engine.batch.put(&primitive::FORM, |f| {
                use primitive as p;
                f.set(p::PREDICATE_ENABLE, u32::from(asked)).on(&[p::INDIRECT_PARAMETER_ENABLE]);
                f.set(p::PRIMITIVE_TOPOLOGY_TYPE, topology).set(p::VERTEX_ACCESS_TYPE, u32::from(indexed));
            });
        }
        self.drawing.given = None;
        forget(&mut self.drawing, layout);
        Ok(())
    }

    /// Loads a draw's numbers.
    fn told(&mut self, from: u64, indexed: bool) {
        let batch = &mut self.engine.batch;
        let registers: &[u32] = if indexed {
            &[reg::VERTEX_COUNT, reg::INSTANCE_COUNT, reg::START_VERTEX, reg::BASE_VERTEX, reg::START_INSTANCE]
        } else {
            set(batch, reg::BASE_VERTEX, 0);
            &[reg::VERTEX_COUNT, reg::INSTANCE_COUNT, reg::START_VERTEX, reg::START_INSTANCE]
        };
        for (i, &register) in registers.iter().enumerate() {
            load(batch, register, from + 4 * i as u64);
        }
    }

    /// The commands that write what a draw takes from its arguments.
    fn written(&mut self, p: &Graphics, layout: &[IndirectArg], from: u64) -> Result<Written, Error> {
        let mut w = Written::default();
        if layout.iter().any(|a| matches!(a, IndirectArg::Root { .. })) {
            let blocks = self.drawing.blocks(&mut self.engine, p)?;
            for (program, to) in [Some(&p.vertex), p.pixel.as_ref()].into_iter().zip(blocks) {
                if let Some(program) = program {
                    self.root_words(layout, from, &program.kernel.root, to);
                }
            }
            w.constants = Some(blocks);
        }
        for (arg, place) in places(layout) {
            let from = from + place;
            match arg {
                IndirectArg::Vertices { slot } if p.slots >> slot & 1 != 0 => {
                    // One without bytes is told as such (2d:1142).
                    let state = vertex_buffer(slot.into(), Range::default(), 0, false);
                    let none = vertex_buffer(slot.into(), Range::default(), 0, true);
                    let mut n = self.numbers();
                    n.load_word(0, from + 12);
                    n.is(1, 0xfff);
                    n.work(0, 0, Do::And, 1, Keep::Result);
                    n.is(1, u64::from(state[0]));
                    n.work(0, 0, Do::Or, 1, Keep::Result);
                    n.load_word(1, from + 8);
                    n.work(1, 1, Do::Or, 1, Keep::Zero);
                    n.is(2, u64::from(none[0] & !state[0]));
                    n.work(1, 1, Do::And, 2, Keep::Result);
                    n.work(0, 0, Do::Or, 1, Keep::Result);
                    let first = Late { writer: store(n.batch, n.base, 0), word: 2 };
                    let [low, high, size] = [0, 4, 8].map(|k| Late { writer: copy_word(n.batch, from + k, 0), word: 1 });
                    w.vertices.push((slot, [first, low, high, size]));
                }
                IndirectArg::Indices => w.indices = Some(self.written_indices(from)),
                _ => {}
            }
        }
        Ok(w)
    }

    fn written_indices(&mut self, from: u64) -> [Late; 5] {
        let state = kind(mocs::CACHED);
        let mut n = self.numbers();
        n.load_word(0, from + 12);
        n.is(1, WIDE);
        n.work(2, 0, Do::Sub, 1, Keep::Zero);
        // 0xffff, and above that all ones where they are wide.
        n.is(1, 0xffff);
        n.work(0, 2, Do::Or, 1, Keep::Result);
        let cut = Late { writer: store(n.batch, n.base, 0), word: 2 };
        // The format's code is 1, or 2 where they are wide, in bits 8 and 9.
        n.is(1, 0x100);
        n.work(0, 2, Do::And, 1, Keep::Result);
        n.is(1, u64::from(state) + 0x100);
        n.work(0, 0, Do::Add, 1, Keep::Result);
        let format = Late { writer: store(n.batch, n.base, 0), word: 2 };
        let [low, high, size] = [0, 4, 8].map(|k| Late { writer: copy_word(n.batch, from + k, 0), word: 1 });
        [cut, format, low, high, size]
    }

    fn fill_late<const N: usize>(&mut self, words: [Late; N], first: usize) {
        for (i, late) in words.into_iter().enumerate() {
            self.engine.batch.link(late.writer + late.word, first + i);
        }
    }

    /// Makes the engine read what comes now again, after it was written: it
    /// has up to 512 bytes already, and more may be looked at ahead.
    fn read_anew(&mut self) {
        let ahead = |list: &mut Self, off: bool| {
            list.engine.batch.put(&mi_arb_check::FORM, |f| {
                f.set(mi_arb_check::MASK_BITS, 1u32).set(mi_arb_check::PRE_PARSER_DISABLE, u32::from(off));
            });
        };
        ahead(self, true);
        let to = self.engine.batch.jump(false);
        let here = self.engine.batch.here();
        self.engine.batch.link(to, here);
        ahead(self, false);
    }
}

/// What arguments set is gone after them.
fn forget(d: &mut Drawing, layout: &[IndirectArg]) {
    for arg in layout {
        match *arg {
            IndirectArg::Root { first, count, .. } => {
                d.root.set(first, &[0; ROOT_WORDS][..usize::from(count)]);
                d.dirty |= dirty::ROOT;
            }
            IndirectArg::Vertices { slot } => {
                d.vertices[usize::from(slot)] = Default::default();
                d.dirty |= dirty::VERTICES;
            }
            IndirectArg::Indices => {
                d.indices = None;
                d.dirty |= dirty::INDICES;
            }
            _ => {}
        }
    }
}
