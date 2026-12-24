//! What a thread's messages do: the shared functions around an execution unit.
//!
//! * `sampler`: textures.
//! * `data`: the data ports: buffers, stateless memory, shared and scratch
//!   memory, images, atomics.
//! * `urb`: what goes from one stage to the next.
//! * `target`: a pixel shader's colours, coverage and depth.
//! * `interpolate`: where in a pixel a value is taken.

mod data;
mod interpolate;
mod sampler;
mod target;
mod urb;

use crate::memory::Memory;
use crate::state::surface::Surface;
use crate::textures::Textures;
use crate::unit::Registers;
use opos_gputypes::Error;
use opos_xe_isa::{File, Instr, Operand};

pub use interpolate::{Pixels, moved};
pub use target::{Outputs, SLOTS};

/// The binding table entry that says where the state is instead of its number.
const BINDLESS: u32 = 252;

/// STATE_BASE_ADDRESS, and what else messages find their state by.
#[derive(Clone, Copy, Default, Debug)]
pub struct Bases {
    pub general: u64,
    pub general_size: u64,
    pub surface: u64,
    pub dynamic: u64,
    pub indirect: u64,
    pub code: u64,
    pub bindless: u64,
    pub bindless_samplers: u64,
}

/// Where the pool of 3DSTATE_BINDING_TABLE_POOL_ALLOC lies, and its bytes.
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    pub base: u64,
    pub size: u64,
}

/// A stage's binding table, found and read by the table of volume 9, page
/// 522.
#[derive(Clone, Copy, Debug)]
pub struct Table {
    /// From the base it counts from: the surface states', or the pool's.
    pub offset: u32,
    base: u64,
    /// Its entries have 16 bits, which stand for bits 21 to 6 of a state's
    /// place; else 32, for bits 31 to 6.
    half: bool,
    /// The pool's bytes: behind them all reads give 0 (2a:19).
    end: u64,
}

impl Table {
    /// `pointer` as a packet holds it; `aligned`: tables lie at multiples of
    /// 256 bytes (GT_MODE, 2c:1098).
    pub fn new(pointer: u32, pool: Option<Pool>, aligned: bool, surface: u64) -> Table {
        // The packet's bits 15 to 5 stand for bits 15:5, 16:6 or 18:8.
        let up = if aligned { 3 } else { u32::from(pool.is_some()) };
        let (base, end) = pool.map_or((surface, u64::MAX), |p| (p.base, p.size));
        Table { offset: (pointer & 0xffe0) << up, base, half: pool.is_some() && !aligned, end }
    }

    /// Entry `n`: where a state lies, from the surface states' base.
    fn entry(&self, n: u32, memory: &Memory) -> u64 {
        let (bytes, at) = (if self.half { 2 } else { 4 }, |bytes| u64::from(self.offset + n * bytes));
        let at = at(bytes);
        if at + u64::from(bytes) > self.end {
            return 0;
        }
        let word = memory.word(self.base + (at & !3));
        if self.half { u64::from(word >> (at & 2) * 8 & 0xffff) << 6 } else { u64::from(word & !63) }
    }
}

/// What all threads of a draw or a dispatch share.
pub struct World<'a> {
    pub memory: &'a Memory<'a>,
    pub textures: &'a Textures,
    pub bases: Bases,
    /// The stage's binding table and its samplers.
    pub table: Table,
    pub samplers: u64,
}

/// What one thread has for itself; what its stage lacks is empty.
#[derive(Default)]
pub struct Seat<'a> {
    /// The URB from handle 0 on.
    pub urb: &'a mut [u8],
    /// The group's shared memory.
    pub shared: &'a mut [u8],
    pub pixels: Option<&'a Pixels>,
    pub outputs: Option<&'a mut Outputs>,
}

/// Registers the longest message has.
const LONGEST: usize = 15 + 31;

/// A message on its way: what was sent, since its answer may land on the same
/// registers, and where the answer goes.
struct Message<'a> {
    descriptor: u32,
    extended: u32,
    /// The slots that run, from the first.
    live: u32,
    sent: [[u8; 32]; LONGEST],
    length: usize,
    answer: usize,
    registers: &'a mut Registers,
}

impl Message<'_> {
    fn bits(&self, high: u32, low: u32) -> u32 {
        crate::state::surface::bits(self.descriptor, high, low)
    }

    fn answers(&self) -> usize {
        self.bits(24, 20) as usize
    }

    fn header(&self) -> bool {
        self.bits(19, 19) == 1
    }

    /// The message's word `n`, eight a register.
    fn word(&self, n: usize) -> u32 {
        let [a, b, c, d] = self.sent[n / 8][n % 8 * 4..][..4] else { unreachable!() };
        u32::from_le_bytes([a, b, c, d])
    }

    fn give_word(&mut self, n: usize, value: u32) {
        self.registers[self.answer + n / 8][n % 8 * 4..][..4].copy_from_slice(&value.to_le_bytes());
    }

    /// The lengths a message must have.
    fn expect(&self, length: usize, answers: usize) -> Result<(), Error> {
        if self.length != length {
            return Err(Error::Invalid("a message of another length than its kind has"));
        }
        if self.answers() != answers {
            return Err(Error::Invalid("an answer of another length than its kind has"));
        }
        Ok(())
    }

    fn slots(&self) -> impl Iterator<Item = usize> + use<> {
        let live = self.live;
        (0..32).filter(move |slot| live >> slot & 1 == 1)
    }
}

impl World<'_> {
    /// Does what a thread sends; `lanes` are the thread's that run.
    pub fn send(&self, seat: &mut Seat, i: &Instr, words: [u32; 2], registers: &mut Registers, lanes: u32) -> Result<(), Error> {
        let message = i.message.ok_or(Error::Invalid("a message without a word on it"))?;
        let from = |o: Option<Operand>| match o {
            Some(Operand::Reg { file: File::Grf, reg, .. }) => reg as usize,
            _ => 0,
        };
        let blocks = [(from(i.src[0]), (words[0] >> 25 & 15) as usize), (from(i.src[1]), (words[1] >> 6 & 31) as usize)];
        let mut m = Message {
            descriptor: words[0],
            extended: words[1],
            live: lanes >> i.first_lane,
            sent: [[0; 32]; LONGEST],
            length: blocks[0].1 + blocks[1].1,
            answer: from(Some(i.dst)),
            registers,
        };
        if blocks.iter().any(|(first, count)| first + count > m.registers.len()) || m.answer + m.answers() > m.registers.len() {
            return Err(Error::Invalid("a message beyond the registers"));
        }
        let taken = blocks.iter().flat_map(|&(first, count)| first..first + count);
        for (to, from) in m.sent.iter_mut().zip(taken) {
            *to = m.registers[from];
        }
        match message.unit {
            2 => self.sample(&mut m),
            3 => gateway(&m),
            5 => target::target(&m, seat, i),
            6 => urb::urb(&mut m, seat),
            // The thread's last word: its registers are free again.
            7 if message.end => Ok(()),
            9 | 10 | 12 => self.data(&mut m, message.unit, seat),
            11 => interpolate::interpolate(&mut m, seat),
            4 => Err(Error::Unsupported),
            _ => Err(Error::Invalid("a message to a unit that is not there")),
        }
    }

    /// The surface's state a message names.
    fn surface(&self, m: &Message) -> Result<Surface, Error> {
        let at = match m.bits(7, 0) {
            BINDLESS => self.bases.bindless + u64::from(m.extended >> 12) * 64,
            n => return self.entry(n),
        };
        Surface::parse(&self.memory.words(at))
    }

    /// The surface of a binding table's entry.
    pub fn entry(&self, n: u32) -> Result<Surface, Error> {
        if n >= 240 {
            return Err(Error::Invalid("a message to a reserved surface"));
        }
        Surface::parse(&self.memory.words(self.bases.surface + self.table.entry(n, self.memory)))
    }
}

/// A barrier's message; the wait after it is the thread's.
fn gateway(m: &Message) -> Result<(), Error> {
    if m.bits(2, 0) != 4 {
        return Err(Error::Unsupported);
    }
    m.expect(1, 0)
}
