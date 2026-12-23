use super::spectrum::Fft;
use super::*;
use core::f64::consts::PI;
use std::vec;

const RATE: u32 = 48_000;

fn sound(list: &[Tone], count: usize) -> Vec<f32> {
    let mut out = vec![0.0; count];
    tones(RATE, list, 0, &mut out);
    out
}

fn noise(seed: u64, count: usize) -> Vec<f32> {
    let mut out = vec![0.0; count];
    Random::new(seed).fill_f32(&mut out);
    out
}

fn add(to: &mut [f32], sound: &[f32], gain: f32) {
    to.iter_mut().zip(sound).for_each(|(x, y)| *x += y * gain);
}

#[track_caller]
fn near(value: f64, wanted: f64, by: f64) {
    assert!(
        (value - wanted).abs() <= by,
        "{value} is not {wanted} within {by}"
    );
}

/// The design's recurrence, written out as a test program has it.
#[test]
fn random_numbers() {
    let mut x = 7u64;
    let mut samples = vec![0; 200_000];
    super::noise(7, &mut samples);
    for &sample in &samples {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        assert_eq!(sample, (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16);
    }
    // Seed 1 by hand: x becomes 0x2000001, whose product's top 16 bits these are.
    let mut first = [0];
    super::noise(1, &mut first);
    assert_eq!(first[0], (0x200_0001u64.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16);
    super::noise(0, &mut samples[..1]);
    assert_eq!(samples[0], first[0], "0 is taken for 1");
    super::noise(7, &mut samples);
    super::noise(7, &mut samples);
    assert!(samples.contains(&i16::MIN) && samples.contains(&i16::MAX));
    let noise = noise(9, 100_000);
    assert!(noise.iter().all(|x| (-1.0..1.0).contains(x)));
    near(rms(&noise), 1.0 / 3f64.sqrt(), 0.003);
    near(fit(RATE, &noise, 0.0).offset, 0.0, 0.006);
}

#[test]
fn levels() {
    near(db(0.5), -6.0206, 1e-4);
    near(db(-10.0), 20.0, 1e-12);
    near(from_db(-60.0), 0.001, 1e-15);
    assert_eq!(
        (db(0.0), from_db(f64::NEG_INFINITY)),
        (f64::NEG_INFINITY, 0.0)
    );
    assert_eq!((rms(&[0.5, -0.5]), peak(&[0.25, -0.5])), (0.5, 0.5));
    assert_eq!(channel(&[1.0, 2.0, 3.0, 4.0, 5.0], 2, 1), [2.0, 4.0]);
    assert_eq!(channel(&[1.0], 0, 0), []);
    assert_eq!(channel(&[1.0], 1, 1), []);
}

#[test]
fn tones_join_and_do_not_drift() {
    let list = [
        Tone {
            phase: 0.3,
            ..Tone::new(997.3, 0.4)
        },
        Tone::new(12_345.0, 0.2),
    ];
    let whole = sound(&list, 5000);
    let mut parts = vec![0.0; 5000];
    let mut first = 0;
    for part in parts.chunks_mut(441) {
        tones(RATE, &list, first, part);
        first += part.len() as u64;
    }
    assert_eq!(whole, parts);
    for (n, &x) in whole.iter().enumerate() {
        let at = |t: &Tone| t.level * (TAU * t.frequency * n as f64 / 48e3 + t.phase).sin();
        near(f64::from(x), list.iter().map(at).sum(), 1e-7);
    }
    // A day later a whole number of hertz is where it began.
    let mut late = vec![0.0; 1000];
    tones(RATE, &[Tone::new(997.0, 1.0)], 48_000 * 86_400, &mut late);
    assert_eq!(late, sound(&[Tone::new(997.0, 1.0)], 1000));
}

#[test]
fn a_tone_is_measured() {
    let tone = Tone {
        frequency: 997.0,
        level: 0.25,
        phase: -2.0,
    };
    let mut samples = sound(&[tone], 9600);
    samples.iter_mut().for_each(|x| *x += 0.125);
    let clean = fit(RATE, &samples, 997.0);
    near(clean.level, 0.25, 1e-9);
    near(clean.phase, -2.0, 1e-8);
    near(clean.offset, 0.125, 1e-9);
    assert!(db(clean.noise) < -155.0, "{}", db(clean.noise));
    // Even noise 40 dB under full scale: rms 0.00577.
    add(&mut samples, &noise(1, 9600), 0.01);
    let noisy = fit(RATE, &samples, 997.0);
    near(noisy.noise, 0.01 / 3f64.sqrt(), 1e-4);
    near(noisy.level, 0.25, 3e-4);
    near(noisy.snr(), db(0.25 / 2f64.sqrt() / 0.005774), 0.15);
}

/// The tools' own floor: what `f32` samples leave of a full-scale tone.
#[test]
fn noise_floor() {
    let samples = sound(&[Tone::new(1234.5, 1.0)], 48_000);
    let fit = fit(RATE, &samples, 1234.5);
    std::println!("snr of a clean f32 tone: {:.1} dB", fit.snr());
    assert!(fit.snr() > 148.0);
    let spectrum = Spectrum::of(RATE, &samples);
    let rest = spectrum.outside(&[(1234.5, 1234.5)]);
    std::println!("highest line beside it: {rest:?}");
    assert!(rest.level < -170.0);
    // Without rounding to f32.
    let mut wave = Wave::new(1234.5, 48e3, 0, 0.0);
    let exact: Vec<f64> = (0..48_000).map(|_| wave.step().0).collect();
    let rest = Spectrum::new(exact.into_iter(), RATE).outside(&[(1234.5, 1234.5)]);
    std::println!("and of an f64 tone: {rest:?}");
    assert!(rest.level < -179.0);
}

#[test]
fn tones_are_found() {
    for (i, frequency) in [31.7, 50.0, 440.0, 997.123, 7000.01, 19_999.9, 23_950.0]
        .into_iter()
        .enumerate()
    {
        let tone = Tone {
            frequency,
            level: 0.3,
            phase: i as f64,
        };
        let mut samples = sound(&[tone], 4800);
        samples.iter_mut().for_each(|x| *x -= 0.5);
        let (found, fit) = find_tone(RATE, &samples);
        near(found, frequency, 1e-5);
        near(fit.level, 0.3, 1e-6);
        near(fit.offset, -0.5, 1e-6);
        assert!(fit.noise < 1e-7);
    }
    // Beside others and noise.
    let mut samples = sound(&[Tone::new(1000.3, 0.5), Tone::new(1500.0, 0.4)], 4800);
    add(&mut samples, &noise(3, 4800), 0.001);
    let (found, fit) = find_tone(RATE, &samples);
    near(found, 1000.3, 0.005);
    near(fit.noise, 0.4 / 2f64.sqrt(), 0.001);
}

#[test]
fn the_short_forms_agree() {
    let mut samples = vec![0.0; 4800];
    tone(RATE, 997.0, 0.25, &mut samples);
    assert_eq!(samples, sound(&[Tone::new(997.0, 0.25)], 4800));
    assert!(samples[0] == 0.0 && samples[1] > 0.0);
    let clean = spectrum(RATE, &samples);
    near(clean.hertz, 997.0, 1e-5);
    near(clean.level.into(), 0.25, 1e-6);
    assert!(clean.rest < 1e-7);
    // A second tone, and an offset, count by their power.
    add(&mut samples, &sound(&[Tone::new(3000.0, 0.03)], 4800), 1.0);
    near(spectrum(RATE, &samples).rest.into(), 0.03, 1e-4);
    samples.iter_mut().for_each(|x| *x += 0.1);
    near(spectrum(RATE, &samples).rest.into(), (0.0009f64 + 0.02).sqrt(), 1e-4);
    let silent = Strongest { hertz: 0.0, level: 0.0, rest: 0.0 };
    assert_eq!((spectrum(RATE, &[0.0; 99]), spectrum(RATE, &[])), (silent, silent));
    assert_eq!(spectrum(RATE, &[f32::NAN; 99]).rest, f32::INFINITY);
    assert_eq!(loudness(&[0.5, -0.5, 0.5, -0.5]), Loudness { peak: 0.5, rms: 0.5 });
    assert_eq!(loudness(&[]), Loudness { peak: 0.0, rms: 0.0 });
    assert_eq!(find(&[1.0], &[0.0, 0.0, 0.5]), Some((2, 1.0)));
    assert_eq!(find(&[1.0], &[0.0]), None);
}

#[test]
fn spectrum_levels() {
    // 100 dB apart, 1 kHz from each other, a tenth of a second.
    let samples = sound(&[Tone::new(5000.0, 1.0), Tone::new(6000.0, 1e-5)], 4800);
    let both = Spectrum::of(RATE, &samples);
    near(both.level_near(5000.0), 0.0, 0.01);
    near(both.level_near(6000.0), -100.0, 0.01);
    let second = both.outside(&[(5000.0, 5000.0)]);
    near(second.frequency, 6000.0, 0.1);
    near(second.level, -100.0, 0.01);
    assert!(both.outside(&[(5000.0, 6000.0)]).level < -155.0);
    // Wherever a tone lies between the levels, and whatever the length.
    for count in [4096, 4097, 6000, 8191] {
        for i in 0..8 {
            let frequency = 3000.0 + f64::from(i) * 0.9;
            let one = Spectrum::of(RATE, &sound(&[Tone::new(frequency, 0.5)], count));
            near(one.peak().level, db(0.5), 0.005);
            near(one.level_near(frequency), db(0.5), 0.005);
            near(one.peak().frequency, frequency, 0.05);
            let raw = one.levels.iter().fold(0.0, |most: f64, &x| most.max(x));
            near(db(raw), db(0.5) - 0.06, 0.0601);
        }
    }
    near(db(Spectrum::of(RATE, &[0.5; 1000]).levels[0]), 0.0, 1e-9);
}

#[test]
fn transform_is_fourier_s() {
    for size in [2, 4, 64, 256] {
        let mut random = Random::new(size as u64);
        let input: Vec<_> = (0..size)
            .map(|_| (f64::from(random.f32()), f64::from(random.f32())))
            .collect();
        let fft = Fft::new(size);
        let mut data = input.clone();
        fft.forward(&mut data);
        for k in 0..size {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, x) in input.iter().enumerate() {
                let (s, c) = (-2.0 * PI * (k * n % size) as f64 / size as f64).sin_cos();
                re += x.0 * c - x.1 * s;
                im += x.0 * s + x.1 * c;
            }
            let found = data[fft.place(k)];
            near(found.0, re, 1e-13 * size as f64);
            near(found.1, im, 1e-13 * size as f64);
        }
        fft.inverse(&mut data);
        for (x, y) in data.iter().zip(&input) {
            near(x.0 / size as f64, y.0, 1e-15 * size as f64);
            near(x.1 / size as f64, y.1, 1e-15 * size as f64);
        }
    }
}

/// A chord that fades, as a system sound does.
fn chime(count: usize) -> Vec<f32> {
    let mut out = sound(
        &[
            Tone::new(523.3, 0.3),
            Tone::new(784.0, 0.3),
            Tone::new(1318.5, 0.2),
        ],
        count,
    );
    for (i, x) in out.iter_mut().enumerate() {
        *x *= (1.0 - i as f32 / count as f32).powi(2);
    }
    out
}

#[test]
fn a_sound_is_found() {
    let chime = chime(6000);
    for start in [0, 1, 18_000, 18_770, 37_538, 60_001, 94_000] {
        let mut samples = vec![0.0; 100_000];
        add(&mut samples[start..], &chime, 0.01);
        let found = locate(&chime, &samples).unwrap();
        assert_eq!(found.start, start);
        near(found.score, 1.0, 1e-6);
        near(found.gain, 0.01, 1e-6);
        // Under noise as strong, then five times that.
        let level = (0.01 * rms(&chime) * 3f64.sqrt()) as f32;
        add(&mut samples, &noise(start as u64, 100_000), level);
        let found = locate(&chime, &samples).unwrap();
        assert_eq!(found.start, start);
        near(found.score, 0.5f64.sqrt(), 0.02);
        near(found.gain, 0.01, 0.0005);
        add(&mut samples, &noise(77, 100_000), 5.0 * level);
        let found = locate(&chime, &samples).unwrap();
        assert!(found.start.abs_diff(start) <= 3);
        near(found.score, 1.0 / 27f64.sqrt(), 0.05);
        near(found.gain, 0.01, 0.002);
    }
    // Strangers.
    let score = locate(&chime, &noise(5, 100_000)).map_or(0.0, |found| found.score);
    assert!(score < 0.1, "{score}");
    assert!(locate(&chime, &vec![0.0; 100_000]).is_none());
    assert!(locate(&chime, &chime[1..]).is_none());
    // Nothing else, and a short one.
    assert_eq!(locate(&chime, &chime).unwrap().start, 0);
    assert_eq!(
        locate(&[1.0], &[0.0, 0.0, 0.5]).unwrap(),
        Found {
            start: 2,
            score: 1.0,
            gain: 0.5
        }
    );
    // Next to it all but silence, in which rounding must not be recognised.
    let mut samples: Vec<f32> = noise(8, 60_000).iter().map(|x| x * 1e-20).collect();
    add(&mut samples[500..], &chime, 1.0);
    assert_eq!(locate(&chime, &samples).unwrap().start, 500);
    // Upside down is not the sound.
    let down: Vec<f32> = chime.iter().map(|x| -x).collect();
    assert!(locate(&chime, &down).is_none());
}

#[test]
#[ignore = "a measurement: three minutes of sound"]
fn speed_of_find() {
    let chime = chime(48_000);
    let mut samples = noise(1, 180 * 48_000);
    samples.iter_mut().for_each(|x| *x *= 0.1);
    add(&mut samples[7_000_000..], &chime, 0.5);
    let time = std::time::Instant::now();
    let found = locate(&chime, &samples).unwrap();
    std::println!("find: {:?} in {:?}", found, time.elapsed());
    assert_eq!(found.start, 7_000_000);
    let mut played = vec![0; samples.len()];
    super::noise(2, &mut played);
    let time = std::time::Instant::now();
    assert_eq!(compare(&played, &played[2 * 5000..], 2).len(), 1);
    std::println!("compare: {:?}", time.elapsed());
    let mut other = played.clone();
    super::noise(3, &mut other);
    let time = std::time::Instant::now();
    assert_eq!(compare(&played, &other, 2), []);
    std::println!("compare with strangers: {:?}", time.elapsed());
    let time = std::time::Instant::now();
    assert_eq!(
        find_exact(&played[8_000_000..], &played, 2),
        Some(4_000_000)
    );
    std::println!("find_exact: {:?}", time.elapsed());
}

#[test]
fn exact_samples_are_found() {
    let mut samples = vec![0; 10_000];
    super::noise(11, &mut samples);
    assert_eq!(find_exact(&samples[4000..4100], &samples, 2), Some(2000));
    assert_eq!(find_exact(&samples[4001..4100], &samples, 2), None);
    assert_eq!(find_exact(&samples[4001..4100], &samples, 1), Some(4001));
    assert_eq!(find_exact(&samples, &samples, 2), Some(0));
    assert_eq!(find_exact(&samples, &samples[1..], 1), None);
    // Against the plain way, on samples that nearly repeat.
    let mut random = Random::new(12);
    for _ in 0..2000 {
        let mut few =
            |count: u32| -> Vec<i16> { (0..count).map(|_| (random.next() >> 31) as i16).collect() };
        let (needle, haystack) = (few(5), few(40));
        for channels in 1..4 {
            let plain = (0..=35)
                .step_by(channels)
                .find(|&i| haystack[i..i + 5] == needle[..]);
            assert_eq!(
                find_exact(&needle, &haystack, channels),
                plain.map(|i| i / channels)
            );
        }
    }
}

#[test]
fn gaps_and_repeats_are_told() {
    for channels in [1, 2, 6] {
        let mut expected = vec![0; 20_000 * channels];
        super::noise(21, &mut expected);
        let part = |from: usize, to: usize| &expected[from * channels..to * channels];
        let silence = vec![0; 480 * channels];
        // Silence first, a loss, a stall, a repeat, damage, and an early end.
        let damage = vec![1; 3 * channels];
        let found = [
            &silence[..],
            part(0, 1000),
            part(1480, 5003),
            &silence,
            part(5003, 9000),
            part(8520, 12_000),
            &damage,
            part(12_003, 19_990),
            &silence[..5 * channels],
        ];
        let pieces = compare(&expected, &found.concat(), channels);
        let piece = |expected, found, frames| Piece {
            expected,
            found,
            frames,
        };
        let wanted = [
            piece(0, 480, 1000),
            piece(1480, 1480, 3523),
            piece(5003, 5483, 3997),
            piece(8520, 9480, 3480),
            piece(12_003, 12_963, 7987),
        ];
        assert_eq!(pieces, wanted);
        let gaps: Vec<_> = pieces.windows(2).map(|p| p[0].gap(&p[1])).collect();
        assert_eq!(gaps, [(480, 0), (0, 480), (-480, 0), (3, 3)]);
        assert_eq!(
            compare(&expected, &expected, channels),
            [piece(0, 0, 20_000)]
        );
        // Any seven frames are found, wherever they are from.
        for from in 100..110 {
            let found = [&silence[..], part(from, from + 7), &silence].concat();
            assert_eq!(compare(&expected, &found, channels), [piece(from, 480, 7)]);
        }
    }
    // Samples that repeat: slow or wrong would be a trap, "the first" is fine.
    let same = vec![5; 50_000];
    assert_eq!(
        compare(&same, &same, 1),
        [Piece {
            expected: 0,
            found: 0,
            frames: 50_000
        }]
    );
    let wave: Vec<i16> = (0..50_000).map(|i| (i % 10) as i16).collect();
    assert_eq!(compare(&wave, &wave[20..], 1)[0].frames, 49_980);
}

#[test]
fn nonsense_is_survived() {
    let odd = [
        0.0,
        1.0,
        f32::NAN,
        f32::INFINITY,
        f32::MAX,
        f32::MIN_POSITIVE,
    ];
    let numbers = [
        0.0,
        -5.0,
        1000.0,
        24_000.0,
        30_000.0,
        1e300,
        f64::NAN,
        f64::INFINITY,
    ];
    let mut inputs = vec![vec![], vec![0.0; 100], vec![1.0; 3], vec![f32::MAX; 50]];
    inputs.extend(odd.iter().map(|&x| vec![x]));
    inputs.extend(odd.iter().map(|&x| {
        let mut v = noise(1, 100);
        v[50] = x;
        v
    }));
    for samples in &inputs {
        let broken = samples.iter().any(|x| !x.is_finite());
        assert_eq!(
            (rms(samples).is_infinite(), peak(samples).is_infinite()),
            (broken, broken)
        );
        for rate in [0, 1, RATE, u32::MAX] {
            let (frequency, found) = find_tone(rate, samples);
            assert!(frequency.is_finite() && found.level.is_finite() && !found.snr().is_nan());
            let strongest = spectrum(rate, samples);
            assert!(strongest.hertz.is_finite() && strongest.level.is_finite());
            // The largest floats overflow it too.
            assert!(!strongest.rest.is_nan() && (strongest.rest.is_infinite() || !broken));
            let spectrum = Spectrum::of(rate, samples);
            assert_eq!(spectrum.peak().level == f64::INFINITY, broken);
            for x in numbers {
                let fit = fit(rate, samples, x);
                assert_eq!(fit.noise.is_infinite(), broken);
                assert!(fit.level.is_finite() && fit.phase.is_finite() && !fit.noise.is_nan());
                assert!(
                    !spectrum.level_near(x).is_nan() && !spectrum.outside(&[(x, x)]).level.is_nan()
                );
            }
        }
        for haystack in &inputs {
            if let Some(found) = locate(samples, haystack) {
                assert!(found.score > 0.0 && found.score < 1.0 + 1e-9 && found.gain > 0.0);
            }
        }
    }
    for x in numbers {
        let mut out = [9.0; 3];
        tones(
            RATE,
            &[Tone {
                frequency: x,
                level: 1.0,
                phase: x,
            }],
            u64::MAX - 1,
            &mut out,
        );
        assert!(out.iter().all(|x| x.abs() <= 1.0));
        tones(0, &[Tone::new(5.0, x)], 0, &mut out);
        assert_eq!(out, [0.0; 3]);
        let _ = (db(x), from_db(x));
    }
    assert_eq!(
        fit(RATE, &[0.5; 9], 0.0),
        Fit {
            level: 0.0,
            phase: 0.0,
            offset: 0.5,
            noise: 0.0
        }
    );
    assert_eq!(fit(RATE, &[0.0; 9], 5e3).snr(), f64::NEG_INFINITY);
    for channels in 0..3 {
        assert_eq!(find_exact(&[], &[1, 2], channels), None);
        assert_eq!(find_exact(&[1, 2], &[], channels), None);
        assert_eq!(compare(&[], &[1, 2, 3, 4, 5, 6, 7, 8], channels), []);
        assert_eq!(compare(&[1, 2, 3, 4, 5, 6, 7, 8], &[], channels), []);
        assert_eq!(compare(&[1, 2, 3], &[1, 2, 3], channels), []);
    }
}
