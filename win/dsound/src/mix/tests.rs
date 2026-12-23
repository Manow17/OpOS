//! The mixing core against plain models. Nothing here rests on the
//! resampler's filter: resampled sound is compared with what it samples.

use core::f64::consts::TAU;
use std::vec::Vec;
use std::{format, vec};

use super::*;

/// A buffer that checks what is read of it.
struct Bytes(Vec<u8>);

impl Memory for Bytes {
    fn read(&self, at: usize, out: &mut [u8]) {
        assert!(!out.is_empty());
        out.copy_from_slice(&self.0[at..at + out.len()]);
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn bytes(&mut self, n: usize) -> Bytes {
        Bytes((0..n).map(|_| self.next() as u8).collect())
    }
}

fn format(sample: Sample, channels: u32, rate: u32) -> Format {
    Format { sample, channels, mask: [0, 4, 3, 7, 0x33, 0x37, 0x3F, 0x13F, 0x63F][channels as usize], rate }
}

fn floats(samples: impl Iterator<Item = f64>) -> Bytes {
    Bytes(samples.flat_map(|s| (s as f32).to_le_bytes()).collect())
}

fn i16_at(memory: &Bytes, sample: usize) -> f32 {
    f32::from(i16::from_le_bytes([memory.0[2 * sample], memory.0[2 * sample + 1]])) / 32768.0
}

/// Mixes `frames` in blocks of up to `most`, from the stream's start.
fn render(voice: &mut Voice, memory: &Bytes, frames: usize, most: u64, random: &mut Random) -> Vec<f32> {
    let mut out = vec![0.0; 2 * frames];
    let mut at = 0;
    while at < frames {
        let n = (1 + random.below(most) as usize).min(frames - at);
        voice.mix(memory, at as u64, &mut out[2 * at..2 * (at + n)]);
        at += n;
    }
    out
}

#[test]
fn volumes_and_pans_are_powers_of_ten() {
    let near = |got: f32, hundredths: i32| {
        let want = if hundredths <= -10_000 { 0.0 } else { 10f64.powf(f64::from(hundredths) / 2000.0) as f32 };
        assert!(got.to_bits().abs_diff(want.to_bits()) <= 1, "{hundredths}: {got} {want}");
    };
    for v in -10_000..=10_000 {
        near(factor(v), v.min(0));
        for volume in [0, -600, -9_999] {
            let [left, right] = pan(volume, v);
            near(left, volume - v.max(0));
            near(right, volume + v.min(0));
        }
    }
    assert_eq!((factor(0), factor(-10_000), factor(i32::MIN), factor(i32::MAX)), (1.0, 0.0, 0.0, 1.0));
    assert_eq!(pan(0, 0), [1.0, 1.0]);
    assert_eq!(pan(i32::MIN, i32::MIN), [0.0, 0.0]);
    assert_eq!(pan(0, i32::MAX), [0.0, 1.0]);
}

#[test]
fn full_volume_at_48_khz_is_exact_over_wraps() {
    let mut random = Random(1);
    for channels in [1, 2] {
        for length in [1, 2, 7, 479, 480, 5000] {
            let memory = random.bytes(length * 2 * channels);
            let mut voice = Voice::new(format(Sample::I16, channels as u32, RATE), memory.0.len() as u32);
            voice.play(true, 0);
            let out = render(&mut voice, &memory, 12_000, 1100, &mut random);
            for (i, out) in out.chunks(2).enumerate() {
                let frame = i % length * channels;
                let want = [i16_at(&memory, frame), i16_at(&memory, frame + channels - 1)];
                assert_eq!([out[0].to_bits(), out[1].to_bits()], want.map(f32::to_bits), "{channels} {length} {i}");
            }
        }
    }
}

#[test]
fn it_adds_to_what_is_there() {
    let memory = Bytes(vec![0, 0x40, 0, 0x20]);
    let mut voice = Voice::new(format(Sample::I16, 2, RATE), 4);
    voice.play(true, 0);
    let mut out = [0.25; 5]; // half a frame too many: left alone
    voice.mix(&memory, 0, &mut out);
    assert_eq!(out, [0.75, 0.5, 0.75, 0.5, 0.25]);
}

/// However the stream is cut, the resampled samples are the same bits: the
/// resampler gets the same frames, and gains that stay need no rounding.
#[test]
fn resampled_sound_does_not_depend_on_the_blocks() {
    let mut random = Random(2);
    for (channels, rate, length) in [(1, 44_100, 4410), (2, 22_050, 333), (2, 192_000, 40_000), (1, 11_025, 1), (6, 96_000, 777), (2, 100, 50)] {
        for looping in [true, false] {
            let form = format(Sample::I16, channels, rate);
            let memory = random.bytes(length * form.frame() as usize);
            let mut all = Vec::new();
            for most in [1, 13, 480, 3000, 20_000] {
                let mut voice = Voice::new(form, memory.0.len() as u32);
                voice.set_gains([0.3, 0.9]);
                voice.play(looping, 0);
                let out = render(&mut voice, &memory, 20_000, most, &mut random);
                let bits: Vec<u32> = out.iter().map(|s| s.to_bits()).collect();
                all.push((bits, voice.heard(20_000), voice.playing()));
            }
            assert!(all.windows(2).all(|two| two[0] == two[1]), "{channels} {rate} {length} {looping}");
        }
    }
}

/// A bump that begins and ends in silence comes out whole and in its place:
/// no latency at the start, nothing cut off at the end.
#[test]
fn a_resampled_buffer_begins_and_ends_in_its_place() {
    let bump = |x: f64| 0.5 - 0.5 * (TAU * x.clamp(0.0, 1.0)).cos();
    for (rate, pitch) in [(44_100, 1.0), (22_050, 1.0), (96_000, 1.0), (48_000, 1.37), (8_000, 0.5), (200_000, 1.0)] {
        let length = 9600;
        let memory = floats((0..length).map(|i| bump(i as f64 / length as f64)));
        let mut voice = Voice::new(format(Sample::F32, 1, rate), 4 * length);
        voice.set_pitch(pitch);
        voice.play(false, 0);
        let ratio = f64::from(rate) * pitch / 48_000.0;
        let frames = (f64::from(length) / ratio - 1e-6).ceil() as usize;
        let out = render(&mut voice, &memory, frames + 500, 480, &mut Random(3));
        for (i, out) in out.chunks(2).enumerate() {
            let want = bump(i as f64 * ratio / f64::from(length)) as f32;
            assert!((out[0] - want).abs() < 0.01 && out[0] == out[1], "{rate} {i}: {} {want}", out[0]);
        }
        assert!(!voice.playing());
        assert_eq!(voice.heard(frames as u64), (0, false), "{rate}");
        let (last, sounds) = voice.heard(frames as u64 - 1);
        assert!(sounds && f64::from(last / 4) >= f64::from(length) - 1.0 - ratio, "{rate} {last}");
    }
}

/// A slow sine in a loop while the rate moves about, to and from 48 kHz:
/// always the sine at the place the rates add up to, so nothing is lost,
/// repeated or skipped, and no step between two frames is a click.
#[test]
fn changing_the_rate_keeps_the_place() {
    let length = 4800;
    let sine = |frame: f64| 0.8 * (TAU * frame / 480.0).sin();
    let memory = floats((0..2 * length).map(|i| sine(f64::from(i / 2))));
    let mut voice = Voice::new(format(Sample::F32, 2, RATE), 8 * length);
    voice.play(true, 0);
    let mut random = Random(4);
    let (mut place, mut ratio, mut before) = (0.0, 1.0, 0.0);
    for block in 0..3000u64 {
        if random.below(3) == 0 {
            let (rate, pitch) = [(48_000, 1.0), (45_000, 1.0), (48_000, 1.015625), (96_000, 0.5), (60_000, 1.0), (24_000, 1.0)][random.below(6) as usize];
            voice.set_rate(rate);
            voice.set_pitch(pitch);
            ratio = f64::from(rate) * pitch / 48_000.0;
        }
        if ratio == 1.0 {
            place = f64::round(place);
        }
        let mut out = [0.0; 200];
        voice.mix(&memory, 100 * block, &mut out);
        let (heard, _) = voice.heard(100 * block);
        let behind = (place + 1e-6 - f64::from(heard / 8)).rem_euclid(f64::from(length));
        assert!(behind < 1.0 + 2e-6, "{block}: {behind}");
        for out in out.chunks(2) {
            assert!((f64::from(out[0]) - sine(place)).abs() < 0.01, "{block}: {} {}", out[0], sine(place));
            assert!((f64::from(out[0]) - before).abs() < 0.03, "{block}: a click");
            before = f64::from(out[0]);
            place += ratio;
        }
    }
}

/// What a voice should do, one stream frame at a time. Places as in the
/// voice, but in f64: the test's rates are exact in it.
struct Model {
    length: f64,
    playing: bool,
    end: f64,
    place: f64,
    begun: bool,
    ratio: f64,
    gains: [f32; 2],
    /// By stream frame: the place it began at, and whether it sounded.
    log: Vec<(f64, bool)>,
    /// The stream frame of the last seek.
    since: usize,
}

impl Model {
    fn lap_end(&self, frame: f64) -> f64 {
        ((frame / self.length).floor() + 1.0) * self.length
    }

    /// `read` is the frame up to which the voice has read.
    fn play(&mut self, looping: bool, read: f64) {
        if !self.playing {
            (self.playing, self.begun, self.end) = (true, false, f64::INFINITY);
        }
        if looping {
            self.end = f64::INFINITY;
        } else if self.end.is_infinite() {
            self.end = self.lap_end(read);
        }
    }

    fn finish(&mut self) {
        if self.playing && self.place >= self.end {
            (self.playing, self.place) = (false, self.end);
        }
    }

    fn stop(&mut self) {
        self.playing = false;
        self.place = self.place.floor();
    }

    fn seek(&mut self, frame: f64) {
        (self.place, self.since) = (frame, self.log.len());
        if self.end.is_finite() {
            self.end = self.lap_end(frame);
        }
    }

    /// The next stream frame: the buffer's frame it plays, if any.
    fn step(&mut self) -> Option<f64> {
        self.finish();
        self.log.push((self.place, self.playing));
        self.playing.then(|| {
            let place = self.place;
            self.place += self.ratio;
            place
        })
    }

    fn heard(&self, at: usize) -> (u32, bool) {
        let at = at.max(self.since);
        let place = self.log.get(at).map_or(self.place, |log| log.0).min(self.place);
        ((place.floor() % self.length) as u32, self.playing || self.log.iter().skip(at).any(|log| log.1))
    }
}

#[test]
fn any_sequence_of_calls_plays_as_the_model() {
    for seed in 1..1000 {
        let mut random = Random(seed * 7919);
        let channels = 1 + random.below(2) as usize;
        let length = [1, 3, 50, 700, 3000][random.below(5) as usize];
        let memory = random.bytes(2 * channels * length);
        let frame = 2 * channels as u32;
        let mut voice = Voice::new(format(Sample::I16, channels as u32, RATE), memory.0.len() as u32);
        let mut model = Model {
            length: length as f64,
            playing: false,
            end: f64::INFINITY,
            place: 0.0,
            begun: false,
            ratio: 1.0,
            gains: [1.0; 2],
            log: Vec::new(),
            since: 0,
        };
        let mut wanted = [1.0; 2];
        for step in 0..150 {
            let at = model.log.len();
            for _ in 0..random.below(3) {
                match random.below(8) {
                    0 | 1 => {
                        let looping = random.below(2) == 0;
                        // The filter's latency, 40 frames, is read ahead.
                        let read = voice.fed as f64;
                        assert!((model.place.floor()..model.place + 43.0).contains(&read), "{seed} {step}: {read} {}", model.place);
                        voice.play(looping, at as u64);
                        model.play(looping, read);
                    }
                    2 => {
                        voice.stop();
                        model.stop();
                    }
                    3 => {
                        let to = random.below(memory.0.len() as u64) as u32;
                        voice.seek(to);
                        model.seek(f64::from(to / frame));
                    }
                    4 | 5 => {
                        let rate = [48_000, 48_000, 24_000, 96_000, 36_000, 60_000][random.below(6) as usize];
                        voice.set_rate(rate);
                        model.ratio = f64::from(rate) / 48_000.0;
                    }
                    _ => {
                        wanted = [random.below(5) as f32 / 4.0, random.below(5) as f32 / 4.0];
                        voice.set_gains(wanted);
                    }
                }
            }
            let frames = 1 + random.below(600) as usize;
            let mut out = vec![0.0; 2 * frames];
            voice.mix(&memory, at as u64, &mut out);
            if model.playing {
                if model.ratio == 1.0 {
                    model.place = f64::round(model.place);
                }
                if !model.begun {
                    model.gains = wanted;
                    model.begun = true;
                }
            }
            let (from, sounded) = (model.gains, model.playing);
            for (i, out) in out.chunks(2).enumerate() {
                let Some(place) = model.step() else {
                    assert_eq!(out, [0.0, 0.0], "{seed} {step} {i}");
                    continue;
                };
                if model.ratio != 1.0 {
                    continue;
                }
                for side in 0..2 {
                    let sample = i16_at(&memory, place as usize % length * channels + side.min(channels - 1));
                    let gain = from[side] + (wanted[side] - from[side]) / frames as f32 * (i + 1) as f32;
                    assert!(out[side] == sample * gain, "{seed} {step} {i}: {} {}", out[side], sample * gain);
                }
            }
            model.finish();
            if sounded {
                model.gains = wanted;
            }
            assert_eq!(voice.playing(), model.playing, "{seed} {step}");
            for back in [0, 1, frames, 700, 1500] {
                let heard = model.log.len().saturating_sub(back);
                let (byte, sounds) = model.heard(heard);
                assert_eq!(voice.heard(heard as u64), (byte * frame, sounds), "{seed} {step} {back}");
            }
        }
    }
}

#[test]
fn what_is_heard_follows_the_stream() {
    let memory = Bytes(vec![0; 4 * 1000]);
    let mut voice = Voice::new(format(Sample::I16, 2, RATE), 4000);
    voice.seek(43); // within frame 10
    assert_eq!(voice.heard(0), (40, false));
    voice.play(true, 5000);
    assert_eq!((voice.heard(0), voice.heard(9000)), ((40, true), (40, true)));
    let mut out = [0.0; 960];
    for block in 0..40 {
        voice.mix(&memory, 5000 + 480 * block, &mut out);
        assert_eq!(u64::from(voice.taken()), (10 + 480 * (block + 1)) % 1000 * 4);
    }
    assert_eq!(voice.heard(4999), (40, true)); // not heard yet
    for heard in 5000..5000 + 480 * 40 {
        assert_eq!(voice.heard(heard), (((heard - 5000 + 10) % 1000 * 4) as u32, true));
    }
    // The stream ran dry: it waits at the last frame mixed.
    assert_eq!(voice.heard(u64::MAX), voice.heard(5000 + 480 * 40));
    // Older than 64 blocks: the oldest one's start.
    for block in 40..100 {
        voice.mix(&memory, 5000 + 480 * block, &mut out);
    }
    assert_eq!(voice.heard(0), voice.heard(5000 + 480 * 36));

    // At other rates it never goes back, and changes with the rate.
    let mut random = Random(5);
    voice.stop();
    voice.seek(0);
    voice.play(true, 0);
    let (mut at, mut heard, mut laps, mut before) = (0, 0, 0, 0);
    for _ in 0..2000 {
        voice.set_rate(8_000 + random.below(90_000) as u32);
        voice.mix(&memory, at, &mut out[..2 * (1 + random.below(480) as usize)]);
        at += 480;
        while heard + 960 < at {
            heard += random.below(100);
            let now = u64::from(voice.heard(heard).0 / 4);
            laps += u64::from(now < before && before - now > 500);
            assert!(now >= before || before - now > 500, "{before} {now}");
            before = now;
        }
    }
    assert!(laps > 500);
}

#[test]
fn a_stream_that_begins_again_is_followed() {
    let memory = Bytes(vec![0; 4000]);
    let mut voice = Voice::new(format(Sample::I16, 2, RATE), 4000);
    voice.play(true, 100_000);
    let mut out = [0.0; 200];
    voice.mix(&memory, 100_000, &mut out);
    voice.mix(&memory, 100_100, &mut out);
    voice.mix(&memory, 0, &mut out);
    assert_eq!((voice.heard(0).0, voice.heard(50).0, voice.heard(100).0), (800, 1000, 1200));
}

#[test]
fn gains_move_in_a_line_and_the_first_block_has_none() {
    let memory = floats([1.0, 1.0].into_iter());
    let mut voice = Voice::new(format(Sample::F32, 2, RATE), 8);
    voice.play(true, 0);
    voice.set_gains([0.5, 0.25]); // before the first block, though playing
    let mix = |voice: &mut Voice| {
        let mut out = [0.0; 8];
        voice.mix(&memory, 0, &mut out);
        out
    };
    assert_eq!(mix(&mut voice), [0.5, 0.25, 0.5, 0.25, 0.5, 0.25, 0.5, 0.25]);
    voice.set_gains([1.0, 0.25]);
    assert_eq!(mix(&mut voice), [0.625, 0.25, 0.75, 0.25, 0.875, 0.25, 1.0, 0.25]);
    assert_eq!(mix(&mut voice), [1.0, 0.25, 1.0, 0.25, 1.0, 0.25, 1.0, 0.25]);
    voice.stop();
    voice.set_gains([0.0, 1.0]);
    voice.play(true, 0);
    assert_eq!(mix(&mut voice), [0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
    voice.set_gains([f32::NAN, f32::INFINITY]);
    mix(&mut voice);
    assert_eq!(mix(&mut voice)[..2], [0.0, 4.0]);
}

#[test]
fn looping_ends_with_the_lap_it_reads_in() {
    let mut random = Random(6);
    let memory = random.bytes(2 * 100);
    // Mixed frames, then play(false): where the sound ends.
    for (mixed, ends) in [(0, 100), (1, 100), (99, 100), (100, 200), (101, 200), (250, 300)] {
        let mut voice = Voice::new(format(Sample::I16, 1, RATE), 200);
        voice.play(true, 0);
        let mut out = vec![0.0; 2 * mixed];
        voice.mix(&memory, 0, &mut out);
        voice.play(false, mixed as u64);
        out.resize(1000, 0.0);
        voice.mix(&memory, mixed as u64, &mut out[2 * mixed..]);
        for (i, out) in out.chunks(2).enumerate() {
            assert_eq!(out[0], if i < ends { i16_at(&memory, i % 100) } else { 0.0 }, "{mixed} {i}");
        }
        assert!(!voice.playing());
        assert!(voice.heard(ends as u64 - 1).1 && voice.heard(ends as u64) == (0, false), "{mixed}");
        // Again, from the start, while the end is still to be heard.
        voice.play(false, 500);
        let mut out = [0.0; 200];
        voice.mix(&memory, 500, &mut out);
        assert_eq!((out[0], out[198]), (i16_at(&memory, 0), i16_at(&memory, 99)));
    }
    // Resampled at 1.5 frames each, with 60 read ahead: at frame 30 it reads
    // in the first lap, at frames 90 and 100.5 in the second.
    for (mixed, more) in [(20, 47), (60, 74), (67, 67)] {
        let mut voice = Voice::new(format(Sample::I16, 1, 72_000), 200);
        voice.play(true, 0);
        voice.mix(&memory, 0, &mut vec![0.0; 2 * mixed]);
        voice.play(false, mixed as u64);
        voice.mix(&memory, mixed as u64, &mut vec![0.0; 2 * (more - 1)]);
        assert!(voice.playing(), "{mixed}");
        voice.mix(&memory, (mixed + more - 1) as u64, &mut [0.0; 200]);
        assert!(!voice.playing(), "{mixed}");
        assert_eq!(voice.heard((mixed + more) as u64), (0, false), "{mixed}");
    }
    // Asked again in its last frames, a one-shot sound ends where it would.
    let mut voice = Voice::new(format(Sample::I16, 1, 72_000), 200);
    voice.play(false, 0);
    voice.mix(&memory, 0, &mut [0.0; 2 * 60]);
    voice.play(false, 60);
    voice.mix(&memory, 60, &mut [0.0; 2 * 7]);
    assert!(!voice.playing());
}

fn passed(voice: &mut Voice, heard: u64, offsets: &[u32]) -> Vec<usize> {
    let mut hits = Vec::new();
    voice.passed(heard, offsets, &mut |index| hits.push(index));
    hits
}

#[test]
fn offsets_are_passed_in_order() {
    let memory = Bytes(vec![0; 400]);
    let offsets = [0, 2, 40, 41, 399, 400, u32::MAX]; // frames 0, 0, 10, 10, 99, none, none
    let mut voice = Voice::new(format(Sample::I16, 2, RATE), 400);
    voice.play(true, 0);
    assert_eq!(passed(&mut voice, 0, &offsets), []);
    voice.mix(&memory, 0, &mut [0.0; 2000]);
    assert_eq!(passed(&mut voice, 0, &offsets), []);
    assert_eq!(passed(&mut voice, 1, &offsets), [0, 1]);
    assert_eq!(passed(&mut voice, 10, &offsets), []);
    assert_eq!(passed(&mut voice, 11, &offsets), [2, 3]);
    assert_eq!(passed(&mut voice, 5, &offsets), []); // back: nothing
    assert_eq!(passed(&mut voice, 105, &offsets), [4, 0, 1]); // over the wrap
    assert_eq!(passed(&mut voice, 315, &offsets), [2, 3, 4, 0, 1, 2, 3, 4, 0, 1, 2, 3]);

    // A seek begins there, and what it jumps over is not passed.
    voice.seek(160);
    assert_eq!(passed(&mut voice, 1000, &offsets), []);
    voice.mix(&memory, 1000, &mut [0.0; 200]);
    assert_eq!(passed(&mut voice, 1100, &offsets), [4, 0, 1, 2, 3]);

    // One-shot: at the end all have been passed, once.
    voice.stop();
    voice.seek(0);
    voice.play(false, 2000);
    voice.mix(&memory, 2000, &mut [0.0; 960]);
    assert_eq!(passed(&mut voice, 2099, &offsets), [0, 1, 2, 3]);
    assert_eq!(passed(&mut voice, 2100, &offsets), [4]);
    assert_eq!(passed(&mut voice, u64::MAX, &offsets), []);
}

#[test]
fn every_lap_reports_each_offset_once() {
    let mut random = Random(7);
    for (length, rate) in [(1, RATE), (3, RATE), (100, 44_100), (700, 96_000), (5000, 200_000)] {
        let memory = Bytes(vec![0; 2 * length]);
        let mut voice = Voice::new(format(Sample::I16, 1, rate), 2 * length as u32);
        let offsets = [0, length as u32 / 2 * 2, 2 * length as u32 - 1];
        voice.play(true, 0);
        let (mut at, mut laps) = (0u64, [0u64; 3]);
        for _ in 0..500 {
            let n = 1 + random.below(length as u64 * 5).min(479);
            voice.mix(&memory, at, &mut vec![0.0; 2 * n as usize]);
            at += n;
            let hits = passed(&mut voice, at, &offsets);
            assert!(hits.len() <= 3 * (LAPS as usize + 1));
            hits.iter().for_each(|&hit| laps[hit] += 1);
        }
        let played = at as f64 * f64::from(rate) / 48_000.0 / length as f64;
        for (count, offset) in laps.into_iter().zip(offsets) {
            assert!((count as f64 - (played - f64::from(offset / 2) / length as f64)).abs() <= 1.01, "{length} {offset}: {count} {played}");
        }
    }
    // A buffer of one frame in one long step: the last laps only.
    let mut voice = Voice::new(format(Sample::I16, 1, RATE), 2);
    voice.play(true, 0);
    voice.mix(&Bytes(vec![0; 2]), 0, &mut [0.0; 960]);
    assert_eq!(passed(&mut voice, 480, &[0]).len(), LAPS as usize);
}

#[test]
fn every_format_is_understood() {
    let cases: [(Sample, &[u8], [f32; 2]); 5] = [
        (Sample::U8, &[0, 192], [-1.0, 0.5]),
        (Sample::I16, &[0, 0x80, 0, 0x40], [-1.0, 0.5]),
        (Sample::I24, &[0, 0, 0x80, 0, 0, 0x40], [-1.0, 0.5]),
        (Sample::I32, &[0, 0, 0, 0x80, 0, 0, 0, 0x40], [-1.0, 0.5]),
        (Sample::F32, &[0, 0, 0xC0, 0x7F, 0, 0, 0, 0x3F], [0.0, 0.5]), // NaN
    ];
    for (sample, bytes, want) in cases {
        let form = format(sample, 2, RATE);
        assert_eq!(form.frame() as usize, bytes.len());
        let mut voice = Voice::new(form, bytes.len() as u32);
        voice.play(true, 0);
        let mut out = [0.0; 6];
        voice.mix(&Bytes(bytes.to_vec()), 0, &mut out);
        assert_eq!(out, [want[0], want[1], want[0], want[1], want[0], want[1]], "{form:?}");
    }
    assert_eq!(format!("{:?}", format(Sample::I24, 2, 44_100)), "I24 x 2 (0x3) at 44100");
}

#[test]
fn more_channels_are_folded() {
    let mut random = Random(8);
    for channels in 3..=8usize {
        let length = 300;
        let samples: Vec<f64> = (0..length * channels).map(|_| random.below(2001) as f64 / 1000.0 - 1.0).collect();
        let memory = floats(samples.iter().copied());
        let form = format(Sample::F32, channels as u32, RATE);
        let fold = Matrix::standard(channels, form.mask, 2);
        let mut voice = Voice::new(form, memory.0.len() as u32);
        voice.set_gains([0.5, 1.0]);
        voice.play(true, 0);
        let out = render(&mut voice, &memory, 1000, 480, &mut random);
        for (i, out) in out.chunks(2).enumerate() {
            let frame = &samples[i % length * channels..][..channels];
            for side in 0..2 {
                let sum: f64 = frame.iter().zip(fold.gains[side]).map(|(s, gain)| s * f64::from(gain)).sum();
                assert!((f64::from(out[side]) - sum * [0.5, 1.0][side]).abs() < 1e-5, "{channels} {i}");
            }
        }
    }
}

/// Windows makes such buffers too. Beside a buffer of the first 8 channels
/// alone it is the same sound, and its places are of its own, longer frames.
#[test]
fn of_more_than_8_channels_the_first_8_are_heard() {
    let mut random = Random(10);
    for (channels, mask, first) in [(9, 0x1FF, 0xFF), (10, 0x3FF, 0xFF), (10, 0x7BF, 0x1BF), (32, u32::MAX, 0xFF)] {
        for rate in [RATE, 44_100] {
            let wide = random.bytes(300 * 2 * channels);
            let narrow = Bytes(wide.0.chunks(2 * channels).flat_map(|frame| frame[..16].to_vec()).collect());
            let [mut all, mut eight] = [(channels as u32, mask, &wide), (8, first, &narrow)].map(|(channels, mask, memory)| {
                let mut voice = Voice::new(Format { sample: Sample::I16, channels, mask, rate }, memory.0.len() as u32);
                voice.play(true, 0);
                voice
            });
            let bits = |out: Vec<f32>| out.into_iter().map(f32::to_bits).collect::<Vec<u32>>();
            let heard = bits(render(&mut all, &wide, 1000, 480, &mut random));
            assert!(heard == bits(render(&mut eight, &narrow, 1000, 480, &mut random)), "{channels} {mask:#x} at {rate}");
            assert_eq!(all.taken() / (2 * channels as u32), eight.taken() / 16, "{channels} at {rate}");
        }
    }
}

#[test]
fn odd_buffers_do_no_harm() {
    // Less than a frame, or none: never plays.
    for bytes in [0, 1, 3] {
        let mut voice = Voice::new(format(Sample::I16, 2, 44_100), bytes);
        voice.seek(77);
        voice.play(true, 0);
        let mut out = [0.0; 8];
        voice.mix(&Bytes(vec![0xFF; bytes as usize]), 0, &mut out);
        assert_eq!((out, voice.playing(), voice.taken()), ([0.0; 8], false, 0));
        assert_eq!(voice.heard(9), (0, false));
        assert_eq!(passed(&mut voice, 9, &[0]), []);
    }
    // A last part of a frame is not played, but its offsets are passed.
    let memory = Bytes(vec![0, 0x40, 0, 0x40, 0xFF, 0xFF, 0xFF]);
    let mut voice = Voice::new(format(Sample::I16, 2, RATE), 7);
    voice.play(true, 0);
    let mut out = [0.0; 8];
    voice.mix(&memory, 0, &mut out);
    assert_eq!(out, [0.5; 8]);
    assert_eq!(passed(&mut voice, 1, &[0, 6, 7]), [0, 1]);
    // Channels and rates no buffer has.
    for (channels, rate) in [(0, 0), (u32::MAX, u32::MAX)] {
        let mut voice = Voice::new(Format { sample: Sample::U8, channels, mask: u32::MAX, rate }, 64);
        voice.play(true, 0);
        voice.mix(&Bytes(vec![1; 64]), 0, &mut [0.0; 100]);
    }
}

#[test]
fn hostile_values_neither_panic_nor_hang() {
    let mut random = Random(9);
    let memory = random.bytes(24 * 1000);
    let rates = [0, 1, 100, 47_999, 48_000, 48_001, 200_000, u32::MAX];
    let pitches = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0, 1e-300, 1.0, 1e300, 0.999];
    let offsets = [0, 1, 23, 4000, 23_999, u32::MAX];
    for _ in 0..300 {
        let sample = [Sample::U8, Sample::I16, Sample::I24, Sample::I32, Sample::F32][random.below(5) as usize];
        let form = format(sample, 1 + random.below(8) as u32, rates[random.below(8) as usize]);
        let bytes = [1, 4, 100, 24_000][random.below(4) as usize];
        let mut voice = Voice::new(form, bytes);
        let mut at = [0, u64::MAX - 100_000][random.below(2) as usize];
        for _ in 0..60 {
            match random.below(7) {
                0 | 1 => voice.play(random.below(2) == 0, at),
                2 => voice.stop(),
                3 => voice.seek([0, bytes - 1, bytes, u32::MAX][random.below(4) as usize]),
                4 => voice.set_rate(rates[random.below(8) as usize]),
                5 => voice.set_pitch(pitches[random.below(9) as usize]),
                _ => voice.set_gains([f32::MAX, f32::from_bits(random.next() as u32)]),
            }
            let n = random.below(700);
            let mut out = vec![0.0; n as usize];
            voice.mix(&Bytes(memory.0[..bytes as usize].to_vec()), at, &mut out);
            if sample != Sample::F32 {
                assert!(out.iter().all(|s| s.is_finite()));
            }
            for heard in [0, at, at.saturating_sub(5000), at + n / 2, u64::MAX] {
                let (byte, _) = voice.heard(heard);
                assert!((byte < bytes || byte == 0) && byte.is_multiple_of(form.frame()));
                assert!((voice.taken() < bytes || voice.taken() == 0) && voice.taken().is_multiple_of(form.frame()));
                assert!(passed(&mut voice, heard, &offsets).len() <= offsets.len() * (LAPS as usize + 1));
            }
            at += n / 2;
        }
    }
}

/// 256 MB, played near its end, without the memory for it.
#[test]
fn a_huge_buffer_plays_to_its_end() {
    struct Huge;
    impl Memory for Huge {
        fn read(&self, at: usize, out: &mut [u8]) {
            assert!(at + out.len() <= 256 << 20);
            for (i, out) in out.iter_mut().enumerate() {
                *out = ((at + i) >> 2) as u8;
            }
        }
    }
    let mut voice = Voice::new(format(Sample::U8, 1, RATE), 256 << 20);
    voice.seek((256 << 20) - 8);
    voice.play(false, 0);
    let mut out = [0.0; 32];
    voice.mix(&Huge, 0, &mut out);
    assert_eq!(out[14..18], [127.0 / 128.0, 127.0 / 128.0, 0.0, 0.0]);
    assert_eq!((voice.heard(7), voice.heard(8)), (((256 << 20) - 1, true), (0, false)));
}
