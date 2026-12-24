//! From indices and vertex buffers to shaded vertices: the input assembly, the
//! fetch, and the vertex shader's threads.

use super::kernel::{Fault, Kernel, Payload, Scratch, read_registers};
use super::state::{self, ELEMENTS, Stage, State, address};
use crate::lock::Lock;
use crate::memory::Memory;
use crate::message::{Seat, World};
use crate::state::format::format;
use crate::state::surface::bits;
use crate::unit::{Stop, Thread};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::{Crew, Error, Format};

/// 3DPRIMITIVE.
#[derive(Clone, Copy, Debug)]
pub struct Primitives {
    /// Through the index buffer.
    pub random: bool,
    pub count: u32,
    pub start: u32,
    pub instances: u32,
    pub first_instance: u32,
    pub base: u32,
    pub extended: [u32; 3],
}

/// One point, line or triangle.
#[derive(Clone, Copy, Debug)]
pub struct Primitive {
    /// The first `Vertices::sides` of them, in the order of a front that turns
    /// as the state says.
    pub vertices: [u32; 3],
    /// Whose values are the whole primitive's.
    pub flat: u32,
    pub id: u32,
    /// The second half of a rectangle: its corners are the first, the third,
    /// and the one that no vertex is given for.
    pub half: bool,
}

/// What the vertex shader left in the URB.
pub struct Vertices {
    entries: Vec<u32>,
    /// Words of a vertex.
    size: usize,
    pub primitives: Vec<Primitive>,
    pub sides: usize,
    /// Vertices given to the pipeline, and those shaded.
    pub counts: [u64; 2],
}

impl Vertices {
    /// A word of a vertex; what lies behind its entry is nobody's.
    pub fn word(&self, vertex: u32, n: usize) -> Result<u32, Error> {
        let place = (n < self.size).then(|| self.entries[vertex as usize * self.size + n]);
        place.ok_or(Error::Invalid("a stage reads more of a vertex than it has in the URB"))
    }
}

/// A vertex to shade: its number before the base is added, and its instance.
type Which = (u32, u32);

/// Which of an instance's vertices make its primitives, and who is flat.
struct Assembly {
    topology: u32,
    flat: [u32; 3], // of triangles, lines, fans
}

const POINTS: u32 = 1;
const LINES: u32 = 2;
const LINE_STRIP: u32 = 3;
const TRIANGLES: u32 = 4;
const STRIP: u32 = 5;
const FAN: u32 = 6;
const STRIP_REVERSE: u32 = 13;
const RECTANGLES: u32 = 15;

impl Assembly {
    fn sides(&self) -> Result<usize, Error> {
        Ok(match self.topology {
            POINTS => 1,
            LINES | LINE_STRIP => 2,
            TRIANGLES | STRIP | FAN | STRIP_REVERSE | RECTANGLES => 3,
            _ => return Err(Error::Unsupported),
        })
    }

    /// The primitives of vertices without a cut between them.
    fn run(&self, run: &[u32], id: &mut u32, out: &mut Vec<Primitive>) {
        let mut add = |order: [usize; 3], flat: usize, half: bool| {
            out.push(Primitive { vertices: order.map(|n| run[n]), flat: run[flat], id: *id, half });
            // Both halves of a rectangle have one number.
            *id += u32::from(half || self.topology != RECTANGLES);
        };
        let [triangle, line, fan] = self.flat.map(|n| n as usize);
        let n = run.len();
        match self.topology {
            POINTS => (0..n).for_each(|v| add([v; 3], v, false)),
            LINES => (0..n / 2).for_each(|p| add([p * 2, p * 2 + 1, p * 2 + 1], p * 2 + line, false)),
            LINE_STRIP => (1..n).for_each(|v| add([v - 1, v, v], v - 1 + line, false)),
            TRIANGLES => (0..n / 3).for_each(|p| add([p * 3, p * 3 + 1, p * 3 + 2], p * 3 + triangle, false)),
            RECTANGLES => {
                for p in 0..n / 3 {
                    let order = [p * 3, p * 3 + 1, p * 3 + 2];
                    add(order, p * 3 + triangle, false);
                    add(order, p * 3 + triangle, true);
                }
            }
            FAN => (2..n).for_each(|v| add([0, v - 1, v], [0, v - 1, v][fan], false)),
            // Every other triangle turns the other way round.
            _ => {
                for v in 2..n {
                    let turned = (v % 2 == 1) != (self.topology == STRIP_REVERSE);
                    add(if turned { [v - 2, v, v - 1] } else { [v - 2, v - 1, v] }, v - 2 + triangle, false);
                }
            }
        }
    }
}

/// Where a component of a fetched vertex comes from.
#[derive(Clone, Copy)]
enum From {
    Buffer { place: u32, bytes: usize, format: Format, channel: usize },
    Constant(u32),
    Vertex,
    Instance,
    Extended(usize),
}

struct Buffer {
    base: u64,
    size: u64,
    pitch: u64,
    rate: Option<u32>,
}

/// How a vertex is put together.
struct Fetch {
    /// Components one after another as the URB gets them.
    parts: Vec<From>,
    /// Of each element that a part names.
    buffers: Vec<Option<Buffer>>,
}

/// The channels a format has.
fn channels(format: Format) -> Option<usize> {
    use Format::*;
    if opos_texture::blocks(format) != 1 {
        return None;
    }
    Some(match format {
        Unknown | R24UnormX8 | Rgb9e5 | A8Unorm => return None,
        R32Float | R32Uint | R32Sint | R16Float | R16Unorm | R16Uint | R16Snorm | R16Sint | R8Unorm | R8Uint | R8Snorm | R8Sint => 1,
        Rg32Float | Rg32Uint | Rg32Sint | Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint | Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint => 2,
        Rgb32Float | Rgb32Uint | Rgb32Sint | R11g11b10Float | B5g6r5Unorm | Bgrx8Unorm | Bgrx8Srgb => 3,
        _ => 4,
    })
}

impl Fetch {
    fn new(s: &State) -> Result<Fetch, Error> {
        let [flags, _] = s.get(state::VF)?;
        if s.elements.is_empty() {
            return Err(Error::Invalid("a draw without a right 3DSTATE_VERTEX_ELEMENTS"));
        }
        let mut elements: Vec<[From; 4]> = Vec::new();
        let mut buffers = Vec::new();
        for (n, &[place, control]) in s.elements.iter().enumerate() {
            if bits(place, 25, 25) == 0 {
                break;
            }
            if bits(place, 15, 15) == 1 {
                return Err(Error::Unsupported); // an edge flag
            }
            // What takes nothing from memory needs neither buffer nor format.
            let control_of = |c: usize| bits(control, 30 - 4 * c as u32, 28 - 4 * c as u32);
            let fetches = (0..4).any(|c| control_of(c) == 1);
            buffers.push(if fetches { buffer(s, n as u32, bits(place, 31, 26))? } else { None });
            let mut next = 0;
            let mut element = [From::Constant(0); 4];
            for (c, to) in element.iter_mut().enumerate() {
                *to = match control_of(c) {
                    0 | 2 => From::Constant(0),
                    1 => {
                        next += 1;
                        let format = format(bits(place, 24, 16))?;
                        let known = channels(format).ok_or(Error::Unsupported)?;
                        if next > known {
                            return Err(Error::Invalid("a vertex element of more components than its format has"));
                        }
                        From::Buffer { place: n as u32, bytes: opos_texture::bytes(format) as usize, format, channel: next - 1 }
                    }
                    3 => From::Constant(1f32.to_bits()),
                    4 => From::Constant(1),
                    _ => return Err(Error::Invalid("a vertex element of a reserved component")),
                };
            }
            elements.push(element);
        }

        // Numbers the hardware makes, put over the elements or behind them.
        let [_, ids] = s.get(state::VF_SGVS)?;
        let [_, more, last] = s.get(state::VF_SGVS_2)?;
        let extended = |word: u32, source: u32, n: usize, other: usize| From::Extended(if bits(word, source, source) == 1 { other } else { n });
        let made = [
            (ids >> 16, From::Instance),
            (ids, From::Vertex),
            (more >> 16, extended(more, 28, 1, 3)),
            (more, extended(more, 12, 0, 4)),
            (last, From::Extended(2)),
        ];
        for (word, from) in made.into_iter().filter(|(word, _)| bits(*word, 15, 15) == 1) {
            let at = bits(word, 5, 0) as usize;
            if at >= ELEMENTS {
                return Err(Error::Invalid("a number of the hardware's in an element that is not there"));
            }
            if elements.len() <= at {
                elements.resize(at + 1, [From::Constant(0); 4]);
            }
            elements[at][bits(word, 14, 13) as usize] = from;
        }

        let packed = if bits(flags, 9, 9) == 1 { Some(s.get::<5>(state::PACKING)?) } else { None };
        let kept = |n: usize, c: usize| packed.is_none_or(|p| n >= 32 || p[1 + n / 8] >> (n % 8 * 4 + c) & 1 == 1);
        let parts = elements.iter().enumerate().flat_map(|(n, e)| (0..4).filter(move |c| kept(n, *c)).map(|c| e[c])).collect();
        Ok(Fetch { parts, buffers })
    }

    fn vertex(&self, s: &State, d: &Primitives, memory: &Memory, (vertex, instance): Which) -> Result<Vec<u32>, Error> {
        let [flags, _] = s.get(state::VF)?;
        // Counted from 0, but where the state asks for the offset.
        let first = if d.random { d.base } else { d.start };
        let offset = |bit: u32, by: u32| if bits(flags, bit, bit) == 1 { by } else { 0 };
        self.parts
            .iter()
            .map(|part| {
                Ok(match *part {
                    From::Constant(value) => value,
                    From::Vertex => vertex.wrapping_add(offset(11, first)),
                    From::Instance => instance.wrapping_add(offset(13, d.first_instance)),
                    From::Extended(3) => d.first_instance,
                    From::Extended(4) => first,
                    From::Extended(n) => d.extended[n],
                    From::Buffer { place, bytes, format, channel } => {
                        let Some(b) = &self.buffers[place as usize] else { return Ok(0) };
                        let row = match b.rate {
                            None => vertex.wrapping_add(first),
                            Some(rate) => d.first_instance.wrapping_add(instance.checked_div(rate).unwrap_or(0)),
                        };
                        let at = u64::from(row) * b.pitch + u64::from(bits(s.elements[place as usize][0], 11, 0));
                        if at + bytes as u64 > b.size {
                            return Ok(0);
                        }
                        let mut texel = [0; 16];
                        memory.read(b.base + at, &mut texel[..bytes]);
                        opos_texture::load(format, &texel[..bytes])[channel]
                    }
                })
            })
            .collect()
    }
}

/// The buffer an element reads; none: it reads zeros.
fn buffer(s: &State, element: u32, number: u32) -> Result<Option<Buffer>, Error> {
    let &[head, low, high, size] = s.buffers.get(&number).ok_or(Error::Invalid("a vertex element of a buffer the batch does not set"))?;
    let [flags, rate] = s.instancing.get(&element).copied().unwrap_or_default();
    if bits(flags, 9, 9) == 1 {
        return Err(Error::Unsupported);
    }
    let rate = (bits(flags, 8, 8) == 1).then_some(rate);
    Ok((bits(head, 13, 13) == 0).then(|| Buffer { base: address(low, high), size: size.into(), pitch: bits(head, 11, 0).into(), rate }))
}

/// The draw's vertices in their order, `None` where an index cuts.
fn indices(s: &State, d: &Primitives, memory: &Memory) -> Result<Vec<Option<u32>>, Error> {
    let [flags, cut] = s.get(state::VF)?;
    if bits(flags, 14, 14) == 1 || bits(flags, 10, 10) == 1 {
        return Err(Error::Unsupported);
    }
    if !d.random {
        return Ok((0..d.count).map(Some).collect());
    }
    let [_, kind, low, high, size] = s.get(state::INDEX_BUFFER)?;
    let bytes = 1usize << bits(kind, 9, 8);
    if bytes > 4 {
        return Err(Error::Invalid("indices of a reserved format"));
    }
    let base = address(low, high);
    let cuts = bits(flags, 8, 8) == 1;
    let index = |n: u32| {
        let at = (u64::from(d.start) + u64::from(n)) * bytes as u64;
        let mut index = [0; 4];
        if at + bytes as u64 <= u64::from(size) {
            memory.read(base + at, &mut index[..bytes]);
        }
        let index = u32::from_le_bytes(index);
        (!cuts || index != cut).then_some(index)
    };
    Ok((0..d.count).map(index).collect())
}

/// Vertices a draw may have here, all its instances together.
const MOST: u64 = 1 << 24;

/// Vertices a thread shades.
const LANES: usize = 8;

/// Vertices, primitives, and all of them shaded.
pub fn vertices(s: &State, d: &Primitives, world: &World, crew: &dyn Crew) -> Result<Vertices, Error> {
    let [_, _, _, last] = s.get(state::SF)?;
    let flat = [bits(last, 30, 29), bits(last, 28, 27), bits(last, 26, 25)];
    if flat[0] > 2 || flat[1] > 1 || flat[2] > 2 {
        return Err(Error::Invalid("a provoking vertex that is not there"));
    }
    let assembly = Assembly { topology: bits(s.word(state::VF_TOPOLOGY)?, 5, 0), flat };
    let sides = assembly.sides()?;

    if u64::from(d.count) * u64::from(d.instances) > MOST {
        return Err(Error::Unsupported);
    }
    // Each vertex once an instance.
    let order = indices(s, d, world.memory)?;
    let mut all: Vec<Which> = Vec::new();
    let mut primitives = Vec::new();
    for instance in 0..d.instances {
        let mut known = BTreeMap::new();
        let mut id = 0;
        for run in order.split(|v| v.is_none()) {
            let run: Vec<u32> = run
                .iter()
                .flatten()
                .map(|v| {
                    *known.entry(*v).or_insert_with(|| {
                        all.push((*v, instance));
                        all.len() as u32 - 1
                    })
                })
                .collect();
            assembly.run(&run, &mut id, &mut primitives);
        }
    }
    let given = order.iter().flatten().count() as u64 * u64::from(d.instances);
    let (entries, size) = shade(s, d, world, crew, &all)?;
    Ok(Vertices { entries, size, primitives, sides, counts: [given, all.len() as u64] })
}

/// Runs the vertex shader; its entries in words one after another, and an
/// entry's size.
fn shade(s: &State, d: &Primitives, world: &World, crew: &dyn Crew, all: &[Which]) -> Result<(Vec<u32>, usize), Error> {
    let fetch = Fetch::new(s)?;
    let [_, low, high, _, scratch, _, data, control, _] = s.get(state::VS)?;
    if bits(control, 2, 0) != 0b101 && bits(control, 2, 0) != 0b111 {
        return Err(Error::Unsupported); // no vertex shader, or one that is not eight lanes wide
    }
    // The newer packet's size counts where both came.
    let units = match s.get::<3>(state::URB_ALLOC_VS) {
        Ok([_, place, _]) => bits(place, 9, 0) + 1,
        Err(_) => bits(s.word(state::URB_VS)?, 24, 16) + 1,
    } as usize;
    let size = units * 16;
    if fetch.parts.len() > size {
        return Err(Error::Invalid("a vertex larger than its entry in the URB"));
    }
    let kernel = Kernel::load(world.memory, world.bases.code + (address(low, high) & !63))?;
    let constants = s.constants(Stage::Vertex)?;
    let constants: Vec<_> = constants.iter().flat_map(|(at, count)| read_registers(world.memory, *at, *count)).collect();
    let scratch = Scratch::new(scratch, bits(control, 31, 22) + 1, 1, crew.threads());
    let [start, length, skip] = [bits(data, 24, 20), bits(data, 16, 11), bits(data, 9, 4)].map(|n| n as usize);

    let fault = Fault::new();
    let done: Vec<Lock<Vec<u32>>> = all.chunks(LANES).map(|_| Lock::new(Vec::new())).collect();
    crew.run(done.len(), &|job| {
        let one = || {
            let group = &all[job * LANES..all.len().min(job * LANES + LANES)];
            let inputs = group.iter().map(|which| fetch.vertex(s, d, world.memory, *which)).collect::<Result<Vec<_>, _>>()?;
            let mut urb = vec![0u8; LANES * size * 4];
            for (input, entry) in inputs.iter().zip(urb.chunks_mut(size * 4)) {
                for (word, to) in input.iter().zip(entry.as_chunks_mut::<4>().0) {
                    *to = word.to_le_bytes();
                }
            }
            scratch.with(|space, place| {
                let mut p = Payload::new();
                p.push([0, 0, 0, world.samplers as u32 | 1 << 4 | space, world.table as u32, place(0), 0, 0])?;
                p.push(core::array::from_fn(|n| (n * units) as u32))?;
                p.skip_to(start as u32)?;
                p.extend(&constants)?;
                for word in skip * 8..(skip + length) * 8 {
                    // What the assembly did not write is not zero there.
                    p.push(core::array::from_fn(|n| inputs.get(n).and_then(|v| v.get(word)).copied().unwrap_or(0xcdcd_cdcd)))?;
                }
                let lanes = (1u32 << group.len()) - 1;
                let mut seat = Seat { urb: &mut urb, ..Seat::default() };
                match kernel.run(&mut Thread::new(0, lanes), world, &mut seat, &mut p.registers)? {
                    Stop::End => Ok(()),
                    Stop::Barrier => Err(Error::Invalid("a barrier in a vertex shader")),
                }
            })?;
            let words = urb.as_chunks::<4>().0.iter().take(group.len() * size).map(|w| u32::from_le_bytes(*w)).collect();
            done[job].with(|to| *to = words);
            Ok(())
        };
        fault.watch(one);
    });
    fault.check()?;
    let mut entries = Vec::with_capacity(all.len() * size);
    done.iter().for_each(|part| part.with(|words| entries.append(words)));
    Ok((entries, size))
}
