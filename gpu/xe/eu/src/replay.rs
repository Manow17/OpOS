//! A batch, drawn from its bytes alone.
//!
//! * `registers`: the command streamer's own numbers.
//! * `state`: what the state packets left.
//! * `kernel`: a stage's program and its threads' first registers.
//! * `vertex`: from indices to shaded vertices.
//! * `pixel`: from covered pixels to colours.
//! * `draw`: the state's fields as the rasterizer's description.
//! * `planes`: the targets between the rasterizer and memory.
//! * `compute`: the walker's groups.
//! * `copy`: the copy engine.
//!
//! What a batch forgets shows: colours come to memory with a PIPE_CONTROL that
//! flushes them, depths with one for theirs (or when their memory becomes another target, or at the end),
//! and a texture once seen stays as it was until one invalidates it.

mod compute;
mod copy;
mod draw;
mod kernel;
mod pixel;
mod planes;
mod registers;
mod state;
mod vertex;

use crate::memory::Memory;
use crate::message::Bases;
use crate::state::surface::bits;
use crate::textures::Textures;
use alloc::vec::Vec;
use compute::Media;
use opos_gputypes::{Crew, Error};
use opos_xe::Frames;
use opos_xe_model::Packet;
use planes::{Cache, Planes};
use registers::Registers;
use state::{State, address};
use vertex::Primitives;

struct Replay<'a> {
    memory: Memory<'a>,
    crew: &'a dyn Crew,
    textures: Textures,
    bases: Bases,
    state: State,
    media: Media,
    planes: Planes,
    registers: Registers,
    /// Commands so far: the only clock here.
    time: u64,
}

pub fn replay(packets: &[Packet], memory: &dyn Frames, crew: &dyn Crew) -> Result<Vec<Vec<u8>>, Error> {
    let mut replay = Replay {
        memory: Memory::new(memory),
        crew,
        textures: Textures::new(),
        bases: Bases::default(),
        state: State::default(),
        media: Media::default(),
        planes: Planes::default(),
        registers: Registers::default(),
        time: 0,
    };
    for packet in packets {
        if replay.command(&packet.words)? {
            break;
        }
    }
    replay.planes.flush(&replay.memory);
    Ok(replay.planes.pictures(&replay.memory))
}

/// A command's words, as many as it must have.
fn exact<const N: usize>(w: &[u32]) -> Result<[u32; N], Error> {
    w.try_into().map_err(|_| Error::Invalid("a command of a wrong length"))
}

const NOT_KNOWN: Error = Error::Invalid("a command that is not there");

/// 3DSTATE packets that say nothing which matters to a picture made here, or
/// only while a feature is on that is refused by its own packet.
const LAST_STATE: u32 = 0x71;
const LAST_FIXED: u32 = 0x120;

impl Replay<'_> {
    /// Does one command; true: the batch ends with it.
    fn command(&mut self, w: &[u32]) -> Result<bool, Error> {
        let &head = w.first().ok_or(Error::Invalid("a command without words"))?;
        self.time += 1;
        // A word alone, or how many come after the second.
        let single = match head >> 29 {
            0 => bits(head, 28, 23) < 0x10,
            3 => bits(head, 28, 27) == 1,
            _ => false,
        };
        let length = match head >> 29 {
            _ if single => 1,
            0 => bits(head, 5, 0) + 2,
            _ => bits(head, 7, 0) + 2,
        };
        if w.len() != length as usize {
            return Err(Error::Invalid("a command whose length is not the one it says"));
        }
        match head >> 29 {
            0 => return self.streamer(w),
            2 => {
                self.planes.flush(&self.memory);
                copy::run(w, &self.memory)?;
            }
            3 => self.pipeline(w)?,
            _ => return Err(NOT_KNOWN),
        }
        Ok(false)
    }

    /// The command streamer's own.
    fn streamer(&mut self, w: &[u32]) -> Result<bool, Error> {
        let memory = &self.memory;
        match bits(w[0], 28, 23) {
            // Nothing to do, an interrupt, a point to stop at; a batch that
            // goes on elsewhere: its commands are the next ones.
            0x00 | 0x02 | 0x05 | 0x08 | 0x31 => {}
            0x01 if bits(w[0], 3, 0) == 0 => {}
            0x0a => return Ok(true),
            0x0c => self.registers.predicate(w[0])?,
            0x1a => self.registers.math(&w[1..])?,
            0x1c => {
                let [head, value, low, high] = exact(w).or_else(|_| exact::<5>(w).map(|w| [w[0], w[1], w[2], w[3]]))?;
                if bits(head, 16, 16) == 1 {
                    return Err(Error::Unsupported);
                }
                let there = memory.word(address(low & !3, high));
                let holds = match bits(head, 14, 12) {
                    0 => there > value,
                    1 => there >= value,
                    2 => there < value,
                    3 => there <= value,
                    4 => there == value,
                    5 => there != value,
                    _ => return Err(NOT_KNOWN),
                };
                if !holds {
                    return Err(Error::Invalid("a wait for a number that nobody writes"));
                }
            }
            0x20 => {
                let [_, low, high, ref data @ ..] = *w else { return Err(NOT_KNOWN) };
                let bytes: Vec<u8> = data.iter().flat_map(|word| word.to_le_bytes()).collect();
                memory.write(address(low & !3, high), &bytes);
            }
            0x22 => self.registers.load(w)?,
            0x24 => self.registers.store(exact(w)?, memory),
            0x26 => {
                let [head, low, high, value @ ..] = exact::<5>(w)?;
                self.after(bits(head, 15, 14), address(low & !7, high), value)?;
                self.planes.flush(&self.memory);
            }
            0x29 => self.registers.load_from(exact(w)?, memory),
            0x2a => self.registers.copy(exact(w)?),
            0x2e => {
                let [_, to_low, to_high, low, high] = exact(w)?;
                memory.write(address(to_low & !3, to_high), &memory.word(address(low & !3, high)).to_le_bytes());
            }
            0x2f => self.registers.atomic(w, memory)?,
            _ => return Err(Error::Unsupported),
        }
        Ok(false)
    }

    /// What a flush writes when it is done.
    fn after(&self, what: u32, to: u64, [low, high]: [u32; 2]) -> Result<(), Error> {
        let value = match what {
            0 => return Ok(()),
            1 => address(low, high),
            2 => self.registers.long(0x2350),
            _ => self.time,
        };
        self.memory.write(to, &value.to_le_bytes());
        Ok(())
    }

    /// Commands of the two pipelines and their state.
    fn pipeline(&mut self, w: &[u32]) -> Result<(), Error> {
        let kind = bits(w[0], 26, 24) << 8 | bits(w[0], 23, 16);
        match (bits(w[0], 28, 27), kind) {
            (0, 0x101) => self.bases(exact(w)?),
            (0, 0x102 | 0x105) | (1, 0x104) => {}
            (1, 0x00b) => self.state.keep(kind, w)?,
            (2, 0x000) => self.media.front(w)?,
            (2, 0x001) => self.media.constants(exact(w)?, self.bases.dynamic),
            (2, 0x002) => self.media.descriptors(exact(w)?, self.bases.dynamic),
            (2, 0x004) => {}
            (2, 0x105) => {
                let words = exact(w)?;
                if bits(w[0], 8, 8) == 0 || self.registers.allows() {
                    self.media.walk(&words, self.state.pool, &self.bases, &self.memory, &self.textures, &self.registers, self.crew)?;
                }
            }
            (3, 0x200) => self.control(exact(w)?)?,
            (3, 0x300) => self.primitives(w)?,
            (3, 0x000..=LAST_STATE | 0x100..=LAST_FIXED) => self.state.keep(kind, w)?,
            _ => return Err(NOT_KNOWN),
        }
        Ok(())
    }

    /// STATE_BASE_ADDRESS.
    fn bases(&mut self, w: [u32; 22]) {
        let b = &mut self.bases;
        let places = [(1, &mut b.general), (4, &mut b.surface), (6, &mut b.dynamic), (8, &mut b.indirect), (10, &mut b.code), (16, &mut b.bindless), (19, &mut b.bindless_samplers)];
        for (n, base) in places {
            if w[n] & 1 == 1 {
                *base = address(w[n] & !0xfff, w[n + 1]);
            }
        }
        if w[12] & 1 == 1 {
            b.general_size = u64::from(w[12] & !0xfff);
        }
    }

    /// PIPE_CONTROL.
    fn control(&mut self, [_, what, low, high, value @ ..]: [u32; 6]) -> Result<(), Error> {
        if bits(what, 23, 23) | bits(what, 21, 21) == 1 {
            return Err(Error::Unsupported);
        }
        // With a depth stall beside it the colours stay where they are (9:44).
        if bits(what, 12, 12) == 1 && bits(what, 13, 13) == 0 {
            self.planes.flush_of(Cache::Color, &self.memory);
        }
        if bits(what, 0, 0) == 1 {
            self.planes.flush_of(Cache::Depth, &self.memory);
        }
        if bits(what, 10, 10) == 1 {
            self.textures.forget();
        }
        self.after(bits(what, 15, 14), address(low & !7, high), value)
    }

    /// 3DPRIMITIVE.
    fn primitives(&mut self, w: &[u32]) -> Result<(), Error> {
        let [head, how, count, start, instances, first_instance, base, ref extended @ ..] = *w else { return Err(NOT_KNOWN) };
        if bits(head, 8, 8) == 1 && !self.registers.allows() {
            return Ok(());
        }
        if bits(how, 9, 9) == 1 {
            return Err(Error::Unsupported); // up to an address
        }
        let more = bits(head, 11, 11) == 1;
        let mut d = Primitives {
            random: bits(how, 8, 8) == 1,
            count,
            start,
            instances,
            first_instance,
            base,
            extended: if more { exact(extended)? } else { [0; 3] },
        };
        if bits(head, 10, 10) == 1 {
            let r = |register| self.registers.get(register);
            (d.start, d.count, d.instances, d.first_instance, d.base) = (r(0x2430), r(0x2434), r(0x2438), r(0x243c), r(0x2440));
            if more {
                d.extended = [0x2690, 0x2694, 0x2698].map(r);
            }
        }
        self.draw(&d)
    }
}
