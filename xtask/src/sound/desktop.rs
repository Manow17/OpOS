//! The desktop's volume heard: a tone plays while the volume keys, the
//! volume panel's slider and the program's own slider turn it, and the
//! recording must hold each level in turn. (That the volume outlasts a
//! reboot is part of the install step, `settings /volume`.)
//! Piece 19 owns this file.

use super::{Do, Log, Opos, Recording, Scenario};

/// These five start volplay.exe from the launcher.
pub(super) const LAUNCHER: Do = Do::Inject("key:meta_l");
pub(super) const OPENED: Do = Do::Wait("opshell: launcher open");
const NAME: Do = Do::Inject("type:volplay");
pub(super) const TYPED: Do = Do::Rest(700);
pub(super) const START: Do = Do::Inject("key:ret");
/// How long each level is held.
const HOLD: Do = Do::Rest(1500);

const STEPS: &[Do] = &[
    Do::Type(r"reg set HKLM\SOFTWARE\OpOS\Shell\Programs\VolPlay Command {volplay} 30"),
    Do::Wait("OPOS-REG set Command"),
    Do::Type("run opcomp desktop"),
    Do::Wait("opshell: ready"),
    Do::Rest(1000),
    LAUNCHER,
    OPENED,
    NAME,
    TYPED,
    START,
    Do::Wait("volplay: playing"),
    HOLD,
    // The volume keys.
    Do::Inject("key:volumedown"),
    Do::Wait("opshell: volume 98"),
    Do::Inject("key:volumedown"),
    Do::Wait("opshell: volume 96"),
    Do::Inject("key:volumedown"),
    Do::Wait("opshell: volume 94"),
    Do::Inject("key:volumedown"),
    Do::Wait("opshell: volume 92"),
    Do::Inject("key:volumedown"),
    Do::Wait("opshell: volume 90"),
    HOLD,
    Do::Inject("key:audiomute"),
    Do::Wait("opshell: volume 90 muted"),
    HOLD,
    Do::Inject("key:volumeup"),
    Do::Wait("opshell: volume 92"),
    HOLD,
    // The panel's slider, then the program's (the fifth part from the
    // master's speaker on), by their keys.
    Do::Inject("key:ctrl:down key:meta_l:down key:v key:meta_l:up key:ctrl:up"),
    Do::Wait("opshell: volumes shown"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume 82"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume 72"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume 62"),
    HOLD,
    Do::Inject("key:tab key:tab"),
    Do::Rest(300),
    Do::Inject("key:tab key:tab"),
    Do::Rest(300),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume of volplay"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume of volplay"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume of volplay"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume of volplay"),
    HOLD,
    Do::Inject("key:esc"),
    // The program again: its volume is kept.
    Do::Wait("volplay: done"),
    Do::Rest(1000),
    LAUNCHER,
    OPENED,
    NAME,
    TYPED,
    START,
    Do::Wait("volplay: playing"),
    HOLD,
];

/// The tone's level at each step, of its level at full volume: the square
/// of the slider's place, times the program's own (which is linear).
const LEVELS: &[(&str, f64)] = &[
    ("full volume", 1.0),
    ("90, by the volume keys", 0.81),
    ("muted", 0.0),
    ("92, unmuted", 0.8464),
    ("62, by the panel's slider", 0.3844),
    ("the program at 60", 0.230_64),
    ("the program's end", 0.0),
    ("the program started again", 0.230_64),
];

pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario { programs: &["volplay"], ..Scenario::new("volume", Opos::Shell(STEPS), volumes) }]
}

fn volumes(r: &Recording, log: &Log) -> Result<Vec<String>, String> {
    if !log.lines.iter().any(|l| l.contains("opshell: volume of volplay") && l.trim_end().ends_with(" 60")) {
        return Err("the program's slider did not get to 60".into());
    }
    held_in_turn(r, LEVELS)
}

/// The tone that `r` holds had these levels one after the other, each for a
/// while: what set it, and the part of the full level (the loudest).
pub(super) fn held_in_turn(r: &Recording, levels: &[(&str, f64)]) -> Result<Vec<String>, String> {
    if r.is_silent() {
        return Err("nothing was heard at all".into());
    }
    let held = plateaus(&loudness(r));
    let full = held.iter().map(|p| p.level).fold(0.0, f64::max);
    // The levels in turn; between them others may be held for a moment.
    let mut rest = held.iter();
    let mut lines = Vec::new();
    for (what, want) in levels {
        let found = rest.find(|p| (p.level / full - want).abs() < 0.01).ok_or_else(|| {
            let all: Vec<String> = held.iter().map(|p| format!("{:.3} at {:.1} s", p.level / full, p.at)).collect();
            format!("the tone was never {want:.3} of its full level in turn ({what}); held were {}", all.join(", "))
        })?;
        lines.push(format!("{what}: {:.4} of the full level at {:.1} s, expected {want:.4}", found.level / full, found.at));
    }
    Ok(lines)
}

/// The length of a block whose loudness is taken: 22 periods of the tone.
const BLOCK: f64 = 0.05;

/// The root mean square of each block of the left channel.
fn loudness(r: &Recording) -> Vec<f64> {
    let block = (f64::from(r.rate) * BLOCK) as usize * r.channels;
    let rms = |b: &[i16]| {
        let left = b.iter().step_by(r.channels);
        let n = left.len() as f64;
        (left.map(|&s| f64::from(s).powi(2)).sum::<f64>() / n).sqrt()
    };
    r.samples.chunks_exact(block).map(rms).collect()
}

/// A level held for a while, and when it began (seconds).
#[derive(Debug, PartialEq)]
struct Plateau {
    at: f64,
    level: f64,
}

/// The levels held for at least 0.6 s.
fn plateaus(loudness: &[f64]) -> Vec<Plateau> {
    const LONG: usize = 12;
    let near = |a: f64, b: f64| (a - b).abs() <= 0.005 * a.max(b).max(100.0);
    let mut held = Vec::new();
    let mut at = 0;
    while at < loudness.len() {
        let n = loudness[at..].iter().take_while(|&&l| near(l, loudness[at])).count();
        if n >= LONG {
            held.push(Plateau { at: at as f64 * BLOCK, level: loudness[at..at + n].iter().sum::<f64>() / n as f64 });
        }
        at += n.max(1);
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of 440 Hz at each `(level, seconds)`.
    fn tone(parts: &[(f64, f64)]) -> Recording {
        let mut samples = Vec::new();
        for &(level, seconds) in parts {
            for i in 0..(seconds * 48_000.0) as usize {
                let s = (8192.0 * level * (std::f64::consts::TAU * 440.0 * i as f64 / 48_000.0).sin()) as i16;
                samples.extend([s, s]);
            }
        }
        Recording { channels: 2, rate: 48_000, samples }
    }

    fn log() -> Log {
        Log { lines: vec!["opshell: volume of volplay.exe 60".into()] }
    }

    const PLAYED: [(f64, f64); 9] = [(0.0, 1.0), (1.0, 2.0), (0.9, 0.2), (0.81, 2.0), (0.0, 1.5), (0.8464, 1.5), (0.3844, 1.5), (0.230_64, 1.5), (0.0, 1.0)];

    #[test]
    fn the_levels_are_found_in_turn() {
        let mut played = PLAYED.to_vec();
        played.push((0.230_64, 1.5));
        assert_eq!(volumes(&tone(&played), &log()).unwrap().len(), LEVELS.len());
    }

    #[test]
    fn a_program_that_forgot_its_volume_is_found_out() {
        let mut played = PLAYED.to_vec();
        played.push((0.3844, 1.5));
        assert!(volumes(&tone(&played), &log()).unwrap_err().contains("started again"));
    }

    /// A gap in the program's sound is not its second start: that one comes
    /// after a silence.
    #[test]
    fn one_playing_is_not_two() {
        let mut played = PLAYED.to_vec();
        played.truncate(8);
        // A gap too short to be held, and then the program ends for good.
        played.extend([(0.0, 0.1), (0.230_64, 1.5), (0.0, 1.0), (0.3844, 1.5)]);
        assert!(volumes(&tone(&played), &log()).unwrap_err().contains("started again"));
    }

    #[test]
    fn silence_is_a_failure() {
        assert_eq!(volumes(&tone(&[(0.0, 1.0)]), &log()).unwrap_err(), "nothing was heard at all");
    }

    #[test]
    fn only_long_levels_count() {
        let held = plateaus(&loudness(&tone(&[(1.0, 1.0), (0.5, 0.3), (0.25, 1.0)])));
        assert_eq!(held.iter().map(|p| p.at).collect::<Vec<_>>(), [0.0, 1.3]);
    }
}
