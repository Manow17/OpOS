//! The ordinary programs that play (`audio/tests/apps`), one after the
//! other: Listen on WASAPI, Jukebox on waveOut, Mixdesk on DirectSound, and
//! `xa2play.cpp` on XAudio2, on both controllers. What is at the device's
//! own rate must be in the recording bit for bit; a tone at 44.1 kHz must
//! come out with its frequency and level, and no more noise than its
//! resampler is known to make ([`Tone`]).
//! Piece 21 owns this file.

use super::long::{Counted, STOPPED, quiet};
use super::{Card, Do, Log, Opos, Recording, Scenario, host_stall, wav_file, xaudio2};
use opos_audio::measure;
use std::f64::consts::{PI, SQRT_2, TAU};
use std::ops::Range;

type Checked = Result<Vec<String>, String>;

pub fn scenarios() -> Vec<Scenario> {
    let on = |name, card| Scenario {
        card,
        programs: &["listen", "jukebox", "mixdesk", "xa2play"],
        files: FILES,
        expect: &["listen: done", "played 144000 of 144000 samples", "played 132300 of 132300 samples", "mixdesk: exit 0", "xa2play: done"],
        ..Scenario::new(name, Opos::Shell(STEPS), |r, log| blame(log, heard(r)))
    };
    vec![on("ich9", Card::Ich9), on("intel", Card::Intel)]
}

const STEPS: &[Do] = &[
    Do::Run("{listen} {noise1.wav}"),
    Do::Run("{jukebox} {noise2.wav}"),
    Do::Run("{mixdesk} -l 4 {noise3.wav}"),
    Do::Run("{xa2play} 9"),
    Do::Run("{listen} {tone.wav}"),
    Do::Run("{jukebox} {tone.wav}"),
    Do::Run("{mixdesk} -l 4 {tone.wav}"),
    Do::Run("{xa2play} tone"),
    Do::Wait(STOPPED),
];

const FILES: &[(&str, fn() -> Vec<u8>)] = &[
    ("noise1.wav", || wav_file(48_000, 2, quiet(2111, 144_000).as_flattened())),
    ("noise2.wav", || wav_file(48_000, 2, quiet(2112, 144_000).as_flattened())),
    // Shorter than Mixdesk plays: it goes round.
    ("noise3.wav", || wav_file(48_000, 2, quiet(2113, 120_000).as_flattened())),
    ("tone.wav", tone_file),
];

const HERTZ: f64 = 997.0;
/// A quarter of full scale.
const LEVEL: f64 = 8192.0;

/// Three seconds of the tone in both channels, which hold whole turns of it:
/// it goes round without a step. (`xa2play.cpp` makes the same.)
fn tone_file() -> Vec<u8> {
    let samples: Vec<i16> = (0..3 * 44_100).flat_map(|i| [(LEVEL * (TAU * HERTZ * f64::from(i) / 44_100.0).sin()).round() as i16; 2]).collect();
    wav_file(44_100, 2, &samples)
}

/// The eight sounds, in their order, and nothing else.
fn heard(r: &Recording) -> Checked {
    let sounds = sounds(r);
    if sounds.len() != 8 {
        return Err(format!("{} sounds are in the recording, not 8", sounds.len()));
    }
    let (noises, tones) = sounds.split_at(4);
    let mut report = Vec::new();
    let wanted = [
        ("Listen", quiet(2111, 144_000).as_flattened().to_vec(), false),
        ("Jukebox", quiet(2112, 144_000).as_flattened().to_vec(), false),
        ("Mixdesk", quiet(2113, 120_000).as_flattened().to_vec(), true),
        ("XAudio2", xaudio2::graph(31), false),
    ];
    for (sound, (name, want, repeats)) in noises.iter().zip(&wanted) {
        report.push(exact(r, sound, name, want, *repeats)?);
    }
    let wanted = [("Listen", Tone::filtered()), ("Jukebox", Tone::filtered()), ("Mixdesk", Tone::filtered()), ("XAudio2", Tone::interpolated())];
    for (sound, (name, want)) in tones.iter().zip(&wanted) {
        let line = want.check(r, sound).map_err(|e| format!("{name}'s tone: {e}"))?;
        report.push(format!("{name}, 44.1 kHz: {line}"));
    }
    Ok(report)
}

/// The recording's sounds: what lies between silences of a period or more.
/// Between two programs there is always one, inside a sound never.
fn sounds(r: &Recording) -> Vec<Range<usize>> {
    const SILENCE: usize = 480;
    let mut found: Vec<Range<usize>> = Vec::new();
    for i in (0..r.frames()).filter(|&i| r.frame(i) != [0, 0]) {
        match found.last_mut() {
            Some(s) if i < s.end + SILENCE => s.end = i + 1,
            _ => found.push(i..i + 1),
        }
    }
    found
}

/// `sound` is `want` from its first frame to its last; one that `repeats`
/// may go on with its beginning.
fn exact(r: &Recording, sound: &Range<usize>, name: &str, want: &[i16], repeats: bool) -> Result<String, String> {
    let heard = &r.samples[sound.start * r.channels..sound.end * r.channels];
    let same = heard.iter().zip(want.iter().cycle()).take_while(|(a, b)| a == b).count();
    if same < want.len() || same < heard.len() || (heard.len() > want.len() && !repeats) {
        return Err(format!("{name}: {} of the {} frames heard from frame {} are right, {} were played", same / 2, sound.len(), sound.start, want.len() / 2));
    }
    Ok(format!("{name}, 48 kHz: all {} frames exact, from frame {} of the WAV", want.len() / 2, sound.start))
}

/// What a tone may be after its way from 44.1 to 48 kHz. Levels are peaks
/// and noise is an rms, both in steps of a 16-bit sample.
struct Tone {
    level: f64,
    noise: f64,
}

/// The rms of the rounding to 16 bits in the file and again at the card: a
/// step has 1/12 of its square each time. A twentieth more is allowed, as
/// the errors of a tone are not quite evenly spread.
fn rounding() -> f64 {
    1.05 * (2.0f64 / 12.0).sqrt()
}

impl Tone {
    /// Through `opos_audio::Resampler`, which leaves the level as it is and
    /// adds less than -105 dB of it (its own tests).
    fn filtered() -> Tone {
        Tone { level: LEVEL, noise: rounding().hypot(LEVEL / SQRT_2 * 10f64.powf(-105.0 / 20.0)) }
    }

    /// Through XAudio2's resampler (`audio/xaudio/src/resample.rs`): straight
    /// lines between neighbouring frames, as on Windows. Drawn like that a
    /// tone of `r` turns a frame has `sinc(r)^2` of its level, and images of
    /// it at `k - r` and `k + r` turns for every k from 1 on, of `sinc(k - r)^2`
    /// and `sinc(k + r)^2`. All of them fold into what is heard: at 997 Hz
    /// they are 62.4 dB below the tone. (A hundredth more is allowed, as two
    /// of them can fall together.)
    fn interpolated() -> Tone {
        let r = HERTZ / 44_100.0;
        let sinc2 = |x: f64| ((PI * x).sin() / (PI * x)).powi(2);
        let images: f64 = (1..100).map(f64::from).map(|k| sinc2(k - r).powi(2) + sinc2(k + r).powi(2)).sum();
        Tone { level: LEVEL * sinc2(r), noise: rounding().hypot(1.01 * LEVEL * (images / 2.0).sqrt()) }
    }

    /// `sound` is this tone in both channels, without a fault from beginning
    /// to end.
    fn check(&self, r: &Recording, sound: &Range<usize>) -> Result<String, String> {
        /// What a filter's start and end reach into.
        const ENDS: usize = 1024;
        // It has all three seconds, but for the ends: a sine near zero.
        if sound.len() < 3 * 48_000 - 100 {
            return Err(format!("only {} frames of it are heard", sound.len()));
        }
        let mut line = String::new();
        for channel in 0..2 {
            let samples: Vec<f32> = (sound.start + ENDS..sound.end - ENDS).map(|i| f32::from(r.frame(i)[channel])).collect();
            let (hertz, fit) = measure::find_tone(r.rate, &samples);
            let off = 20.0 * (fit.level / self.level).log10();
            let noise = fit.noise.hypot(fit.offset);
            line = format!("{hertz:.4} Hz, {off:+.5} dB from its level, noise {noise:.3} of a step (at most {:.3})", self.noise);
            // Written so that a number that is none fails.
            let right = (hertz - HERTZ).abs() < 0.001 && off.abs() < 0.001 && noise <= self.noise;
            if !right {
                return Err(format!("channel {channel}: {line}"));
            }
        }
        Ok(line)
    }
}

/// A check's result with the blame where the mixer's count puts it.
fn blame(log: &Log, found: Checked) -> Checked {
    let Counted { host, own, .. } = Counted::of(log)?;
    let missed = || format!("{host} periods missed by the host and {own} by OpOS");
    match found {
        Err(e) if host > 0 => Err(host_stall(&format!("{}; {e}", missed()))),
        Ok(_) if own > 0 && host > 0 => Err(host_stall(&missed())),
        Err(e) if own > 0 => Err(format!("{}; {e}", missed())),
        Ok(_) if own > 0 => Err(missed()),
        found => found,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tone at 48 kHz as straight lines give it, or as it should be.
    fn tone(lines: bool) -> Vec<i16> {
        let at = |i: f64| (LEVEL * (TAU * HERTZ * i / 44_100.0).sin()).round();
        let sample = |i: i32| {
            let place = f64::from(i) * 44_100.0 / 48_000.0;
            let (a, b) = (at(place.floor()), at(place.floor() + 1.0));
            let exact = LEVEL * (TAU * HERTZ * f64::from(i) / 48_000.0).sin();
            let drawn = a + (b - a) * place.fract();
            (if lines { drawn } else { exact }).round() as i16
        };
        (0..3 * 48_000).flat_map(|i| [sample(i); 2]).collect()
    }

    fn recording(sounds: &[Vec<i16>]) -> Recording {
        let mut samples = vec![0; 2000];
        for s in sounds {
            samples.extend(s);
            samples.extend([0; 2000]);
        }
        Recording { channels: 2, rate: 48_000, samples }
    }

    fn played() -> Vec<Vec<i16>> {
        let noise = |seed, frames| quiet(seed, frames).as_flattened().to_vec();
        let mut round = noise(2113, 120_000);
        round.extend_from_within(..60_000);
        vec![noise(2111, 144_000), noise(2112, 144_000), round, xaudio2::graph(31), tone(false), tone(false), tone(false), tone(true)]
    }

    fn log(host: u64, own: u64) -> Log {
        let mut lines = vec![format!("{STOPPED} 900 passes, missed host={host} own={own}")];
        for (count, by) in [(host, "host"), (own, "own")] {
            if count > 0 {
                lines.push(format!("audiodg: fault period=9 to=9 count={count} by={by}"));
            }
        }
        Log { lines }
    }

    #[test]
    fn all_eight_are_found() {
        let report = heard(&recording(&played())).unwrap();
        assert_eq!(report.len(), 8);
        assert!(report[2].starts_with("Mixdesk, 48 kHz: all 120000 frames exact"), "{}", report[2]);
    }

    #[test]
    fn a_wrong_sample_and_a_sound_missing_are_seen() {
        let mut sounds = played();
        sounds[1][777] ^= 1;
        assert!(heard(&recording(&sounds)).unwrap_err().starts_with("Jukebox: 388 of"));
        sounds.remove(1);
        assert!(heard(&recording(&sounds)).unwrap_err().contains("7 sounds"));
        assert!(heard(&recording(&[])).unwrap_err().contains("0 sounds"));
    }

    #[test]
    fn a_tone_with_a_fault_is_seen() {
        let check = |samples: Vec<i16>, want: Tone| {
            let r = recording(&[samples]);
            want.check(&r, &sounds(&r)[0])
        };
        check(tone(false), Tone::filtered()).unwrap();
        check(tone(true), Tone::interpolated()).unwrap();
        // Straight lines are too noisy for the filter.
        assert!(check(tone(true), Tone::filtered()).is_err());
        let mut torn = tone(false);
        torn.drain(100_000..100_020);
        assert!(check(torn, Tone::filtered()).is_err());
        let quieter = tone(false).iter().map(|s| (f64::from(*s) * 0.9995).round() as i16).collect();
        assert!(check(quieter, Tone::filtered()).is_err());
    }

    #[test]
    fn the_blame_is_where_the_count_puts_it() {
        let wrong = || Err("wrong".to_string());
        assert!(blame(&log(0, 0), Ok(Vec::new())).is_ok());
        assert!(blame(&log(2, 0), Ok(Vec::new())).is_ok());
        assert_eq!(blame(&log(0, 0), wrong()).unwrap_err(), "wrong");
        assert!(blame(&log(2, 0), wrong()).unwrap_err().contains("HOST-STALL"));
        assert!(!blame(&log(0, 1), Ok(Vec::new())).unwrap_err().contains("HOST-STALL"));
        assert!(blame(&Log { lines: Vec::new() }, Ok(Vec::new())).is_err());
    }
}
