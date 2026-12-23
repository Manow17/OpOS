//! The effects' mathematics and their objects, driven as an engine would.

use super::echo::Echo;
use super::eq::Equalizer;
use super::limiter::Limiter;
use super::reverb::{Reverb, ReverbLayout, Settings};
use super::*;
use crate::abi::{TAG_FLOAT, table};
use core::ptr::null_mut;
use std::time::Instant;

const RATE: u32 = 48000;
const STEADY: Blend = Blend { share: 1.0, step: 0.0 };

fn cells(samples: &mut [f32]) -> &[Cell<f32>] {
    Cell::from_mut(samples).as_slice_of_cells()
}

/// XAUDIO2FX_REVERB_PARAMETERS of Windows 10.
#[derive(Clone, Copy)]
struct Native {
    wet: f32,
    reflections: u32,
    /// ReverbDelay to HighEQCutoff.
    small: [u8; 13],
    /// RoomFilterFreq to RoomSize.
    real: [f32; 8],
    late_off: u32,
}

const DEFAULT: Native = Native { wet: 100.0, reflections: 5, small: [5, 5, 5, 6, 6, 27, 27, 8, 8, 8, 4, 8, 4], real: [5000.0, 0.0, 0.0, 0.0, 0.0, 1.0, 100.0, 100.0], late_off: 0 };
const DECAY: usize = 5;

impl Native {
    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(self.wet.to_le_bytes());
        b.extend(self.reflections.to_le_bytes());
        b.extend(self.small);
        self.real.iter().for_each(|v| b.extend(v.to_le_bytes()));
        b.extend(self.late_off.to_le_bytes());
        b
    }
    fn reverb(&self, from: usize, to: usize, rate: u32) -> Reverb {
        let mut r = Reverb::new(Some(ReverbLayout::Win10), (from, to), rate);
        r.set(&self.bytes());
        r
    }
}

/// Runs `input` (interleaved, `from` channels) through an effect in passes of 480 frames.
fn play(dsp: &mut dyn Dsp, input: &[f32], from: usize, to: usize) -> Vec<f32> {
    let mut out = Vec::new();
    for pass in input.chunks(480 * from) {
        let mut pass = pass.to_vec();
        let mut made = vec![9.0; pass.len() / from * to];
        dsp.run(cells(&mut pass), cells(&mut made), true, STEADY);
        out.extend(made);
    }
    out
}

fn impulse(frames: usize, channels: usize) -> Vec<f32> {
    let mut v = vec![0.0; frames * channels];
    v[..channels].fill(1.0);
    v
}

struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
    fn take(&mut self, count: usize) -> Vec<f32> {
        (0..count).map(|_| self.next()).collect()
    }
}

fn energy(v: &[f32]) -> f64 {
    v.iter().map(|&x| f64::from(x).powi(2)).sum()
}

/// Seconds for 60 dB, from the straight part (-5 to -45 dB) of the energy still to come.
fn rt60(response: &[f32], rate: u32) -> f64 {
    let total = energy(response);
    let mut left = total;
    let mut points = Vec::new();
    for (i, x) in response.iter().enumerate() {
        left -= f64::from(*x).powi(2);
        let db = 10.0 * (left / total).max(1e-30).log10();
        if (-45.0..=-5.0).contains(&db) {
            points.push((i as f64 / f64::from(rate), db));
        }
    }
    let n = points.len() as f64;
    let (mx, my) = (points.iter().map(|p| p.0).sum::<f64>() / n, points.iter().map(|p| p.1).sum::<f64>() / n);
    let slope = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / points.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>();
    -60.0 / slope
}

#[test]
fn the_reverb_fades_as_decay_time_says() {
    for rate in [20000, 22050, 44100, 48000] {
        for decay in [0.3, 0.5, 1.0, 2.0, 5.0, 10.0] {
            for (room, density) in [(100.0, 100.0), (30.0, 100.0), (1.0, 0.0)] {
                let mut p = DEFAULT;
                p.real[DECAY] = decay;
                (p.real[6], p.real[7]) = (density, room);
                p.real[3] = -100.0; // the late field alone
                let out = play(&mut p.reverb(1, 1, rate), &impulse((decay * 1.2 * rate as f32) as usize + rate as usize / 5, 1), 1, 1);
                let measured = rt60(&out, rate);
                assert!((measured / f64::from(decay) - 1.0).abs() < 0.1, "{rate} Hz, {decay} s, room {room}, density {density}: {measured}");
            }
        }
    }
}

/// The band pass of a response around `hertz`, for decay times by frequency.
fn band(response: &[f32], hertz: f64) -> Vec<f32> {
    let w = 2.0 * core::f64::consts::PI * hertz / f64::from(RATE);
    let alpha = w.sin() / 4.0;
    let (mut x, mut y) = ([0.0; 2], [0.0; 2]);
    let once = |v: f64, x: &mut [f64; 2], y: &mut [f64; 2]| {
        let out = (alpha * (v - x[1]) + 2.0 * w.cos() * y[0] - (1.0 - alpha) * y[1]) / (1.0 + alpha);
        (*x, *y) = ([v, x[0]], [out, y[0]]);
        out
    };
    response.iter().map(|&v| once(f64::from(v), &mut x, &mut y) as f32).collect()
}

#[test]
fn high_and_low_frequencies_have_their_own_decay() {
    let mut p = DEFAULT;
    p.real[DECAY] = 2.0;
    p.real[3] = -100.0;
    (p.small[9], p.small[11]) = (6, 6); // both a factor of 10^-0.5
    let out = play(&mut p.reverb(1, 1, RATE), &impulse(120_000, 1), 1, 1);
    let [low, middle, high] = [40.0, 1000.0, 15000.0].map(|f| rt60(&band(&out, f), RATE));
    // The filters are gentle: 1 kHz has a little of both.
    assert!((1.4..2.1).contains(&middle), "{low} {middle} {high}");
    assert!((0.6..1.3).contains(&low) && (0.6..0.9).contains(&high), "{low} {middle} {high}");
}

#[test]
fn dry_sound_passes_the_reverb_exactly() {
    let mut p = DEFAULT;
    p.wet = 0.0;
    let noise = Noise(1).take(9600);
    assert_eq!(play(&mut p.reverb(2, 2, RATE), &noise, 2, 2), noise);
    assert_eq!(play(&mut p.reverb(1, 1, RATE), &noise, 1, 1), noise);
    let six = play(&mut p.reverb(2, 6, RATE), &noise, 2, 6);
    for (i, o) in noise.chunks(2).zip(six.chunks(6)) {
        assert_eq!(o, [i[0], i[1], 0.5 * (i[0] + i[1]), 0.0, 0.0, 0.0]);
    }
    let eight = play(&mut p.reverb(1, 8, RATE), &noise, 1, 8);
    for (i, o) in noise.iter().zip(eight.chunks(8)) {
        assert_eq!(o, [*i, *i, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }
}

/// How loud the parts are: within 2 dB of Windows's energies for an impulse.
#[test]
fn the_reverb_is_as_loud_as_windows() {
    let near = |measured: f64, windows: f64, what: &str| assert!((10.0 * (measured / windows).log10()).abs() < 2.0, "{what}: {measured} for {windows}");
    let mut early = DEFAULT;
    early.real[4] = -100.0;
    near(energy(&play(&mut early.reverb(1, 1, RATE), &impulse(96000, 1), 1, 1)), 0.215, "early");
    for (decay, windows) in [(0.3, 0.0641), (1.0, 0.0577), (3.0, 0.0702)] {
        let mut late = DEFAULT;
        late.real[3] = -100.0;
        late.real[DECAY] = decay;
        near(energy(&play(&mut late.reverb(1, 1, RATE), &impulse(240_000, 1), 1, 1)), windows, "late");
    }
    let mut left = vec![0.0; 192_000];
    left[0] = 1.0;
    let out = play(&mut DEFAULT.reverb(2, 8, RATE), &left, 2, 8);
    let speaker = |c: usize| energy(&out.iter().skip(c).step_by(8).copied().collect::<Vec<_>>());
    near(speaker(0) + speaker(1), 0.275, "front");
    near(speaker(2), 0.0688, "centre");
    assert_eq!(speaker(3), 0.0);
    near(speaker(4) + speaker(5), 0.015, "back");
    near(speaker(6) + speaker(7), 0.0599, "sides");
}

#[test]
fn the_reverb_is_stable_with_any_parameters() {
    let mut noise = Noise(7);
    let extremes = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -1e30, 1e30, 1.0, 100.0];
    for round in 0..120u32 {
        let mut p = Native { small: [if round % 2 == 0 { 0 } else { 255 }; 13], reflections: if round % 3 == 0 { u32::MAX } else { 0 }, late_off: 0, ..DEFAULT };
        for v in &mut p.real {
            *v = extremes[(noise.next().abs() * 8.0) as usize % 8];
        }
        p.wet = extremes[round as usize % 8];
        let mut r = p.reverb(2, 6, if round % 2 == 0 { 48000 } else { 20000 });
        let mut input = noise.take(9600);
        input[50] = f32::NAN;
        input[51] = f32::INFINITY;
        let first = play(&mut r, &input[96..], 2, 6);
        let _ = play(&mut r, &input[..96], 2, 6); // a NaN goes past, but does not stay
        let mut later = play(&mut r, &noise.take(96000), 2, 6);
        later.extend(first);
        // 2 x 20 dB is the most the gains allow.
        assert!(later.iter().all(|v| v.abs() < 1000.0), "round {round}: {:?}", later.iter().find(|v| !(v.abs() < 1000.0)));
    }
}

#[test]
fn the_reverb_comes_to_rest_and_silence_costs_nothing() {
    let mut p = DEFAULT;
    p.real[DECAY] = 0.5;
    let mut r = p.reverb(2, 2, RATE);
    play(&mut r, &Noise(3).take(96000), 2, 2);
    assert!(!r.resting());
    let quiet = vec![0.0; 960];
    let pass = |r: &mut Reverb| {
        let begin = Instant::now();
        let out = play(r, &quiet, 2, 2);
        (begin.elapsed(), out)
    };
    let mut passes = 0;
    let mut slowest = std::time::Duration::ZERO;
    let mut fastest = std::time::Duration::MAX;
    while !r.resting() {
        let took = (0..10).map(|_| pass(&mut r).0).min().unwrap();
        (slowest, fastest) = (slowest.max(took), if r.resting() { fastest } else { fastest.min(took) });
        passes += 10;
        assert!(passes < 1000);
    }
    // 180 dB at 0.5 s for 60 dB, and the half second it waits.
    assert!((150..=300).contains(&passes), "{passes}");
    assert_eq!(pass(&mut r).1, quiet);
    assert!(slowest < fastest * 8, "denormals: {slowest:?} against {fastest:?}");
    // It wakes up as if new.
    let again = play(&mut r, &impulse(4800, 2), 2, 2);
    assert_eq!(again, play(&mut p.reverb(2, 2, RATE), &impulse(4800, 2), 2, 2));
}

#[test]
fn fx_reverb_begins_and_fades_with_the_size() {
    for (diffusion, size, begins, seconds) in [(0.9f32, 0.6f32, 3299, 1.94), (0.0, 1.0, 5501, 2.06), (0.5, 0.3, 1657, 0.84)] {
        let mut r = Reverb::new(None, (1, 1), RATE);
        r.set(&[diffusion.to_le_bytes(), size.to_le_bytes()].concat());
        let out = play(&mut r, &impulse(144_000, 1), 1, 1);
        let first = out.iter().position(|v| v.abs() > 1e-6).unwrap() as i32;
        assert!((first - begins).abs() < 100, "{first} for {begins}");
        let measured = rt60(&out, RATE);
        assert!((measured / seconds - 1.0).abs() < 0.35, "{measured} for {seconds}");
    }
}

#[test]
fn echoes_come_back_blurred_and_quieter() {
    let mut e = Echo::new(1, RATE, 500.0);
    e.set(&[0.5f32, 0.5, 1.0].map(f32::to_le_bytes).concat());
    let out = play(&mut e, &impulse(480, 1), 1, 1);
    // As Windows has it, sample for sample.
    let mut expected = [0.0; 146];
    expected[0] = 0.5;
    expected[48] = 0.433_012_7;
    (expected[96], expected[97]) = (0.108_253_174, 0.108_253_174);
    (expected[144], expected[145]) = (0.027_063_293, 0.054_126_587);
    assert_eq!(out[..146], expected);
    // Parameters nobody may give neither crash nor explode it.
    for bad in [f32::NAN, f32::INFINITY, -1e30, 1e30] {
        e.set(&[0.5, bad, bad].map(f32::to_le_bytes).concat());
        assert!(play(&mut e, &Noise(5).take(48000), 1, 1).iter().all(|v| v.abs() < 1000.0));
    }
}

/// Noise that fades in, has a silent pass and gets new parameters on the
/// way: a hash of Windows's samples (`xa2fx.cpp` prints the same).
#[test]
fn the_echo_is_windows_to_the_last_bit() {
    let sets = [[0.5f32, 0.5, 10.0], [0.3, 0.7, 3.3], [0.9, 0.31, 1.0]].map(|set| set.map(f32::to_le_bytes).concat());
    for (first, channels, rate, windows) in [(0, 1, 48000, 0x1b5e_133au32), (0, 6, 48000, 0xd2f4_99a4), (1, 1, 44100, 0x1464_7ef8), (1, 2, 44100, 0x7736_4bf5)] {
        let mut e = Echo::new(channels, rate, 500.0);
        e.set(&sets[first]);
        let mut noise = Noise(first as u32 + 1);
        let mut hash = 2_166_136_261u32;
        for pass in 0..60 {
            let mut samples = noise.take(480 * channels);
            let both = cells(&mut samples);
            e.run(both, both, pass != 20, Blend::new(pass > 0, true, 480));
            hash = samples.iter().fold(hash, |h, v| (h ^ v.to_bits()).wrapping_mul(16_777_619));
            if pass == 40 {
                e.set(&sets[first + 1]);
            }
        }
        assert_eq!(hash, windows, "{channels} channels at {rate}");
    }
}

/// The gain in dB for a sine.
fn response(dsp: &mut dyn Dsp, hertz: f64) -> f64 {
    let sine: Vec<f32> = (0..48000).map(|i| (0.1 * (2.0 * core::f64::consts::PI * hertz * f64::from(i) / f64::from(RATE)).sin()) as f32).collect();
    dsp.reset();
    let out = play(dsp, &sine, 1, 1);
    10.0 * (energy(&out[24000..]) / energy(&sine[24000..])).log10()
}

#[test]
fn the_equalizer_has_windows_curve() {
    let mut eq = Equalizer::new(1, RATE);
    let flat = EQUALIZER_DEFAULTS;
    eq.set(&flat.map(f32::to_le_bytes).concat());
    let noise = Noise(2).take(4800);
    assert_eq!(play(&mut eq, &noise, 1, 1), noise);
    let mut boost = flat;
    boost[3..6].copy_from_slice(&[1000.0, 4.0, 1.0]);
    eq.set(&boost.map(f32::to_le_bytes).concat());
    for (hertz, db) in [(100.0, 2.004), (500.0, 10.248), (1000.0, 12.041), (4000.0, 6.229), (10000.0, 1.558)] {
        assert!((response(&mut eq, hertz) - db).abs() < 0.02, "{hertz}");
    }
    boost[4] = 0.126;
    eq.set(&boost.map(f32::to_le_bytes).concat());
    for (hertz, db) in [(100.0, -0.170), (500.0, -4.307), (1000.0, -17.993)] {
        assert!((response(&mut eq, hertz) - db).abs() < 0.02, "{hertz}");
    }
    for bad in [f32::NAN, f32::INFINITY, -1e30, 0.0] {
        eq.set(&[bad; 12].map(f32::to_le_bytes).concat());
        eq.reset();
        assert!(play(&mut eq, &noise, 1, 1).iter().all(|v| v.is_finite()));
    }
}

#[test]
fn the_limiter_limits_and_lifts() {
    let settings = |release: u32, loudness: u32| [release.to_le_bytes(), loudness.to_le_bytes()].concat();
    let mut l = Limiter::new(1, RATE);
    l.set(&settings(6, 1000));
    for (level, windows) in [(0.01, 0.104), (0.1, 0.41), (0.25, 0.69), (1.0, 1.0), (10.0, 1.0)] {
        l.reset();
        let sine: Vec<f32> = (0..96000).map(|i| level * (i as f32 * 0.130_9).sin()).collect();
        let out = play(&mut l, &sine, 1, 1);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
        let peak = out[48000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak / windows - 1.0).abs() < 0.12, "{level}: {peak} for {windows}");
    }
    // 1024 frames late, and never clipped flat by a sudden peak.
    l.reset();
    let mut sudden = vec![0.01; 9600];
    sudden[5000] = 8.0;
    let out = play(&mut l, &sudden, 1, 1);
    let top = (0..9600).max_by(|&a, &b| out[a].total_cmp(&out[b])).unwrap();
    assert_eq!(top, 6024);
    assert!((0.8..=1.0).contains(&out[top]), "{}", out[top]);
    assert!(out[..top].iter().chain(&out[top + 1..]).all(|v| v.abs() < 0.5));
}

// ------------------------------------------------------- the objects ----

fn format(channels: u16, rate: u32) -> WaveFormat {
    let block = channels * 4;
    WaveFormat { tag: TAG_FLOAT, channels, rate, bytes_per_second: rate * u32::from(block), block, bits: 32, extra: 0 }
}

/// An effect's two interfaces.
struct Made(*mut c_void, *mut c_void);

impl Made {
    fn new(object: *mut c_void, parameters: Guid) -> Made {
        let mut p = null_mut();
        // SAFETY: a new object.
        assert_eq!(unsafe { (table::<XapoTable>(object).unknown.query)(object, &parameters, &mut p) }, S_OK);
        Made(object, p)
    }
    fn lock(&self, from: u16, to: u16, frames: u32) -> i32 {
        let (a, b) = (format(from, RATE), format(to, RATE));
        // SAFETY: our object and formats.
        unsafe { (table::<XapoTable>(self.0).lock)(self.0, 1, &LockParameters { format: &a, frames }, 1, &LockParameters { format: &b, frames }) }
    }
    fn pass(&self, input: &mut [f32], channels: usize, flags: u32, on: bool) -> u32 {
        let from = ProcessParameters { buffer: input.as_mut_ptr().cast(), flags, frames: (input.len() / channels) as u32 };
        let mut to = from;
        // SAFETY: our object and buffers.
        unsafe { (table::<XapoTable>(self.0).process)(self.0, 1, &from, 1, &mut to, on.into()) };
        to.flags
    }
    fn set(&self, bytes: &[u8]) {
        // SAFETY: our object and bytes.
        unsafe { (table::<XapoParametersTable>(self.1).set)(self.1, bytes.as_ptr().cast(), bytes.len() as u32) };
    }
    fn get(&self, size: usize) -> Vec<u8> {
        let mut bytes = vec![0xCD; size];
        // SAFETY: as above.
        unsafe { (table::<XapoParametersTable>(self.1).get)(self.1, bytes.as_mut_ptr().cast(), size as u32) };
        bytes
    }
    fn levels(&self, channels: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut peaks, mut means) = (vec![-7.0; channels], vec![-7.0; channels]);
        let mut asked = Levels { peaks: peaks.as_mut_ptr(), means: means.as_mut_ptr(), channels: channels as u32 };
        // SAFETY: as above.
        unsafe { (table::<XapoParametersTable>(self.1).get)(self.1, (&raw mut asked).cast(), size_of::<Levels>() as u32) };
        (peaks, means)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: the two references `new` has.
        unsafe {
            assert_eq!(opos_com::release(self.1), 1);
            assert_eq!(opos_com::release(self.0), 0);
        }
    }
}

#[test]
fn the_meter_answers_for_the_last_pass() {
    let m = Made::new(create_volume_meter(), IID_XAPO_PARAMETERS);
    assert_eq!(m.levels(1), (vec![-7.0], vec![-7.0]));
    assert_eq!(m.lock(2, 1, 480), E_FORMAT_UNSUPPORTED);
    assert_eq!(m.lock(2, 2, 480), S_OK);
    assert_eq!(m.levels(2), (vec![0.0; 2], vec![0.0; 2]));
    let mut half = [0.5, -0.25].repeat(480);
    assert_eq!(m.pass(&mut half, 2, BUFFER_VALID, true), BUFFER_VALID);
    assert_eq!(m.levels(3), (vec![0.5, 0.25, 0.0], vec![0.5, 0.25, 0.0]));
    assert_eq!(m.pass(&mut half[..200], 2, BUFFER_VALID, true), BUFFER_VALID);
    assert_eq!(m.levels(1).1[0], (25.0f32 / 480.0).sqrt());
    assert_eq!(m.pass(&mut half, 2, BUFFER_SILENT, true), BUFFER_SILENT);
    assert_eq!(m.levels(2), (vec![0.0; 2], vec![0.0; 2]));
    m.pass(&mut half, 2, BUFFER_VALID, true);
    m.pass(&mut half, 2, BUFFER_VALID, false);
    assert_eq!(m.levels(2), (vec![0.0; 2], vec![0.0; 2]));
    m.pass(&mut [], 2, BUFFER_VALID, true);
    let (peaks, means) = m.levels(1);
    assert!(peaks[0].is_nan() && means[0] == 0.0);
}

#[test]
fn reverb_objects_keep_and_answer_their_parameters() {
    for (kind, iid) in [(ReverbLayout::Win10, IID_XAPO_PARAMETERS), (ReverbLayout::V8, IID_XAPO_PARAMETERS), (ReverbLayout::V7, IID_XAPO_PARAMETERS_7)] {
        let m = Made::new(create_reverb(kind), iid);
        let size = kind.size();
        assert_eq!(m.get(size), vec![0; size]);
        assert_eq!(m.lock(2, 6, 480), S_OK);
        assert_eq!(m.get(size), kind.defaults());
        assert_eq!(m.get(size + 4)[size..], [0xCD; 4]);
        let mut other = kind.defaults();
        other[9] = 77;
        m.set(&other);
        m.set(&other[..size - 1]);
        assert_eq!(m.get(size), kind.defaults());
        let mut quiet = vec![0.0; 480 * 6];
        m.pass(&mut quiet[..960], 2, BUFFER_VALID, false);
        assert_eq!(m.get(size), other);
        assert_eq!(m.lock(1, 1, 480), S_OK);
        assert_eq!(m.get(size), other);
        assert_eq!(m.lock(1, 1, 0), E_FORMAT_UNSUPPORTED);
    }
    assert_eq!(ReverbLayout::Win10.defaults(), DEFAULT.bytes());
    // SAFETY: Settings only reads.
    let _ = Settings::native(ReverbLayout::V7, &ReverbLayout::V7.defaults());
}

#[test]
fn fx_objects_come_by_class() {
    let make = |class: &Class, init: *const f32| {
        let mut out = null_mut();
        // SAFETY: valid pointers.
        assert_eq!(unsafe { create_fx(&class.clsid, init.cast(), 4, &mut out) }, S_OK);
        Made::new(out, IID_XAPO_PARAMETERS)
    };
    let mut out = 1usize as *mut c_void;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { create_fx(&IID_XAPO, core::ptr::null(), 0, &mut out) }, E_OUTOFMEMORY);
    assert_eq!(out as usize, 1);
    for class in &FX {
        let m = make(class, core::ptr::null());
        assert_eq!(m.lock(2, 2, 480), S_OK);
        assert_eq!(m.get(class.effect.size()), class.effect.defaults(USUAL_DELAY));
        let mut sound = Noise(9).take(960);
        for (flags, on) in [(BUFFER_VALID, true), (BUFFER_VALID, true), (BUFFER_SILENT, true), (BUFFER_VALID, false), (BUFFER_VALID, false), (BUFFER_SILENT, false)] {
            let before = sound.clone();
            let gave = m.pass(&mut sound, 2, flags, on);
            assert!(sound.iter().all(|v| v.is_finite()));
            let runs = flags == BUFFER_VALID || (on && class.effect.has_tail());
            assert_eq!(gave, if runs { BUFFER_VALID } else { BUFFER_SILENT });
            if gave == BUFFER_SILENT {
                assert_eq!(sound, before);
            }
        }
    }
    for (longest, delay) in [(100.0f32, 100.0f32), (0.5, 0.5), (3000.0, 500.0), (f32::INFINITY, 500.0), (f32::NAN, 0.0), (-1.0, 0.0)] {
        let m = make(&FX[3], &longest);
        assert_eq!(m.lock(1, 1, 480), S_OK);
        assert_eq!(m.get(12)[8..], delay.to_le_bytes());
    }
}
