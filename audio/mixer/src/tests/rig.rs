//! A made-up device, made-up programs, and an allocator that counts.

use crate::{Device, Engine, Entry, List, PERIOD_TIME, Shared, Voice};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::sync::atomic::{AtomicUsize, Ordering::*};
use opos_winabi::audio::*;
use std::alloc::{GlobalAlloc, Layout, System};

/// Counts what each thread allocates and frees.
struct Counting;

std::thread_local! {
    static USES: Cell<usize> = const { Cell::new(0) };
}

/// Allocations and frees of this thread so far.
pub fn heap_uses() -> usize {
    USES.with(Cell::get)
}

// SAFETY: the system's allocator, with a counter beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _ = USES.try_with(|u| u.set(u.get() + 1));
        // SAFETY: the caller's promise.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let _ = USES.try_with(|u| u.set(u.get() + 1));
        // SAFETY: the caller's promise.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

/// xorshift64*, seeded, so a failure replays.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 16) % n
    }
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 40) as u8).collect()
    }
    /// Samples of `kind` that are loud but sane.
    pub fn samples(&mut self, kind: u32, n: usize) -> Vec<u8> {
        if kind == SAMPLE_F32 {
            (0..n).flat_map(|_| ((self.below(1 << 24) as f32 / (1 << 23) as f32) - 1.0).to_le_bytes()).collect()
        } else {
            self.bytes(n * bytes_of(kind))
        }
    }
}

pub fn bytes_of(kind: u32) -> usize {
    match kind {
        SAMPLE_U8 => 1,
        SAMPLE_I16 => 2,
        SAMPLE_I24 => 3,
        _ => 4,
    }
}

pub const FULL: Level = Level { volume: 1.0, muted: 0 };

pub fn format(rate: u32, channels: u32, sample: u32, ring: u32) -> StreamFormat {
    StreamFormat { rate, channels, mask: 0, sample, ring, flags: 0, session: [0; 16] }
}

/// A section's memory; `gone` counts those that were released.
struct Section {
    base: usize,
    layout: Layout,
    gone: Arc<AtomicUsize>,
}

impl Drop for Section {
    fn drop(&mut self) {
        self.gone.fetch_add(1, SeqCst);
        // SAFETY: allocated by `Program::made` with this layout.
        unsafe { std::alloc::dealloc(self.base as *mut u8, self.layout) };
    }
}

/// A program with a stream: its side of the ring and what it still has to
/// write.
pub struct Program {
    pub voice: Arc<Voice>,
    pub format: StreamFormat,
    pub id: u32,
    pub epoch: u32,
    pub running: bool,
    pub volume: [f32; MAX_CHANNELS],
    pub session: Level,
    pub data: Vec<u8>,
    pub written: u64,
    base: *mut u8,
}

impl Program {
    pub fn new(id: u32, format: StreamFormat, data: Vec<u8>) -> Program {
        Program::counted(id, format, data, &Arc::new(AtomicUsize::new(0)))
    }

    /// `gone` counts the views that were released.
    pub fn counted(id: u32, format: StreamFormat, data: Vec<u8>, gone: &Arc<AtomicUsize>) -> Program {
        let ring = format.ring as usize * bytes_of(format.sample) * format.channels as usize;
        let layout = Layout::from_size_align(RING_DATA + ring, 4096).unwrap();
        // SAFETY: a fresh zeroed block, which its owner frees.
        let (base, shared) = unsafe {
            let base = std::alloc::alloc_zeroed(layout);
            (base, Shared::new(base, ring, Box::new(Section { base: base as usize, layout, gone: gone.clone() })))
        };
        let voice = Arc::new(Voice::new(&format, shared, 0, 0).unwrap());
        Program { voice, format, id, epoch: 1, running: true, volume: [1.0; MAX_CHANNELS], session: FULL, data, written: 0, base }
    }

    /// The same stream in the hands of a new mixer, told what DONE last said.
    pub fn taken_over(&mut self, last: &StreamDone) {
        let ring = self.format.ring as usize * self.frame();
        // SAFETY: the old voice, kept by the new one, keeps the memory.
        let shared = unsafe { Shared::new(self.base, ring, Box::new(self.voice.clone())) };
        self.voice = Arc::new(Voice::new(&self.format, shared, last.played, last.starved).unwrap());
    }

    pub fn ring(&self) -> &Ring {
        // SAFETY: the voice keeps the memory.
        unsafe { &*self.base.cast::<Ring>() }
    }

    /// The ring's bytes, for a program that misbehaves.
    pub fn samples(&self) -> *mut u8 {
        // SAFETY: inside the block.
        unsafe { self.base.add(RING_DATA) }
    }

    pub fn frame(&self) -> usize {
        bytes_of(self.format.sample) * self.format.channels as usize
    }

    /// Writes up to `most` frames of what is left, as much as fits.
    pub fn write(&mut self, most: u64) {
        let ring = u64::from(self.format.ring);
        let room = ring - (self.written - self.ring().read.load(Acquire));
        let left = (self.data.len() / self.frame()) as u64 - self.written;
        for n in self.written..self.written + most.min(room).min(left) {
            let f = self.frame();
            // SAFETY: inside the ring; no other thread runs in these tests.
            unsafe { core::ptr::copy_nonoverlapping(self.data[n as usize * f..].as_ptr(), self.samples().add((n % ring) as usize * f), f) };
        }
        self.written += most.min(room).min(left);
        self.ring().written.store(self.written, Release);
    }

    pub fn entry(&self) -> Entry {
        Entry { voice: self.voice.clone(), id: self.id, epoch: self.epoch, running: self.running, volume: self.volume, session: self.session }
    }
}

/// A list of `programs` with master volume `master`.
pub fn list(programs: &[Program], master: Level) -> Box<List> {
    List::new(7, master, 0, programs.iter().map(Program::entry).collect())
}

/// A device that plays its buffer into `heard`.
pub struct Card {
    buffer: Vec<u8>,
    pub bits: u32,
    pub position: u64,
    /// The time, in 100 ns.
    pub time: u64,
    /// Interrupts that came late, and those that did not come yet.
    pub late: u32,
    pub missing: u64,
    pub heard: Vec<u8>,
}

impl Card {
    pub fn new(bits: u32) -> Card {
        let frame = if bits == BITS_16 { 4 } else { 8 };
        Card { buffer: alloc::vec![0; frame * (PERIOD * PERIODS) as usize], bits, position: 0, time: 1_000_000, late: 0, missing: 0, heard: Vec::new() }
    }

    pub fn device(&mut self) -> Device {
        // SAFETY: the buffer lives as long as the card, and the tests drop
        // the engine first or use it no more.
        unsafe { Device::new(self.buffer.as_mut_ptr(), self.buffer.len(), self.bits) }.unwrap()
    }

    pub fn frame(&self) -> usize {
        if self.bits == BITS_16 { 4 } else { 8 }
    }

    /// Plays `frames` more.
    pub fn play(&mut self, frames: u64) {
        let f = self.frame();
        for n in self.position..self.position + frames {
            let at = (n % u64::from(PERIOD * PERIODS)) as usize * f;
            self.heard.extend_from_slice(&self.buffer[at..at + f]);
        }
        let before = self.position;
        self.position += frames;
        // Exact at every period boundary.
        self.time += self.position * PERIOD_TIME / u64::from(PERIOD) - before * PERIOD_TIME / u64::from(PERIOD);
    }

    pub fn now(&self) -> OutputNow {
        let periods = self.position / u64::from(PERIOD) - self.missing;
        let since = (self.position % u64::from(PERIOD)) * PERIOD_TIME / u64::from(PERIOD);
        OutputNow { periods, period_time: self.time - since, position: self.position, time: self.time, serial: 0, late: self.late }
    }

    /// Opens on `engine`, fills its first periods and starts.
    pub fn start(&mut self, engine: &mut Engine, list: &List) {
        engine.open(self.device());
        let t = self.time;
        engine.pass(list, &self.now(), || t);
        engine.started();
    }

    /// One pass now, done at once.
    pub fn pass<'a>(&self, engine: &'a mut Engine, list: &List) -> crate::Report<'a> {
        let now = self.now();
        engine.pass(list, &now, || now.time)
    }
}
