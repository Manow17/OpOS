//! The mixing core: a [`Voice`] per playing secondary buffer, each adding
//! itself to the one stream (48 kHz, stereo, f32) the process plays.
//!
//! Places in a buffer are counted on an axis that does not wrap: frame
//! `lap * length + offset`, as a fixed-point number ([`Place`]). Wraps, the
//! end of a one-shot buffer and playing it again are then plain sums, and
//! the result does not depend on how the stream is cut into blocks. Only
//! [`Voice::seek`] begins a new axis.
//!
//! A voice has two paths:
//!
//! * **Direct**, at an effective rate of 48 kHz: every frame is added times
//!   its gains, so at full volume exactly.
//! * **Resampled**, at any other rate. The filter's latency is not heard:
//!   the buffer is in memory, so [`Voice::prime`] reads ahead by it and the
//!   first frame that comes out lies exactly at the voice's place.
//!
//! That is also how a playing voice changes path without losing or
//! repeating anything. Direct to resampled: the filter is primed with the
//! frames around the place (those before it too, from the buffer), and its
//! first frame is the one the direct path would have given next. Resampled
//! to direct: the place, now between two frames, is rounded to the nearest,
//! a step of at most half a frame.

use alloc::boxed::Box;
use core::fmt;

use opos_audio::{Matrix, Ramp, Resampler, Sample, to_f32};
use opos_rtl::math::pow;

#[cfg(test)]
mod tests;

/// The stream's rate.
pub const RATE: u32 = 48_000;

/// What SetFrequency takes (DSBFREQUENCY_MIN and _MAX).
const RATES: (u32, u32) = (100, 200_000);
/// The Doppler factors a voice follows; beyond them it stays at the limit.
const PITCHES: (f64, f64) = (1.0 / 16.0, 16.0);
/// Mix blocks a voice remembers: 640 ms of 10 ms blocks.
const BLOCKS: usize = 64;
/// Laps [`Voice::passed`] reports at most in one call. Only buffers shorter
/// than a millisecond or so ever get there, and their events are set anyway.
const LAPS: u64 = 16;
/// Channels of a buffer that are heard: the most that can be folded to two.
const HEARD: u32 = 8;
/// Channels a buffer can have: a speaker for each bit of a mask.
const CHANNELS: u32 = 32;
/// Samples handled at a time: small enough for the arrays to be on the stack.
const SAMPLES: usize = 256;

/// Frames in 64.64 fixed point.
type Place = u128;
const ONE: Place = 1 << 64;
/// A place this close to the end is the end: rates like 44100/48000 are not
/// exact in binary, and would give one frame too many.
const NEAR: Place = ONE >> 20;

/// A buffer's bytes, which the program may be writing.
pub trait Memory {
    /// Copies the bytes from `at` on; never asked for any past the end.
    fn read(&self, at: usize, out: &mut [u8]);
}

/// A buffer's format: 1 to 32 channels, `mask` their speakers. Of more than
/// [`HEARD`] channels the first ones are heard.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub sample: Sample,
    pub channels: u32,
    pub mask: u32,
    pub rate: u32,
}

impl Format {
    /// Bytes of a frame.
    pub fn frame(&self) -> u32 {
        let sample = match self.sample {
            Sample::U8 => 1,
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::I32 | Sample::F32 => 4,
        };
        sample * self.channels
    }
}

// By hand: `Sample` has no Debug.
impl fmt::Debug for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sample = match self.sample {
            Sample::U8 => "U8",
            Sample::I16 => "I16",
            Sample::I24 => "I24",
            Sample::I32 => "I32",
            Sample::F32 => "F32",
        };
        write!(f, "{sample} x {} ({:#x}) at {}", self.channels, self.mask, self.rate)
    }
}

/// The factor of a DirectSound volume, in hundredths of a decibel: 1 from 0
/// up, silence from -10000 (DSBVOLUME_MIN) down.
pub fn factor(hundredths_of_db: i32) -> f32 {
    match hundredths_of_db {
        0.. => 1.0,
        ..=-10_000 => 0.0,
        v => pow(10.0, f64::from(v) / 2000.0).0 as f32,
    }
}

/// The gains of the left and right side: a negative `pan` makes the right
/// one quieter by so much, a positive one the left.
pub fn pan(volume: i32, pan: i32) -> [f32; 2] {
    let volume = volume.min(0);
    [factor(volume.saturating_sub(pan.max(0))), factor(volume.saturating_add(pan.min(0)))]
}

/// What one mix block gave: `frames` of the stream from `at` on, from the
/// buffer's places `from` to `to`, `step` apart.
#[derive(Clone, Copy)]
struct Block {
    at: u64,
    frames: u64,
    from: Place,
    to: Place,
    step: Place,
}

/// The last [`BLOCKS`] mix blocks, in the stream's order.
struct History {
    blocks: Box<[Block; BLOCKS]>,
    next: usize,
    count: usize,
}

impl History {
    fn new() -> History {
        let none = Block { at: 0, frames: 0, from: 0, to: 0, step: 0 };
        History { blocks: Box::new([none; BLOCKS]), next: 0, count: 0 }
    }

    /// Newest first.
    fn iter(&self) -> impl Iterator<Item = &Block> {
        (1..=self.count).map(|back| &self.blocks[(self.next + BLOCKS - back) % BLOCKS])
    }

    fn newest(&mut self) -> Option<&mut Block> {
        (self.count > 0).then(|| &mut self.blocks[(self.next + BLOCKS - 1) % BLOCKS])
    }

    fn push(&mut self, block: Block) {
        self.blocks[self.next] = block;
        self.next = (self.next + 1) % BLOCKS;
        self.count = (self.count + 1).min(BLOCKS);
    }

    /// Forgets the stream from frame `at` on: it is about to be written,
    /// again if it began anew (on another device).
    fn cut(&mut self, at: u64) {
        while let Some(block) = self.newest() {
            if block.at < at {
                if block.frames > at - block.at {
                    block.frames = at - block.at;
                    block.to = block.to.min(block.from + Place::from(block.frames) * block.step);
                }
                return;
            }
            self.next = (self.next + BLOCKS - 1) % BLOCKS;
            self.count -= 1;
        }
    }
}

/// One secondary buffer's playing.
pub struct Voice {
    format: Format,
    bytes: u32,
    /// Whole frames in the buffer.
    length: u64,
    /// Folds more than two channels to two, before the resampler.
    fold: Option<Matrix>,
    resampler: Resampler,
    /// Whether the resampler is primed and gives the voice's frames.
    resampling: bool,

    rate: u32,
    pitch: f64,
    step: Place,
    gains: [f32; 2],
    wanted: [f32; 2],

    playing: bool,
    /// Nothing was mixed since `play`: the gains need no ramp.
    fresh: bool,
    /// Where `play` or `seek` began; what lies before was not played.
    begin: u64,
    /// Where a one-shot buffer ends: always the end of a lap.
    end: Option<u64>,
    /// The next frame's place, a whole one unless resampling.
    place: Place,
    /// The place of the last frame given, `begin` before the first.
    last: Place,
    /// The next frame to read.
    fed: u64,
    /// Up to where `passed` has reported.
    told: u64,
    history: History,
}

impl Voice {
    /// Allocates all a voice ever needs. A last part of a frame in `bytes`
    /// is never played.
    pub fn new(format: Format, bytes: u32) -> Voice {
        let format = Format { channels: format.channels.clamp(1, CHANNELS), rate: format.rate.clamp(RATES.0, RATES.1), ..format };
        let heard = format.channels.min(HEARD);
        let mut voice = Voice {
            format,
            bytes,
            length: u64::from(bytes / format.frame()),
            fold: (heard > 2).then(|| Matrix::standard(heard as usize, lowest(format.mask, heard), 2)),
            resampler: Resampler::new(format.channels.min(2) as usize, format.rate, RATE),
            resampling: false,
            rate: format.rate,
            pitch: 1.0,
            step: ONE,
            gains: [1.0; 2],
            wanted: [1.0; 2],
            playing: false,
            fresh: true,
            begin: 0,
            end: None,
            place: 0,
            last: 0,
            fed: 0,
            told: 0,
            history: History::new(),
        };
        voice.tune();
        voice
    }

    /// Plays from the cursor on; a playing voice only starts or stops
    /// looping, and then finishes the present lap. `at` is the stream's
    /// frame at which the next `mix` begins.
    pub fn play(&mut self, looping: bool, at: u64) {
        if self.length == 0 {
            return;
        }
        if !self.playing {
            self.history.cut(at);
            self.playing = true;
            self.fresh = true;
            self.start(whole(self.place));
        }
        self.end = (!looping).then(|| self.lap_end());
        self.finish(); // the next frame may already have been due in the next lap
    }

    /// Mixes no more; the cursor stays at the next frame. What is already
    /// in the stream still sounds and `heard` follows it: a caller that
    /// wants the cursor where the buffer was heard seeks there.
    pub fn stop(&mut self) {
        if self.playing {
            self.playing = false;
            self.start(whole(self.place));
        }
    }

    /// Whether `mix` still adds anything. A one-shot buffer's end is mixed
    /// before it is heard: `heard` says when it has sounded.
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Moves the cursor to the frame `byte` lies in (past the end, wrapped).
    /// `heard` gives it from now on, though the stream still holds frames
    /// from before.
    pub fn seek(&mut self, byte: u32) {
        let frame = u64::from(byte / self.format.frame()).checked_rem(self.length).unwrap_or(0);
        self.history.count = 0;
        self.told = frame;
        self.start(frame);
        self.end = self.end.map(|_| self.lap_end());
    }

    /// SetFrequency. A playing voice goes on from its place.
    pub fn set_rate(&mut self, hz: u32) {
        self.rate = hz.clamp(RATES.0, RATES.1);
        self.tune();
    }

    /// The Doppler factor, which multiplies the rate.
    pub fn set_pitch(&mut self, factor: f64) {
        self.pitch = if factor.is_nan() { 1.0 } else { factor.clamp(PITCHES.0, PITCHES.1) };
        self.tune();
    }

    /// The factors of the left and right side, reached in a straight line
    /// over the next mix block, or at once if that is the first. 0 to 4.
    pub fn set_gains(&mut self, gains: [f32; 2]) {
        self.wanted = gains.map(|gain| if gain.is_nan() { 0.0 } else { gain.clamp(0.0, 4.0) });
    }

    /// Adds this voice's next frames to `out` (stereo), which begins at the
    /// stream's frame `at`.
    pub fn mix(&mut self, memory: &dyn Memory, at: u64, out: &mut [f32]) {
        let frames = out.len() / 2;
        if !self.playing || frames == 0 {
            return;
        }
        self.history.cut(at);
        if core::mem::take(&mut self.fresh) {
            self.gains = self.wanted;
        }
        let slope = Slope {
            from: self.gains,
            step: [0, 1].map(|side| (self.wanted[side] - self.gains[side]) / frames as f32),
        };
        self.gains = self.wanted;

        if self.step != ONE && !self.resampling {
            self.prime(memory);
        } else if self.step == ONE && self.resampling {
            self.resampling = false;
            self.fed = whole(self.place + ONE / 2);
            self.place = place(self.fed);
        }
        let from = self.place;
        let due = self.due(frames);
        let out = &mut out[..2 * due];
        if self.resampling {
            self.resample(memory, &slope, out);
        } else {
            self.copy(memory, &slope, out);
        }
        if due > 0 {
            self.place = from + due as Place * self.step;
            self.last = self.place - self.step;
            self.history.push(Block { at, frames: due as u64, from, to: self.place, step: self.step });
        }
        self.finish();
    }

    /// Where the buffer is heard once the stream has played `heard` frames
    /// (a byte offset, of a whole frame), and whether it still sounds.
    pub fn heard(&self, heard: u64) -> (u32, bool) {
        let sounds = self.playing || self.history.iter().next().is_some_and(|block| heard < block.at + block.frames);
        (self.offset(self.heard_frame(heard)), sounds)
    }

    /// The byte offset up to which `mix` has read: where writing is safe.
    pub fn taken(&self) -> u32 {
        self.offset(self.end.map_or(self.fed, |end| self.fed.min(end)))
    }

    /// Calls `hit` with the index of each of the `offsets` (in bytes, rising)
    /// that was played between the previous call and the stream's frame
    /// `heard`, in the order they were played. An offset is passed once the
    /// frame it lies in has been played; one past the buffer never is.
    ///
    /// To be called at every wake-up, without offsets too: what it is not
    /// asked about it would report later.
    pub fn passed(&mut self, heard: u64, offsets: &[u32], hit: &mut dyn FnMut(usize)) {
        let now = self.heard_frame(heard);
        if now <= self.told || self.length == 0 {
            return;
        }
        let from = self.told.max(now.saturating_sub(LAPS * self.length));
        self.told = now;
        if offsets.is_empty() {
            return;
        }
        for lap in from / self.length..=(now - 1) / self.length {
            for (index, &offset) in offsets.iter().enumerate() {
                let frame = u64::from(offset / self.format.frame()).min(self.length - 1);
                if offset < self.bytes && (from..now).contains(&(lap * self.length + frame)) {
                    hit(index);
                }
            }
        }
    }

    /// The step between frames, from the rate and the pitch.
    fn tune(&mut self) {
        let ratio = self.ratio();
        self.step = (ratio * ONE as f64) as Place;
        if self.resampling {
            self.resampler.set_ratio(ratio);
        }
    }

    /// Frames of the buffer for one of the stream.
    fn ratio(&self) -> f64 {
        f64::from(self.rate) * self.pitch / f64::from(RATE)
    }

    /// Puts the cursor at a frame, before which nothing was played.
    fn start(&mut self, frame: u64) {
        self.begin = frame;
        self.place = place(frame);
        self.last = self.place;
        self.fed = frame;
        self.resampling = false;
    }

    /// Ends a voice that has no frame left before its end: the cursor and
    /// the last block then stand exactly there.
    fn finish(&mut self) {
        if let Some(end) = self.end
            && self.place + NEAR >= place(end)
        {
            self.playing = false;
            self.start(end);
            if let Some(block) = self.history.newest() {
                block.to = place(end);
            }
        }
    }

    /// The end of the lap the last frame given lies in.
    fn lap_end(&self) -> u64 {
        (whole(self.last) / self.length + 1) * self.length
    }

    /// How many of the next `frames` the voice still has.
    fn due(&self, frames: usize) -> usize {
        let Some(end) = self.end else { return frames };
        let left = place(end).saturating_sub(self.place + NEAR);
        left.div_ceil(self.step).min(frames as Place) as usize
    }

    fn heard_frame(&self, heard: u64) -> u64 {
        let mut first = self.place;
        for block in self.history.iter() {
            if heard >= block.at {
                let played = heard - block.at;
                let still = played < block.frames;
                return whole(if still { block.to.min(block.from + Place::from(played) * block.step) } else { block.to });
            }
            first = block.from;
        }
        whole(first)
    }

    fn offset(&self, frame: u64) -> u32 {
        frame.checked_rem(self.length).unwrap_or(0) as u32 * self.format.frame()
    }

    /// Channels after folding.
    fn width(&self) -> usize {
        self.format.channels.min(2) as usize
    }

    /// Frames `pull` takes at a time.
    fn chunk(&self) -> usize {
        SAMPLES / self.format.channels as usize
    }

    /// Reads the frames from `from` on, folded to `width` channels. Before
    /// the beginning and after the end there is silence.
    fn pull(&self, memory: &dyn Memory, from: i64, out: &mut [f32]) {
        let (width, channels, size) = (self.width(), self.format.channels as usize, self.format.frame() as usize);
        let end = self.end.unwrap_or(u64::MAX);
        out.fill(0.0);
        let early = (self.begin as i64 - from).clamp(0, (out.len() / width) as i64);
        let mut frame = (from + early) as u64;
        let mut out = &mut out[early as usize * width..];
        while !out.is_empty() && frame < end {
            let offset = frame % self.length;
            let run = (self.length - offset).min(end - frame).min(self.chunk() as u64) as usize;
            let run = run.min(out.len() / width);
            let (now, rest) = out.split_at_mut(run * width);
            let mut bytes = [0; 4 * SAMPLES];
            let bytes = &mut bytes[..run * size];
            memory.read(offset as usize * size, bytes);
            if let Some(fold) = &self.fold {
                let mut wide = [0.0; SAMPLES];
                let wide = &mut wide[..run * channels];
                to_f32(self.format.sample, bytes, wide);
                // The frames keep their size in the buffer; the channels
                // that are not heard are dropped here.
                if channels > fold.from {
                    (1..run).for_each(|k| wide.copy_within(k * channels..k * channels + fold.from, k * fold.from));
                }
                let wide = &wide[..run * fold.from];
                fold.mix(Ramp { from: 1.0, to: 1.0 }, wide, now);
            } else {
                to_f32(self.format.sample, bytes, now);
            }
            frame += run as u64;
            out = rest;
        }
    }

    /// The direct path: adds the next frames as they are.
    fn copy(&mut self, memory: &dyn Memory, slope: &Slope, out: &mut [f32]) {
        let width = self.width();
        let mut first = 0;
        for out in out.chunks_mut(2 * self.chunk()) {
            let frames = out.len() / 2;
            let mut input = [0.0; SAMPLES];
            let input = &mut input[..frames * width];
            self.pull(memory, self.fed as i64, input);
            slope.add(first, width, input, out);
            self.fed += frames as u64;
            first += frames;
        }
    }

    /// The other path: fills `out` from the resampler, which gets silence
    /// after the end and so gives its last frames too.
    fn resample(&mut self, memory: &dyn Memory, slope: &Slope, out: &mut [f32]) {
        let width = self.width();
        let mut done = 0;
        while 2 * done < out.len() {
            let room = (out.len() / 2 - done).min(SAMPLES / width);
            let need = (whole(room as Place * self.step) + 1).min(self.chunk() as u64) as usize;
            let (mut input, mut made) = ([0.0; SAMPLES], [0.0; SAMPLES]);
            self.pull(memory, self.fed as i64, &mut input[..need * width]);
            let (taken, given) = self.resampler.run(&input[..need * width], &mut made[..room * width]);
            if (taken, given) == (0, 0) {
                return; // a resampler that is stuck: silence, not a hang
            }
            self.fed += taken as u64;
            slope.add(done, width, &made[..given * width], &mut out[2 * done..]);
            done += given;
        }
    }

    /// Fills the resampler so that its next frame lies at the voice's place,
    /// a whole one. It is given what lies its latency before and after the
    /// place, one frame for one, and what comes out is dropped: however it
    /// counts its latency, it then stands exactly there.
    fn prime(&mut self, memory: &dyn Memory) {
        let width = self.width();
        self.resampler.reset();
        self.resampler.set_ratio(1.0);
        let latency = self.resampler.latency();
        let around = latency as i64 + i64::from(latency > latency as i64 as f64);
        let middle = whole(self.place) as i64;
        let mut from = middle - around;
        loop {
            let need = (middle + around - from).min(self.chunk() as i64) as usize;
            let (mut input, mut dropped) = ([0.0; SAMPLES], [0.0; SAMPLES]);
            self.pull(memory, from, &mut input[..need * width]);
            let (taken, given) = self.resampler.run(&input[..need * width], &mut dropped);
            from += taken as i64;
            if (taken, given) == (0, 0) || (from == middle + around && given < SAMPLES / width) {
                break;
            }
        }
        self.fed = from.max(0) as u64;
        self.resampler.set_ratio(self.ratio());
        self.resampling = true;
    }
}

/// The two sides' gains over a mix block, reaching the new ones at its end.
struct Slope {
    from: [f32; 2],
    step: [f32; 2],
}

impl Slope {
    /// Adds `input` (of one or two channels), the block's frames from
    /// `first` on, to the stereo `out`.
    fn add(&self, first: usize, width: usize, input: &[f32], out: &mut [f32]) {
        for (i, (frame, out)) in input.chunks_exact(width).zip(out.as_chunks_mut::<2>().0).enumerate() {
            let along = (first + i + 1) as f32;
            out[0] += frame[0] * (self.from[0] + self.step[0] * along);
            out[1] += frame[width - 1] * (self.from[1] + self.step[1] * along);
        }
    }
}

/// The lowest `count` of a mask's bits: the speakers of the first channels.
fn lowest(mask: u32, count: u32) -> u32 {
    mask ^ (0..count).fold(mask, |rest, _| rest & rest.wrapping_sub(1))
}

fn place(frame: u64) -> Place {
    Place::from(frame) << 64
}

fn whole(place: Place) -> u64 {
    (place >> 64) as u64
}
