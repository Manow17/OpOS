//! The compute walker: groups of threads that share memory and wait for each
//! other.

use super::kernel::{Fault, Kernel, Payload, Scratch, read_registers};
use super::registers::Registers;
use super::state::address;
use crate::memory::Memory;
use crate::message::{Bases, Seat, World};
use crate::state::surface::bits;
use crate::textures::Textures;
use crate::unit::{self, Stop, Thread};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::{Crew, Error};

/// What the state commands of the compute pipeline left.
#[derive(Default)]
pub struct Media {
    /// MEDIA_VFE_STATE.
    front: Option<[u32; 9]>,
    /// Where the threads' constants lie, and their bytes.
    constants: (u64, u32),
    /// The interface descriptors, and their bytes.
    descriptors: (u64, u32),
    /// STATE_COMPUTE_MODE.
    mode: u32,
}

/// Groups that a dispatch may have here.
const MOST: usize = 1 << 24;

/// GPGPU_DISPATCHDIMX, and Y and Z behind it.
const X: u32 = 0x2500;

/// A group's threads, side by side.
struct Group {
    thread: Thread,
    registers: unit::Registers,
    done: bool,
}

impl Media {
    pub fn front(&mut self, w: &[u32]) -> Result<(), Error> {
        self.front = Some(w.try_into().map_err(|_| Error::Invalid("a MEDIA_VFE_STATE of a wrong length"))?);
        Ok(())
    }

    pub fn constants(&mut self, [_, _, bytes, offset]: [u32; 4], dynamic: u64) {
        self.constants = (dynamic + u64::from(offset & !63), bits(bytes, 16, 0));
    }

    pub fn descriptors(&mut self, [_, _, bytes, offset]: [u32; 4], dynamic: u64) {
        self.descriptors = (dynamic + u64::from(offset & !63), bits(bytes, 16, 0));
    }

    /// The upper half of the word says which bits of the lower one count.
    pub fn mode(&mut self, word: u32) {
        let mask = word >> 16;
        self.mode = self.mode & !mask | word & mask;
    }

    /// GPGPU_WALKER.
    pub fn walk(&self, w: &[u32; 15], bases: &Bases, memory: &Memory, textures: &Textures, counters: &Registers, crew: &dyn Crew) -> Result<(), Error> {
        let front = self.front.ok_or(Error::Invalid("a dispatch without a MEDIA_VFE_STATE"))?;
        let number = bits(w[1], 5, 0);
        if (number + 1) * 32 > self.descriptors.1 {
            return Err(Error::Invalid("a dispatch without its interface descriptor"));
        }
        let d = memory.words::<8>(self.descriptors.0 + u64::from(number) * 32);
        if bits(d[2], 16, 16) == 1 || bits(d[6], 23, 22) != 0 {
            return Err(Error::Unsupported); // other rules for numbers, another rounding
        }

        // Threads of a group, and their lanes.
        let last = [bits(w[4], 5, 0), bits(w[4], 13, 8), bits(w[4], 21, 16)];
        let threads: u32 = last.iter().map(|n| n + 1).product();
        let width = match bits(w[4], 31, 30) {
            n @ 0..=2 => 8 << n,
            _ => return Err(Error::Invalid("a dispatch of a reserved width")),
        };
        if threads != bits(d[6], 9, 0) {
            return Err(Error::Invalid("a dispatch and its interface descriptor have two sizes of a group"));
        }
        let barrier = bits(d[6], 21, 21) == 1;
        let shared = match bits(d[6], 20, 16) {
            0 => 0,
            n @ 1..=7 => 512usize << n,
            _ => return Err(Error::Invalid("shared memory of a reserved size")),
        };
        let start = [w[5], w[8], w[11]];
        let end = if bits(w[0], 10, 10) == 1 { [0, 4, 8].map(|n| counters.get(X + n)) } else { [w[7], w[10], w[12]] };
        let size: [u32; 3] = core::array::from_fn(|n| end[n].saturating_sub(start[n]));

        // The registers after the first: from the constants' memory what all
        // threads get and then each one's own; from the walker's the other
        // way round.
        let (own, common) = (d[5] >> 16, bits(d[7], 7, 0));
        let needs = common + own * threads;
        let indirect = bits(w[2], 16, 0);
        let (from, given) = match indirect {
            0 => (self.constants.0 + u64::from(d[5] & 0xffff) * 32, self.constants.1.saturating_sub((d[5] & 0xffff) * 32)),
            bytes => (bases.indirect + u64::from(w[3] & !63), bytes),
        };
        if needs * 32 > given {
            return Err(Error::Invalid("a dispatch whose threads read behind their constants"));
        }
        let data = read_registers(memory, from, needs);
        let (all, each) = data.split_at(common as usize);

        // The pointer's bits 15 to 5; the compute mode can make them 16 to 6.
        let table = u64::from(d[4] & 0xffe0) << (self.mode >> 10 & 1);
        let world = World { memory, textures, bases: *bases, table, samplers: u64::from(d[3] & !31) };
        let kernel = Kernel::load(memory, bases.code + (address(d[0], d[1] & 0xffff) & !63))?;
        let scratch = Scratch::new(front[1], bits(front[3], 31, 16) + 1, threads, crew.threads());

        let fault = Fault::new();
        let group = |n: usize| {
            let [w0, h0] = [size[0] as usize, size[1] as usize];
            let at = [n % w0, n / w0 % h0, n / w0 / h0].map(|v| v as u32);
            let place: [u32; 3] = core::array::from_fn(|k| start[k] + at[k]);
            scratch.with(|space, place_of| {
                let mut group = Vec::with_capacity(threads as usize);
                for t in 0..threads {
                    let mut p = Payload::new();
                    let waits = u32::from(barrier) << 31;
                    p.push([0, place[0], waits, world.samplers as u32 | space, table as u32, place_of(t), place[1], place[2]])?;
                    let own = &each[(t * own) as usize..][..own as usize];
                    let order = if indirect == 0 { [all, own] } else { [own, all] };
                    order.iter().try_for_each(|r| p.extend(r))?;
                    let (x, y) = (t % (last[0] + 1), t / (last[0] + 1) % (last[1] + 1));
                    let right = if x == last[0] { w[13] } else { u32::MAX };
                    let bottom = if y == last[1] { w[14] } else { u32::MAX };
                    let lanes = right & bottom & u32::MAX >> (32 - width);
                    group.push(Group { thread: Thread::new(0, lanes), registers: p.registers, done: false });
                }
                together(&kernel, &world, &mut group, shared, barrier)
            })
        };
        let groups = size.iter().try_fold(1usize, |all, n| all.checked_mul(*n as usize)).filter(|n| *n <= MOST).ok_or(Error::Unsupported)?;
        crew.run(groups, &|n| fault.watch(|| group(n)));
        fault.check()
    }
}

/// Runs a group to its end, from barrier to barrier.
fn together(kernel: &Kernel, world: &World, group: &mut [Group], shared: usize, barrier: bool) -> Result<(), Error> {
    let mut shared = vec![0xcd; shared];
    loop {
        for g in group.iter_mut() {
            let mut seat = Seat { shared: &mut shared, ..Seat::default() };
            g.done = kernel.run(&mut g.thread, world, &mut seat, &mut g.registers)? == Stop::End;
        }
        if group.iter().all(|g| g.done) {
            return Ok(());
        }
        if !barrier {
            return Err(Error::Invalid("a barrier in a dispatch that has none"));
        }
        if group.iter().any(|g| g.done) {
            return Err(Error::Invalid("a barrier that not all threads of a group come to"));
        }
    }
}
