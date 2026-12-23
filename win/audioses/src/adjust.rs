//! A stream whose rate the program may turn (AUDCLNT_STREAMFLAGS_RATEADJUST).
//!
//! The kernel plays a stream at the rate it was opened with. So the
//! program's samples are resampled on their way into the ring, and the
//! ring's frames, which are what the kernel counts, are told apart from the
//! program's. A new rate is heard once what was written before it has been
//! played.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use opos_audio::{Resampler, Sample, from_f32, to_f32};
use opos_audioclient::Stream;

/// Frames handled at a time.
const CHUNK: usize = 256;
/// Frames of the ring for one of the program's, at the slowest rate.
pub const SLOWEST: u32 = 2;

/// Where a write ended, in frames written since the last reset.
#[derive(Clone, Copy, Default)]
struct Mark {
    ring: u64,
    program: u64,
}

pub struct Adjust {
    channels: usize,
    /// The rate the stream was opened with.
    rate: u32,
    resampler: Resampler,
    /// The ends of the writes, but for those heard before `heard`.
    marks: VecDeque<Mark>,
    heard: Mark,
    written: Mark,
    /// `CHUNK` frames before and after the resampler, and as the ring's
    /// bytes.
    from: Box<[f32]>,
    to: Box<[f32]>,
    bytes: Box<[u8]>,
}

impl Adjust {
    pub fn new(channels: usize, rate: u32) -> Adjust {
        let samples = CHUNK * channels;
        Adjust {
            channels,
            rate,
            resampler: Resampler::new(channels, rate, rate),
            marks: VecDeque::new(),
            heard: Mark::default(),
            written: Mark::default(),
            from: alloc::vec![0.0; samples].into(),
            to: alloc::vec![0.0; samples].into(),
            bytes: alloc::vec![0; samples * Sample::F32.bytes()].into(),
        }
    }

    /// What is written from now on is played at `rate` frames a second.
    pub fn set_rate(&mut self, rate: f32) {
        self.resampler.set_ratio(f64::from(rate) / f64::from(self.rate));
    }

    /// Writes the program's `bytes`, samples of `kind`, into the ring.
    pub fn write(&mut self, stream: &Stream, kind: Sample, bytes: &[u8]) {
        self.forget_before(stream.position().frames);
        for part in bytes.chunks(CHUNK * self.channels * kind.bytes()) {
            let samples = part.len() / kind.bytes();
            to_f32(kind, part, &mut self.from[..samples]);
            let mut taken = 0;
            loop {
                let (used, given) = self.resampler.run(&self.from[taken..samples], &mut self.to);
                taken += used * self.channels;
                let samples = given * self.channels;
                let bytes = &mut self.bytes[..samples * Sample::F32.bytes()];
                from_f32(Sample::F32, &self.to[..samples], bytes);
                crate::render::put(stream, given as u32, bytes);
                self.written.ring += given as u64;
                if given < CHUNK {
                    break; // the input is used up
                }
            }
            self.written.program += (samples / self.channels) as u64;
        }
        self.marks.push_back(self.written);
    }

    /// The program's frames that `ring` frames of the ring stand for.
    pub fn program(&self, ring: u64) -> u64 {
        // A position read before another thread's write moved `heard` past
        // it. The first mark may be no further than `heard` then, if that
        // write gave the ring nothing: there is no line between the two.
        if ring < self.heard.ring {
            return self.heard.program;
        }
        let mut from = self.heard;
        for to in &self.marks {
            if to.ring > ring {
                return from.program + (ring - from.ring) * (to.program - from.program) / (to.ring - from.ring);
            }
            from = *to;
        }
        from.program
    }

    /// The program's frames the mixer has taken.
    pub fn taken(&self, stream: &Stream) -> u64 {
        self.program(self.written.ring - u64::from(stream.padding()))
    }

    /// After the stream was emptied. The rate stays.
    pub fn reset(&mut self) {
        self.resampler.reset();
        self.marks.clear();
        (self.heard, self.written) = (Mark::default(), Mark::default());
    }

    fn forget_before(&mut self, ring: u64) {
        while let Some(m) = self.marks.front().copied().filter(|m| m.ring <= ring) {
            self.heard = m;
            self.marks.pop_front();
        }
    }
}
