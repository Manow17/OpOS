//! The system sounds heard: each one recognised, none while they are off.
//! Piece 20 owns this file; it also gives the image its sound files.
//!
//! `audio/tests/sound/beeps.c`, started from the launcher, makes the
//! sounds in a known order. The recording is cut at its silences, and what
//! is between two of them is compared with every file by correlation: it
//! must be like one of them and like no other. So a sound too many, one
//! missing and one cut short are all seen.

use super::{Do, Log, Opos, Recording, Scenario, waits};
use std::fs;

/// The sound files (`desktop/sounds/media`), by name.
pub fn files() -> Result<Vec<(String, Vec<u8>)>, String> {
    let dir = crate::root().join("desktop/sounds/media");
    let mut v = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| format!("reading {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("reading {}: {e}", dir.display()))?.path();
        if path.extension().is_some_and(|e| e == "wav") {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            v.push((name, crate::read(&path)?));
        }
    }
    v.sort();
    Ok(v)
}

/// A sound file's name in the initrd (`opos_winabi::sounds::INITRD_PREFIX`):
/// names there have no spaces. The installer puts it into
/// `C:\Windows\Media` under its own.
pub fn initrd_name(file: &str) -> String {
    format!("Media/{}", file.replace(' ', "_"))
}

pub fn scenarios() -> Vec<Scenario> {
    const STEPS: &[Do] = &[
        Do::Type("reg set HKLM\\SOFTWARE\\OpOS\\Shell\\Programs\\Beeps Command {beeps}"),
        Do::Wait("OPOS-REG set"),
        Do::Type("run opcomp desktop"),
        Do::Wait("opshell: ready"),
        Do::Rest(500),
        Do::Inject("key:meta_l"),
        Do::Wait("opshell: launcher open"),
        Do::Inject("type:beeps"),
        Do::Rest(300),
        Do::Inject("key:ret"),
        Do::Wait("beeps: done"),
        Do::Wait("OPOS-RUN opcomp.exe"),
    ];
    vec![Scenario { programs: &["beeps"], ..Scenario::new("heard", Opos::Shell(STEPS), heard) }]
}

/// What `beeps.c` makes with the sounds on: five MessageBeeps, a
/// notification, a message box with an icon and one without.
const ON: [&str; 8] = [BACKGROUND, DING, "Windows Exclamation.wav", STOP, "Windows Balloon.wav", "Windows Notify System Generic.wav", STOP, BACKGROUND];
const BACKGROUND: &str = "Windows Background.wav";
const DING: &str = "Windows Ding.wav";
const STOP: &str = "Windows Critical Stop.wav";

/// Seconds between the last sound before they are off and the one after:
/// as long as the eight silent ones take, at least.
const OFF: f64 = 8.0;

fn heard(r: &Recording, _: &Log) -> Result<Vec<String>, String> {
    if r.is_silent() {
        return Err(waits("the sound card's driver, the kernel's streams, the mixer and the shell's part (pieces 4, 5, 6 and 19): nothing was heard at all"));
    }
    let sounds = sounds()?;
    let found = recognise(r, &sounds)?;
    let names: Vec<&str> = found.iter().map(|f| f.name).collect();
    let want: Vec<&str> = ON.into_iter().chain([DING]).collect();
    if names != want {
        return Err(format!("heard {names:?}, not {want:?}"));
    }
    let start = |i: usize| found[i].at as f64 / f64::from(r.rate);
    let off = start(ON.len()) - start(ON.len() - 1);
    if off < OFF {
        return Err(format!("only {off:.1} s between the sounds before and after they were off"));
    }
    let least = found.iter().map(|f| f.likeness).fold(1.0, f64::min);
    Ok(vec![format!("{} sounds recognised (likeness {least:.4} at least), {off:.1} s of silence while they were off", found.len())])
}

/// A sound file's samples.
struct Sound {
    name: String,
    samples: Vec<f64>,
}

fn sounds() -> Result<Vec<Sound>, String> {
    // (The generator's files: mono, 16 bits, 48 kHz, 44 bytes of header.)
    Ok(files()?.into_iter().map(|(name, f)| Sound { name, samples: f[44..].chunks_exact(2).map(|b| f64::from(i16::from_le_bytes([b[0], b[1]]))).collect() }).collect())
}

/// A sound found in a recording: its file, its first frame and how alike
/// they are (1: the same but for the volume).
#[derive(Debug)]
struct Found<'a> {
    name: &'a str,
    at: usize,
    likeness: f64,
}

/// A silence longer than this ends a sound (ms); none has one so long
/// inside.
const SILENCE_MS: usize = 200;
/// Samples up to this are silence: rounding, not a sound.
const QUIET: f64 = 2.0;
/// How alike a sound and its file must be, and how alike it may be to any
/// other.
const SAME: f64 = 0.95;
const OTHER: f64 = 0.6;

/// Every sound of the recording, in order; an error if something in it is
/// none of `sounds`.
fn recognise<'a>(r: &Recording, sounds: &'a [Sound]) -> Result<Vec<Found<'a>>, String> {
    if r.rate != 48_000 {
        return Err(format!("the recording is at {} Hz, the files at 48000", r.rate));
    }
    // The sounds are mono: every channel has the same.
    if let Some(at) = r.samples.chunks_exact(r.channels).position(|f| f.iter().any(|s| s.abs_diff(f[0]) > 1)) {
        return Err(format!("the channels differ at frame {at}"));
    }
    let mono: Vec<f64> = r.samples.chunks_exact(r.channels).map(|f| f64::from(f[0])).collect();
    let mut found = Vec::new();
    for (from, to) in spans(&mono, r.rate as usize * SILENCE_MS / 1000) {
        let mut like: Vec<Found> = sounds.iter().map(|s| compare(&mono, from, to, s)).collect();
        like.sort_by(|a, b| b.likeness.total_cmp(&a.likeness));
        if like[0].likeness < SAME || like.get(1).is_some_and(|f| f.likeness > OTHER) {
            return Err(format!("what is heard from frame {from} to {to} is no system sound: most like {:?}", &like[..2.min(like.len())]));
        }
        found.push(like.swap_remove(0));
    }
    Ok(found)
}

/// The parts of `x` that are not silent (first frame, frame after the
/// last), those less than `gap` frames apart taken as one.
fn spans(x: &[f64], gap: usize) -> Vec<(usize, usize)> {
    let mut v: Vec<(usize, usize)> = Vec::new();
    for i in x.iter().enumerate().filter(|(_, s)| s.abs() > QUIET).map(|(i, _)| i) {
        match v.last_mut() {
            Some(last) if i - last.1 < gap => last.1 = i + 1,
            _ => v.push((i, i + 1)),
        }
    }
    v
}

/// How alike the part of `x` from `from` to `to` is to the sound, laid
/// where they fit best: its first audible sample is within a few ms of
/// `from`. What either has beyond the other counts against it.
fn compare<'a>(x: &[f64], from: usize, to: usize, sound: &'a Sound) -> Found<'a> {
    const NEAR: usize = 480;
    /// Every how many samples and places the first look takes: a small part
    /// of a period of the sounds' notes (32 samples and more).
    const COARSE: usize = 4;
    let s = &sound.samples;
    let product = |at: usize, step: usize| s.iter().zip(&x[at..]).step_by(step).map(|(a, b)| a * b).sum::<f64>();
    let best = |places: &mut dyn Iterator<Item = usize>, step: usize| places.map(|at| (product(at, step), at)).fold((f64::MIN, from), |m, p| if p.0 > m.0 { p } else { m });
    let first = from.saturating_sub(NEAR);
    let (_, near) = best(&mut (first..=from).step_by(COARSE), COARSE);
    let (most, at) = best(&mut (near.saturating_sub(COARSE).max(first)..=(near + COARSE).min(from)), 1);
    let energy = |v: &[f64]| v.iter().map(|a| a * a).sum::<f64>();
    let scale = (energy(&x[from..to]) * energy(s)).sqrt().max(f64::MIN_POSITIVE);
    Found { name: &sound.name, at, likeness: most / scale }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stereo recording of sounds (by file) at frames, at `volume`.
    fn recording(sounds: &[Sound], parts: &[(&str, usize)], volume: f64) -> Recording {
        let mut mono = vec![0.0; 48_000 / 2];
        for (name, at) in parts {
            let s = &sounds.iter().find(|s| s.name == *name).unwrap().samples;
            mono.resize(mono.len().max(at + s.len() + 24_000), 0.0);
            s.iter().zip(&mut mono[*at..]).for_each(|(a, b)| *b += a * volume);
        }
        Recording { channels: 2, rate: 48_000, samples: mono.iter().flat_map(|v| [v.round() as i16; 2]).collect() }
    }

    /// Each file is recognised, loud or quiet, and told from all others.
    #[test]
    fn every_sound_is_told_apart() {
        let sounds = sounds().unwrap();
        assert_eq!(sounds.len(), 6);
        let parts: Vec<(&str, usize)> = sounds.iter().enumerate().map(|(i, s)| (s.name.as_str(), 1_000 + 62_401 * i)).collect();
        for volume in [1.0, 0.1] {
            let r = recording(&sounds, &parts, volume);
            let found = recognise(&r, &sounds).unwrap();
            assert_eq!(found.iter().map(|f| (f.name, f.at)).collect::<Vec<_>>(), parts, "at volume {volume}");
        }
    }

    #[test]
    fn what_is_not_a_system_sound_is_refused() {
        let sounds = sounds().unwrap();
        // Two at once.
        let r = recording(&sounds, &[(DING, 1_000), (STOP, 1_500)], 1.0);
        assert!(recognise(&r, &sounds).unwrap_err().contains("no system sound"));
        // One cut off at 100 ms.
        let mut r = recording(&sounds, &[(STOP, 0)], 1.0);
        r.samples[2 * 4_800..].fill(0);
        assert!(recognise(&r, &sounds).unwrap_err().contains("no system sound"));
        // On one side only.
        let mut r = recording(&sounds, &[(DING, 0)], 1.0);
        r.samples.iter_mut().skip(1).step_by(2).for_each(|s| *s = 0);
        assert!(recognise(&r, &sounds).unwrap_err().contains("the channels differ"));
    }

    /// The whole check on a made-up recording: as it should be, with a
    /// sound while they are off, with one missing, and silent.
    #[test]
    fn the_scenarios_check() {
        let all = sounds().unwrap();
        let log = Log { lines: Vec::new() };
        let mut parts: Vec<(&str, usize)> = ON.iter().enumerate().map(|(i, n)| (*n, 62_400 * i)).collect();
        parts.push((DING, 62_400 * 16));
        assert!(heard(&recording(&all, &parts, 0.5), &log).is_ok());
        let mut more = parts.clone();
        more.insert(8, (STOP, 62_400 * 10));
        assert!(heard(&recording(&all, &more, 0.5), &log).unwrap_err().starts_with("heard "));
        let mut fewer = parts.clone();
        fewer.remove(5);
        assert!(heard(&recording(&all, &fewer, 0.5), &log).unwrap_err().starts_with("heard "));
        assert!(heard(&recording(&all, &[], 1.0), &log).unwrap_err().contains("OPOS-WAITS"));
    }

    #[test]
    fn the_initrds_names_have_no_spaces() {
        assert_eq!(initrd_name("Windows Critical Stop.wav"), "Media/Windows_Critical_Stop.wav");
    }
}
