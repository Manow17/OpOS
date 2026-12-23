//! Random graphs against a mixer as plain as can be: it goes through the
//! voices from their definition alone, frame by frame, in `f64`. And random
//! calls with whatever values, which must not make the engine fall over.

use opos_audio::Sample;
use opos_xaudio::{Buffer, Effect, Engine, Error, Event, Filter, Format, Route, Set, Voice};

/// Xorshift: the same graphs in every run.
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn unit(&mut self) -> f32 {
        (self.next() % 20_001) as f32 / 10_000.0 - 1.0
    }

    fn gains(&mut self, count: usize) -> Vec<f32> {
        (0..count).map(|_| self.unit()).collect()
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

fn buffer(samples: &[f32], context: usize) -> Buffer {
    let bytes = samples.as_ptr().cast();
    Buffer { flags: 0, bytes, len: size_of_val(samples) as u32, play: (0, 0), looped: (0, 0), loops: 0, context }
}

const RATE: u32 = 4800;
const FRAMES: usize = 48;
const PASSES: usize = 3;

/// A voice as the plain mixer sees it.
struct Plain {
    voice: Voice,
    channels: usize,
    volume: f32,
    levels: Vec<f32>,
    /// Where it sends, by index, and the matrix.
    sends: Vec<(usize, Vec<f32>)>,
    /// What a source plays.
    samples: Vec<f32>,
}

/// The input of voice `v` in one frame.
fn input(voices: &[Plain], v: usize, frame: usize) -> Vec<f64> {
    let own = &voices[v];
    if !own.samples.is_empty() {
        return own.samples[frame * own.channels..][..own.channels].iter().map(|x| f64::from(*x)).collect();
    }
    let mut sum = vec![0.0; own.channels];
    for (from, sender) in voices.iter().enumerate() {
        for (_, matrix) in sender.sends.iter().filter(|send| send.0 == v) {
            let sent = output(voices, from, frame);
            for (sum, row) in sum.iter_mut().zip(matrix.chunks(sender.channels)) {
                *sum += row.iter().zip(&sent).map(|(gain, x)| f64::from(*gain) * x).sum::<f64>();
            }
        }
    }
    sum
}

fn output(voices: &[Plain], v: usize, frame: usize) -> Vec<f64> {
    let own = &voices[v];
    let level = |(x, level): (f64, &f32)| x * f64::from(own.volume) * f64::from(*level);
    input(voices, v, frame).into_iter().zip(&own.levels).map(level).collect()
}

#[test]
fn random_graphs_mix_like_the_plain_mixer() {
    let mut chance = Chance(0x0905_0317);
    for graph in 0..300 {
        let mut engine = Engine::new();
        let channels = 1 + chance.below(8);
        let master = engine.master(channels as u32, RATE, Vec::new()).unwrap();
        let mut voices = vec![Plain { voice: master, channels, volume: 1.0, levels: vec![1.0; channels], sends: vec![], samples: vec![] }];
        // Submixes from the last stage to the first, then sources.
        let submixes = chance.below(5);
        for i in 0..submixes + 1 + chance.below(6) {
            let channels = 1 + chance.below(8);
            let last = if i < submixes { i + 1 } else { submixes + 1 };
            let mut to: Vec<usize> = (0..last).collect();
            while to.len() > 3 || (to.len() > 1 && chance.below(2) == 0) {
                to.remove(chance.below(to.len()));
            }
            let routes: Vec<Route> = to.iter().map(|to| Route { to: voices[*to].voice, filter: false }).collect();
            let (voice, samples) = if i < submixes {
                let stage = (submixes - i) as u32;
                (engine.submix(channels as u32, RATE, stage, 0, Some(&routes), Vec::new()).unwrap(), vec![])
            } else {
                let format = Format { channels: channels as u32, rate: RATE, sample: Sample::F32, mask: 0 };
                (engine.source(&format, 0, 2.0, Some(&routes), Vec::new()).unwrap(), chance.gains(channels * FRAMES * PASSES))
            };
            let sends = to.iter().map(|to| (*to, chance.gains(channels * voices[*to].channels))).collect();
            voices.push(Plain { voice, channels, volume: chance.unit(), levels: chance.gains(channels), sends, samples });
        }
        for plain in &voices[1..] {
            engine.set(plain.voice, Set::Volume(plain.volume), 0).unwrap();
            engine.set(plain.voice, Set::Channels(&plain.levels), 0).unwrap();
            for (to, gains) in &plain.sends {
                let (from, into) = (plain.channels as u32, voices[*to].channels as u32);
                engine.set(plain.voice, Set::Matrix { to: Some(voices[*to].voice), from, into, gains }, 0).unwrap();
            }
            if !plain.samples.is_empty() {
                engine.submit(plain.voice, buffer(&plain.samples, 1)).unwrap();
                engine.set(plain.voice, Set::Start, 0).unwrap();
            }
        }
        engine.start();
        for pass in 0..PASSES {
            let mut out = vec![0.0; FRAMES * channels];
            engine.run(&mut out, &mut |_, _| {});
            for (i, frame) in out.chunks(channels).enumerate() {
                for (x, plain) in frame.iter().zip(input(&voices, 0, pass * FRAMES + i)) {
                    let apart = (f64::from(*x) - plain).abs();
                    assert!(apart <= 2e-6 * plain.abs().max(1.0), "graph {graph}, pass {pass}, frame {i}: {x} and {plain}");
                }
            }
        }
    }
}

/// An effect that changes the number of channels, and passes on nothing sane.
struct Odd(u32, u32);

impl Effect for Odd {
    fn channels(&self) -> (u32, u32) {
        (self.0, self.1)
    }

    fn run(&mut self, input: &[f32], _: bool, out: &mut [f32], on: bool) -> bool {
        assert_eq!(input.len() / self.0 as usize, out.len() / self.1 as usize);
        out.fill(if on { f32::INFINITY } else { f32::NAN });
        true
    }

    fn parameters(&mut self, _: &[u8]) {}
}

static SOUND: [f32; 4096] = [0.5; 4096];

/// One call of any kind, to any voice, with any value.
fn anything(engine: &mut Engine, chance: &mut Chance, voices: &mut Vec<Voice>) {
    let floats = [0.0, 1.0, -1.0, 0.3, 1024.0, 1e-3, 1e30, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MIN_POSITIVE, 1e-45, f32::MAX];
    let numbers = [0, 1, 2, 3, 6, 8, 64, 65, 255, 256, 1000, 44_100, 48_000, 200_000, 200_001, u32::MAX - 1, u32::MAX];
    let voice = if voices.is_empty() { Voice(9) } else { chance.one(voices) };
    let other = if voices.is_empty() { Voice(0) } else { chance.one(voices) };
    let (x, y, n, m) = (chance.one(&floats), chance.one(&floats), chance.one(&numbers), chance.one(&numbers));
    let gains: Vec<f32> = (0..chance.below(40)).map(|_| chance.one(&floats)).collect();
    let routes = [Route { to: other, filter: n & 1 == 0 }, Route { to: voice, filter: false }];
    let routes = &routes[..chance.below(3)];
    let some_routes = (chance.below(2) == 0).then_some(routes);
    let channels = 1 + chance.below(8) as u32;
    let effects = || -> opos_xaudio::Effects { if m & 1 == 0 { vec![Box::new(Odd(channels, 1 + n % 8))] } else { vec![] } };
    let rate = if n & 1 == 0 { n } else { 1000 + m % 3000 };
    let operation = chance.one(&[0, 0, 0, 1, 2, u32::MAX]);
    let filter = Filter { kind: n, frequency: x, one_over_q: y };
    let sound = |chance: &mut Chance| Buffer {
        flags: chance.one(&[0, 0, 0x40, n]),
        play: (chance.one(&[0, 0, 5, n]), chance.one(&[0, 0, 7, m])),
        looped: (chance.one(&[0, 0, 5, n]), chance.one(&[0, 3, m])),
        loops: chance.one(&[0, 0, 1, 255, n]),
        ..buffer(&SOUND[..chance.one(&[0, 48, 960, 4096])], 7)
    };
    let mut quiet = |_: &mut Engine, _: Event| {};
    let _: Result<(), Error> = match chance.below(28) {
        0 => engine.master(channels, rate, effects()).map(|new| voices.push(new)),
        1 => engine.submix(channels, rate, n % 4, chance.one(&[0, 8, m]), some_routes, effects()).map(|new| voices.push(new)),
        2 | 3 => {
            let sample = chance.one(&[Sample::U8, Sample::I16, Sample::I24, Sample::I32, Sample::F32]);
            let format = Format { channels: chance.one(&[channels, channels, n]), rate, sample, mask: chance.one(&[0, 0, n]) };
            engine.source(&format, chance.one(&[0, 8, 2, 4, m]), chance.one(&[2.0, 1024.0, x]), some_routes, effects()).map(|new| voices.push(new))
        }
        4 if chance.below(4) == 0 => engine.destroy(voice).map(|_| voices.retain(|other| *other != voice)),
        5 => engine.effects(voice, effects()).map(drop),
        6 => engine.source_rate(voice, rate, m & 1 == 0),
        7 => engine.flush(voice, &mut quiet),
        8 => engine.end_of_stream(voice),
        9..12 => {
            let buffer = sound(chance);
            engine.submit(voice, buffer)
        }
        12 => engine.set(voice, Set::Volume(x), operation),
        13 => engine.set(voice, Set::Channels(&gains), operation),
        14 => engine.set(voice, Set::Matrix { to: Some(other), from: n, into: m, gains: &gains }, operation),
        15 => engine.set(voice, Set::Matrix { to: None, from: channels, into: 1, gains: &gains }, operation),
        16 => engine.set(voice, Set::Filter(filter), operation),
        17 => engine.set(voice, Set::OutputFilter(other, Filter { kind: n % 6, ..filter }), operation),
        18 => engine.set(voice, Set::Ratio(x), operation),
        19 => engine.set(voice, Set::Outputs(routes), operation),
        20 => engine.set(voice, Set::Effect { index: n, on: m & 1 == 0 }, operation),
        21 => engine.set(voice, Set::Parameters { index: n % 2, bytes: &[1, 2, 3] }, operation),
        22 | 23 => engine.set(voice, Set::Start, operation),
        24 => engine.set(voice, Set::Stop { tails: n & 1 == 0 }, operation),
        25 => engine.set(voice, Set::ExitLoop, operation),
        26 => {
            engine.commit(n % 3);
            Ok(())
        }
        _ => {
            let mut out = vec![0.0; gains.len()];
            engine.matrix(voice, Some(other), &mut out);
            engine.channel_volumes(voice, &mut out);
            let _ = (engine.state(voice), engine.details(voice), engine.volume(voice), engine.ratio(voice));
            let _ = (engine.filter(voice), engine.output_filter(voice, Some(other)), engine.effect_on(voice, n));
            Ok(())
        }
    };
}

#[test]
fn survives_anything() {
    let mut chance = Chance(0xbad_ca11);
    for _ in 0..200 {
        let (numerator, denominator) = chance.one(&[(1, 100), (8, 375), (0, 1000), (3, u32::MAX)]);
        let mut engine = Engine::with_quantum(numerator, denominator);
        let mut voices = Vec::new();
        let mut out = vec![0.0; chance.one(&[0, 7, 960, 4096])];
        for _ in 0..60 {
            for _ in 0..chance.below(12) {
                anything(&mut engine, &mut chance, &mut voices);
            }
            match chance.below(4) {
                0 => engine.stop(&mut |engine, _| anything(engine, &mut chance, &mut voices)),
                1 => engine.start(),
                _ => {}
            }
            // A few calls from callbacks, or a flush could go on for ever.
            let mut calls = 50;
            engine.run(&mut out, &mut |engine, _| {
                if calls > 0 {
                    calls -= 1;
                    anything(engine, &mut chance, &mut voices);
                }
            });
        }
    }
}

#[test]
fn passes_of_1024_frames() {
    let mut engine = Engine::with_quantum(8, 375);
    let master = engine.master(1, 48_000, Vec::new()).unwrap();
    // Whole frames in 8/375 of a second: multiples of 375 Hz.
    let submix = engine.submix(1, 44_100, 0, 0, None, Vec::new()).unwrap();
    assert_eq!(engine.details(submix), Some((1, 43_875)));
    let format = Format { channels: 1, rate: 48_000, sample: Sample::F32, mask: 0 };
    let source = engine.source(&format, 0, 2.0, None, Vec::new()).unwrap();
    engine.submit(source, buffer(&SOUND, 1)).unwrap();
    engine.set(source, Set::Start, 0).unwrap();
    let mut out = [0.0; 1024];
    let mut short = None;
    engine.run(&mut out, &mut |_, event| {
        if let Event::VoicePassStart(_, bytes) = event {
            short = Some(bytes);
        }
    });
    assert_eq!((short, out), (Some(0), [0.5; 1024]));
    assert_eq!(engine.state(source), Some((1, 1, 1024)));
    assert_eq!(engine.destroy(master).err(), Some(Error::InUse));
}

/// Multiplies by what its parameter says, and may make two channels of one.
struct Gain(u32, f32);

impl Effect for Gain {
    fn channels(&self) -> (u32, u32) {
        (1, self.0)
    }

    fn run(&mut self, input: &[f32], _: bool, out: &mut [f32], _: bool) -> bool {
        out.chunks_mut(self.0 as usize).zip(input).for_each(|(out, x)| out.fill(x * self.1));
        true
    }

    fn parameters(&mut self, bytes: &[u8]) {
        self.1 = f32::from(bytes[0]);
    }

    fn read(&self, out: &mut [u8]) {
        out[0] = self.1 as u8;
    }
}

const MONO: Format = Format { channels: 1, rate: 1000, sample: Sample::F32, mask: 0 };

#[test]
fn the_engine_can_be_used_while_effects_run() {
    let mut engine = Engine::new();
    engine.master(1, 1000, Vec::new()).unwrap();
    let source = engine.source(&MONO, 0, 2.0, None, vec![Box::new(Gain(1, 1.0))]).unwrap();
    engine.submit(source, buffer(&SOUND, 1)).unwrap();
    engine.set(source, Set::Start, 0).unwrap();
    assert!(engine.running(source));
    let (mut out, mut bytes) = ([0.0; 10], [0]);
    // Whether the owner runs the effects or leaves them to the engine.
    for (pass, run) in [(0, true), (1, false)] {
        engine.run(&mut out, &mut |engine, event| {
            let Event::Effects(aside) = event else { return };
            assert_eq!(aside.voice(), source);
            engine.set(source, Set::Parameters { index: 0, bytes: &[3 + pass] }, 0).unwrap();
            assert_eq!(engine.parameters(source, 0, &mut [0]), Err(Error::Busy));
            assert_eq!(engine.effect_on(source, 0), Some(true));
            assert_eq!(engine.destroy(source).err(), Some(Error::Busy));
            assert_eq!(engine.state(source), Some((1, 1, 10 * (u64::from(pass) + 1))));
            if run {
                aside.run();
            }
        });
        // The new parameter is for the next pass.
        assert_eq!(out, [[0.5; 10], [1.5; 10]][usize::from(pass)]);
        assert_eq!((engine.parameters(source, 0, &mut bytes), bytes), (Ok(()), [3 + pass]));
    }
    assert_eq!(engine.destroy(source).unwrap().len(), 1);
}

#[test]
fn the_engine_can_be_used_while_an_effect_takes_its_parameters() {
    let mut engine = Engine::new();
    engine.master(1, 1000, Vec::new()).unwrap();
    let source = engine.source(&MONO, 0, 2.0, None, vec![Box::new(Gain(1, 1.0))]).unwrap();
    engine.submit(source, buffer(&SOUND, 1)).unwrap();
    engine.set(source, Set::Start, 0).unwrap();
    engine.start();
    engine.set(source, Set::Parameters { index: 0, bytes: &[2] }, 0).unwrap();
    // Whether the owner gives them or leaves it to the engine. Those set
    // meanwhile are for the next pass.
    for (run, next, gain) in [(true, 3, 1.0), (false, 4, 1.5)] {
        let (mut out, mut told) = ([0.0; 10], 0);
        engine.run(&mut out, &mut |engine, event| {
            let Event::Parameters(parameters) = event else { return };
            told += 1;
            assert_eq!(engine.parameters(source, 0, &mut [0]), Err(Error::Busy));
            assert_eq!(engine.effect_on(source, 0), Some(true));
            engine.set(source, Set::Parameters { index: 0, bytes: &[next] }, 0).unwrap();
            if run {
                parameters.run();
            }
        });
        assert_eq!((told, out), (1, [gain; 10]));
    }
}

/// Its six channels do not fit the buffers of the voices before it.
#[test]
fn a_wide_voice_made_as_a_pass_starts_plays_in_it() {
    let mut engine = Engine::new();
    engine.master(1, 1000, Vec::new()).unwrap();
    engine.start();
    let mut out = [0.0; 10];
    engine.run(&mut out, &mut |engine, event| {
        if let Event::PassStart = event {
            let source = engine.source(&Format { channels: 6, ..MONO }, 0, 2.0, None, Vec::new()).unwrap();
            engine.set(source, Set::Matrix { to: None, from: 6, into: 1, gains: &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0] }, 0).unwrap();
            engine.submit(source, buffer(&SOUND[..960], 1)).unwrap();
            engine.set(source, Set::Start, 0).unwrap();
        }
    });
    assert_eq!(out, [0.5; 10]);
}

#[test]
fn a_submix_made_as_a_pass_starts_is_heard_in_it() {
    let mut engine = Engine::new();
    engine.master(1, 1000, Vec::new()).unwrap();
    engine.start();
    let mut made = false;
    for pass in 0..3 {
        let mut out = [0.0; 10];
        engine.run(&mut out, &mut |engine, event| {
            if let Event::PassStart = event
                && !made
            {
                made = true;
                let submix = engine.submix(1, 1000, 0, 0, None, Vec::new()).unwrap();
                let source = engine.source(&MONO, 0, 2.0, Some(&[Route { to: submix, filter: false }]), Vec::new()).unwrap();
                engine.submit(source, buffer(&SOUND, 1)).unwrap();
                engine.set(source, Set::Start, 0).unwrap();
            }
        });
        assert_eq!(out, [0.5; 10], "pass {pass}");
    }
}

/// As Windows's 2.7 plays it: the new rate begins anew, on the line up from a
/// zero, with the frame after the last one played.
#[test]
fn another_rate_with_a_buffer_queued() {
    let mut engine = Engine::new();
    engine.master(1, 2000, Vec::new()).unwrap();
    let source = engine.source(&Format { rate: 2000, ..MONO }, 0, 2.0, None, Vec::new()).unwrap();
    let ramp: Vec<f32> = (1..=100).map(|x| x as f32).collect();
    engine.submit(source, buffer(&ramp, 1)).unwrap();
    engine.set(source, Set::Start, 0).unwrap();
    engine.start();
    let mut out = [0.0; 20];
    engine.run(&mut out, &mut |_, _| {});
    assert_eq!(out[..], ramp[..20]);
    assert_eq!(engine.source_rate(source, 1000, false), Err(Error::Invalid));
    assert_eq!(engine.source_rate(source, 1000, true), Ok(()));
    engine.run(&mut out, &mut |_, _| {});
    assert_eq!(out[..5], [0.0, 10.5, 21.0, 21.5, 22.0]);
}

#[test]
fn what_only_2_7_allows() {
    let mut engine = Engine::new();
    engine.master(2, 1000, Vec::new()).unwrap();
    let source = engine.source(&MONO, 0, 2.0, None, vec![Box::new(Gain(2, 1.0))]).unwrap();
    engine.set(source, Set::Channels(&[0.5, 0.25]), 0).unwrap();
    assert_eq!(engine.effects(source, Vec::new()).unwrap().len(), 1);
    assert_eq!(engine.out_channels(source), Some(1));
    let (mut levels, mut matrix) = ([0.0], [0.0; 2]);
    assert!(engine.channel_volumes(source, &mut levels) && engine.matrix(source, None, &mut matrix));
    assert_eq!((levels, matrix), ([1.0], [1.0; 2]));

    engine.submit(source, Buffer { bytes: std::ptr::null(), flags: 0x40, ..buffer(&[], 7) }).unwrap();
    engine.submit(source, buffer(&SOUND, 8)).unwrap();
    engine.set(source, Set::Start, 0).unwrap();
    let (mut out, mut told) = ([0.0; 20], Vec::new());
    engine.run(&mut out, &mut |_, event| match event {
        Event::BufferStart(_, context) => told.push(("start", context)),
        Event::BufferEnd(_, context) => told.push(("end", context)),
        Event::StreamEnd(_) => told.push(("stream", 0)),
        _ => {}
    });
    assert_eq!(told, [("start", 7), ("end", 7), ("stream", 0), ("start", 8)]);
    assert_eq!(out, [0.5; 20]);
}
