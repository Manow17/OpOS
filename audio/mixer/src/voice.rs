//! One stream as the mixer sees it.
//!
//! The way of a program's samples: out of the ring, to `f32`, through one
//! matrix that holds the channel layout and all volumes, to stereo; then,
//! only where the rate is not the mix's, through the resampler. One channel
//! is the same on both sides, so it is resampled once and doubled after.
//!
//! What the mixer read is counted here and not taken from the ring, whose
//! `read` counter the program can overwrite; the ring only gets a copy. Only
//! a mixer that takes over from one that died starts from what it finds.

use crate::shared::Shared;
use crate::{factor, level, memory};
use alloc::boxed::Box;
use core::cell::UnsafeCell;
use core::sync::atomic::Ordering::{Acquire, Release};
use opos_audio::{Matrix, Ramp, Resampler, Sample, to_f32};
use opos_winabi::audio::{self, Level, MAX_CHANNELS, PERIOD, RATE, StreamDone, StreamFormat};

/// Frames copied out of a ring at a time.
pub(crate) const BLOCK: usize = PERIOD as usize;
/// Samples beyond this are nonsense; kept finite, they cannot turn the mix
/// of the other programs into "not a number".
const LOUDEST: f32 = 1024.0;

/// Room for a block on its way out of a ring, shared by all voices.
pub(crate) struct Scratch {
    bytes: Box<[u8]>,
    samples: Box<[f32]>,
}

impl Scratch {
    pub(crate) fn new() -> Scratch {
        Scratch { bytes: memory(BLOCK * MAX_CHANNELS * 4, 0), samples: memory(BLOCK * MAX_CHANNELS, 0.0) }
    }
}

/// A stream. Made and freed by the second thread, used by the mixing
/// thread alone.
pub struct Voice {
    format: StreamFormat,
    sample: Sample,
    frame: usize,
    shared: Shared,
    /// The channel layout to stereo, without volumes.
    layout: [[f32; MAX_CHANNELS]; 2],
    state: UnsafeCell<State>,
}

// SAFETY: `state` is reached only through `Voice::state`, whose callers are
// the one mixing thread.
unsafe impl Sync for Voice {}

/// What only the mixing thread touches.
pub(crate) struct State {
    epoch: Option<u32>,
    running: bool,
    /// What was played before the stream first runs under this mixer; None
    /// once it did.
    before: Option<u64>,
    /// Where the ring stood then, and the frames taken from it since
    /// (loopback: put into it).
    base: u64,
    moved: u64,
    /// Of them, those that are in the mix, and the frames mixed meanwhile.
    played: u64,
    mixed: u64,
    /// Mixed frames of silence (loopback: frames that found no room), those
    /// of an earlier mixer included.
    starved: u64,
    starved_before: u64,
    /// The layout times the volumes, as last used. To both sides, or to one
    /// where they are the same and are resampled.
    matrix: Matrix,
    resample: Option<Box<Resample>>,
    peak: [f32; 2],
}

struct Resample {
    filter: Resampler,
    /// Frames read and not yet taken by the filter, both of as many channels
    /// as the voice's matrix gives.
    pending: Box<[f32]>,
    held: usize,
    /// Input frames for an output frame.
    ratio: f64,
    /// Frames of silence given since the last one of the program's.
    silence: usize,
}

impl Voice {
    /// The stream of `format` over `shared`, which has `played` and `starved`
    /// frames behind it; None if the format is not one the kernel lets
    /// through.
    pub fn new(format: &StreamFormat, shared: Shared, played: u64, starved: u64) -> Option<Voice> {
        let (sample, frame) = (sample_of(format)?, frame_of(format)?);
        let channels = format.channels as usize;
        let loopback = format.flags & audio::LOOPBACK != 0;
        if !(1..=MAX_CHANNELS).contains(&channels) || !(1_000..=200_000).contains(&format.rate) || format.ring == 0 {
            return None;
        }
        if loopback && (sample != Sample::F32 || channels != 2 || format.rate != RATE) {
            return None;
        }
        if shared.ring_bytes() != format.ring as usize * frame {
            return None;
        }
        shared.touch();
        let sides = if channels == 1 && format.rate != RATE { 1 } else { 2 };
        let resample = (format.rate != RATE).then(|| {
            let ratio = f64::from(format.rate) / f64::from(RATE);
            let most = (BLOCK as f64 * ratio) as usize + 2 + BLOCK;
            let mut filter = Resampler::new(sides, format.rate, RATE);
            // Run once, so that all of its memory is there before a pass.
            filter.run(&[0.0; 16], &mut [0.0; 16]);
            filter.reset();
            Box::new(Resample {
                filter,
                pending: memory(most * sides, 0.0),
                held: 0,
                ratio,
                silence: usize::MAX,
            })
        });
        // Both rows are the same for one channel; without a second side the
        // second row counts for nothing.
        let matrix = Matrix::standard(channels, format.mask, 2);
        let state = State {
            epoch: None,
            running: false,
            before: Some(played),
            base: 0,
            moved: 0,
            played: 0,
            mixed: 0,
            starved,
            starved_before: starved,
            matrix: Matrix { from: channels, to: sides, gains: matrix.gains },
            resample,
            peak: [0.0; 2],
        };
        Some(Voice { format: *format, sample, frame, shared, layout: matrix.gains, state: UnsafeCell::new(state) })
    }

    /// The ring's counters, as the program sees them.
    pub fn counters(&self) -> &audio::Ring {
        self.shared.counters()
    }

    pub fn loopback(&self) -> bool {
        self.format.flags & audio::LOOPBACK != 0
    }

    /// # Safety
    /// Only the mixing thread calls this, and holds one result at a time.
    #[allow(clippy::mut_from_ref)]
    pub(crate) unsafe fn state(&self) -> &mut State {
        // SAFETY: the caller's promise.
        unsafe { &mut *self.state.get() }
    }

    /// The start of a pass.
    pub(crate) fn begin(&self, s: &mut State, epoch: u32, running: bool, volume: &[f32; MAX_CHANNELS], session: &Level) {
        if s.epoch.is_some_and(|e| e != epoch) {
            // RESET: the program starts its counters again.
            (s.before, s.base, s.moved, s.played, s.mixed) = (None, 0, 0, 0, 0);
            (s.starved, s.starved_before) = (0, 0);
            if let Some(r) = &mut s.resample {
                r.quiet();
            }
        }
        s.epoch = Some(epoch);
        s.peak = [0.0; 2];
        if running && s.before.take().is_some() {
            // Where the mixer before this one stopped. Not looked at sooner:
            // the program may only now be done with a RESET.
            let c = self.shared.counters();
            s.base = if self.loopback() { &c.written } else { &c.read }.load(Acquire);
        }
        if running && !s.running {
            // Nothing sounded before, so nothing can click.
            s.matrix.gains = self.gains(volume, session);
        }
        s.running = running;
    }

    /// Mixes the voice's next period into `out` (stereo, zeros); whether
    /// that may hold anything else now.
    pub(crate) fn mix(&self, s: &mut State, scratch: &mut Scratch, volume: &[f32; MAX_CHANNELS], session: &Level, out: &mut [f32]) -> bool {
        let target = self.gains(volume, session);
        let sounded = match s.resample.take() {
            None => self.pull(s, scratch, &target, out) > 0,
            Some(mut r) => {
                let sounded = self.resample(s, &mut r, scratch, &target, out);
                s.resample = Some(r);
                sounded
            }
        };
        s.matrix.gains = target;
        s.count((out.len() / 2) as u64, self.format.rate);
        if sounded {
            let p = peak(out);
            s.peak = [s.peak[0].max(p[0]), s.peak[1].max(p[1])];
        }
        self.shared.counters().read.store(s.at(), Release);
        sounded
    }

    /// Mixed frames of silence so far.
    pub(crate) fn starved(&self, s: &State) -> u64 {
        s.starved
    }

    /// Loopback: gives the program a period of the mix.
    pub(crate) fn record(&self, s: &mut State, scratch: &mut Scratch, mix: &[f32]) {
        let ring = u64::from(self.format.ring);
        let c = self.shared.counters();
        let waiting = s.at().wrapping_sub(c.read.load(Acquire));
        let room = if waiting > ring { ring } else { ring - waiting };
        let frames = (mix.len() / 2).min(room as usize);
        let bytes = &mut scratch.bytes[..frames * 8];
        opos_audio::from_f32(Sample::F32, &mix[..frames * 2], bytes);
        self.shared.write((s.at() % ring) as usize * 8, bytes);
        s.moved += frames as u64;
        s.starved += (mix.len() / 2 - frames) as u64;
        s.peak = peak(mix);
        c.written.store(s.at(), Release);
    }

    /// What DONE says of the stream after a pass.
    pub(crate) fn done(&self, s: &State, id: u32, epoch: u32) -> StreamDone {
        let played = match s.before {
            Some(before) => before,
            None if self.loopback() => s.at().wrapping_add(s.starved),
            None => s.base.wrapping_add(s.played),
        };
        StreamDone { played, starved: s.starved, id, epoch, peak: s.peak }
    }

    fn gains(&self, volume: &[f32; MAX_CHANNELS], session: &Level) -> [[f32; MAX_CHANNELS]; 2] {
        let all = level(session);
        let mut g = self.layout;
        for row in &mut g {
            for (g, v) in row.iter_mut().zip(volume) {
                *g *= factor(*v) * all;
            }
        }
        g
    }

    /// Takes up to `out`'s length of frames from the ring and adds them to
    /// it, the volumes moving to `target` over them; how many there were.
    /// `out` has as many channels as the matrix gives.
    fn pull(&self, s: &mut State, scratch: &mut Scratch, target: &[[f32; MAX_CHANNELS]; 2], out: &mut [f32]) -> usize {
        let ring = u64::from(self.format.ring);
        let ready = self.shared.counters().written.load(Acquire).wrapping_sub(s.at());
        // Went back, or further ahead than the ring is long: nothing.
        let ready = if ready > ring { 0 } else { ready as usize };
        let sides = s.matrix.to;
        let frames = ready.min(out.len() / sides).min(BLOCK);
        if frames == 0 {
            return 0;
        }
        let channels = self.format.channels as usize;
        let bytes = &mut scratch.bytes[..frames * self.frame];
        let samples = &mut scratch.samples[..frames * channels];
        self.shared.read((s.at() % ring) as usize * self.frame, bytes);
        s.moved += frames as u64;
        to_f32(self.sample, bytes, samples);
        if self.sample == Sample::F32 {
            // `max` and `min` give the other value for "not a number", so
            // the test comes first.
            samples.iter_mut().for_each(|x| *x = if x.is_nan() { 0.0 } else { x.clamp(-LOUDEST, LOUDEST) });
        }
        let out = &mut out[..frames * sides];
        if s.matrix.gains == *target {
            s.matrix.mix(Ramp { from: 1.0, to: 1.0 }, samples, out);
        } else {
            // From the old volumes to the new in a straight line: one falls
            // as the other rises.
            s.matrix.mix(Ramp { from: 1.0, to: 0.0 }, samples, out);
            s.matrix.gains = *target;
            s.matrix.mix(Ramp { from: 0.0, to: 1.0 }, samples, out);
        }
        frames
    }

    /// Fills `out` at the mix's rate. Where the program has nothing the
    /// filter gets silence, so the last samples still come out and what
    /// follows begins as it should. Whether anything sounded.
    fn resample(&self, s: &mut State, r: &mut Resample, scratch: &mut Scratch, target: &[[f32; MAX_CHANNELS]; 2], out: &mut [f32]) -> bool {
        let (frames, sides) = (out.len() / 2, s.matrix.to);
        let (mut given, mut sounded, mut dry) = (0, false, false);
        while given < frames {
            let want = (((frames - given) as f64 * r.ratio) as usize + 2).min(r.pending.len() / sides);
            while r.held < want && !dry {
                let room = &mut r.pending[r.held * sides..want * sides];
                let room = &mut room[..(want - r.held).min(BLOCK) * sides];
                room.fill(0.0);
                let n = self.pull(s, scratch, target, room);
                r.held += n;
                dry = n == 0;
                if n > 0 {
                    r.silence = 0;
                }
            }
            if dry && r.silence > TAIL + r.filter.latency() as usize {
                // The last sample is long out: nothing left to do.
                r.quiet();
                break;
            }
            if dry && r.held < want {
                let n = want - r.held;
                r.pending[r.held * sides..want * sides].fill(0.0);
                r.held = want;
                r.silence = r.silence.saturating_add(n);
            }
            let input = &r.pending[..r.held * sides];
            let out = &mut out[given * 2..];
            let (took, gave) = if sides == 2 {
                r.filter.run(input, out)
            } else {
                // The block that was in there is in `pending` by now.
                let one = &mut scratch.samples[..(frames - given).min(BLOCK)];
                let (took, gave) = r.filter.run(input, one);
                for (both, x) in out.chunks_exact_mut(2).zip(&one[..gave]) {
                    both.fill(*x);
                }
                (took, gave)
            };
            r.pending.copy_within(took * sides..r.held * sides, 0);
            r.held -= took;
            given += gave;
            sounded = true;
            if took == 0 && gave == 0 {
                break;
            }
        }
        sounded
    }
}

/// Input frames of silence after which a filter surely gives only silence.
const TAIL: usize = 256;

impl Resample {
    fn quiet(&mut self) {
        self.filter.reset();
        self.held = 0;
        self.silence = usize::MAX;
    }
}

impl State {
    /// The ring's counter that is ours.
    fn at(&self) -> u64 {
        self.base.wrapping_add(self.moved)
    }

    /// `frames` more were mixed: how many of the program's frames, which
    /// come at `rate`, were heard with them, and how much of all the time
    /// that was mixed they do not fill.
    fn count(&mut self, frames: u64, rate: u32) {
        self.mixed += frames;
        // Not yet out: what waits before and in the filter, less the silence
        // that came after it. While silence of before is still in there too
        // this is too much, and `played` stands still until it is out.
        let waiting = self.resample.as_ref().map_or(0, |r| (r.held + r.filter.latency() as usize).saturating_sub(r.silence));
        self.played = self.played.max(self.moved.saturating_sub(waiting as u64));
        // The filter's own delay is no silence of the program's: so all it
        // gave counts, heard or not.
        let filled = (self.moved * u64::from(RATE)).div_ceil(u64::from(rate));
        self.starved = self.starved.max(self.starved_before + self.mixed.saturating_sub(filled));
    }
}

fn sample_of(f: &StreamFormat) -> Option<Sample> {
    Some(match f.sample {
        audio::SAMPLE_U8 => Sample::U8,
        audio::SAMPLE_I16 => Sample::I16,
        audio::SAMPLE_I24 => Sample::I24,
        audio::SAMPLE_I32 => Sample::I32,
        audio::SAMPLE_F32 => Sample::F32,
        _ => return None,
    })
}

/// Bytes of a frame; None if there is no such format.
pub fn frame_of(f: &StreamFormat) -> Option<usize> {
    let bytes = match sample_of(f)? {
        Sample::U8 => 1,
        Sample::I16 => 2,
        Sample::I24 => 3,
        Sample::I32 | Sample::F32 => 4,
    };
    (1..=MAX_CHANNELS as u32).contains(&f.channels).then(|| bytes * f.channels as usize)
}

/// The loudest sample of each side of a stereo buffer.
pub(crate) fn peak(samples: &[f32]) -> [f32; 2] {
    let louder = |a: f32, b: f32| if a > b { a } else { b };
    let (four, rest) = samples.split_at(samples.len() & !3);
    let mut m = [0.0f32; 4];
    for x in four.chunks_exact(4) {
        for (m, x) in m.iter_mut().zip(x) {
            *m = louder(x.abs(), *m);
        }
    }
    for (m, x) in m.iter_mut().zip(rest) {
        *m = louder(x.abs(), *m);
    }
    [louder(m[0], m[2]), louder(m[1], m[3])]
}
