//! An ordinary game heard: Meteors (`audio/tests/apps/meteors.cpp`), on
//! XAudio2 and XInput, started from the desktop.
//! Piece 21 owns this file.
//!
//! The harness makes the game's sound files. In `played` it holds the
//! controller, and the recording must be the sum of the looped music and of
//! every effect the game said it started, sample by sample ([`heard`]). In
//! `volume` the music is a tone, whose level must follow the volume keys,
//! the volume panel and Settings' Sound page.

use super::desktop::{LAUNCHER, OPENED, START, TYPED, held_in_turn};
use super::{Do, Log, Opos, Recording, Scenario, host_stall, wav_file};
use std::f64::consts::TAU;

type Checked = Result<Vec<String>, String>;

const RATE: usize = 48_000;
/// XAudio2 mixes so many frames at a time: a sound begins with such a pass.
const PERIOD: usize = 480;

/// What the mixer writes when the card stops.
const STOPPED: &str = "audiodg: stopped after";

const REGISTER: Do = Do::Type(r"reg set HKLM\SOFTWARE\OpOS\Shell\Programs\Meteors Command {meteors}");
const REGISTERED: Do = Do::Wait("OPOS-REG set Command");
const DESKTOP: Do = Do::Type("run opcomp desktop");
const DESKTOP_READY: Do = Do::Wait("opshell: ready");
const NAME: Do = Do::Inject("type:meteors");
const READY: Do = Do::Wait("meteors: ready");

/// The game's course follows the clock, so it is never twice the same. But
/// one meteor in three falls straight at the ship: a ship that stands still
/// is sure to hit one while it fires, and to be hit when it does not.
const PLAY: &[Do] = &[
    REGISTER,
    REGISTERED,
    DESKTOP,
    DESKTOP_READY,
    Do::Rest(1000),
    LAUNCHER,
    OPENED,
    NAME,
    TYPED,
    START,
    READY,
    // The music alone.
    Do::Rest(1000),
    Do::Inject("pad0:plug:xbox360"),
    Do::Wait("meteors: controller 1"),
    // A starts the game and fires as long as it is held.
    Do::Inject("pad0:a:down"),
    Do::Wait("meteors: sound start"),
    Do::Wait("meteors: meteor hit"),
    Do::Inject("pad0:lx:-32768"),
    Do::Rest(600),
    Do::Inject("pad0:lx:24000"),
    Do::Rest(900),
    Do::Inject("pad0:lx:0"),
    Do::Wait("meteors: meteor hit"),
    // Start pauses and goes on.
    Do::Inject("pad0:a:up pad0:start:down"),
    Do::Wait("meteors: paused"),
    Do::Inject("pad0:start:up"),
    Do::Rest(500),
    Do::Inject("pad0:start:down"),
    Do::Wait("meteors: resumed"),
    Do::Inject("pad0:start:up pad0:a:down"),
    Do::Rest(300),
    // So does a controller that goes away.
    Do::Inject("pad0:unplug"),
    Do::Wait("meteors: controller 1 is gone"),
    Do::Wait("meteors: paused"),
    Do::Rest(1000),
    Do::Inject("pad0:plug:xbox360"),
    Do::Wait("meteors: controller 1"),
    Do::Inject("pad0:start:down"),
    Do::Wait("meteors: resumed"),
    Do::Inject("pad0:start:up pad0:a:down pad0:left:down"),
    Do::Rest(400),
    Do::Inject("pad0:left:up"),
    Do::Wait("meteors: meteor hit"),
    Do::Wait("meteors: level 2"),
    Do::Inject("pad0:a:up"),
    Do::Wait("meteors: life lost"),
    // The last effects end in a paused game; then only the music plays.
    // (By the keyboard: were that the last ship, Start would begin a game.)
    Do::Inject("key:p"),
    Do::Wait("meteors: paused"),
    Do::Rest(1500),
    Do::Inject("key:esc"),
    Do::Wait("meteors: game left"),
    Do::Inject("key:esc"),
    Do::Wait("meteors: exit 0"),
    Do::Wait(STOPPED),
];

/// How long each level is held, and that after Settings' slider was moved,
/// which plays the default sound.
const HOLD: Do = Do::Rest(1500);
const HOLD_LONG: Do = Do::Rest(2500);

const TURN: &[Do] = &[
    REGISTER,
    REGISTERED,
    DESKTOP,
    DESKTOP_READY,
    Do::Rest(1000),
    LAUNCHER,
    OPENED,
    NAME,
    TYPED,
    START,
    READY,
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
    // The panel's slider.
    Do::Inject("key:ctrl:down key:meta_l:down key:v key:meta_l:up key:ctrl:up"),
    Do::Wait("opshell: volumes shown"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume 80"),
    Do::Inject("key:pgdn"),
    Do::Wait("opshell: volume 70"),
    HOLD,
    // The panel's Settings button (the last part, so the first one back)
    // opens the Sound page, whose slider has the focus.
    Do::Inject("key:up"),
    Do::Rest(300),
    Do::Inject("key:ret"),
    Do::Wait("settings: ready"),
    Do::Rest(1000),
    Do::Inject("key:pgdn"),
    Do::Wait("settings: volume 60"),
    Do::Inject("key:pgdn"),
    Do::Wait("settings: volume 50"),
    HOLD_LONG,
    // The keys again, from where Settings left it, and the page's slider.
    Do::Inject("key:volumeup"),
    Do::Wait("opshell: volume 52"),
    HOLD,
    Do::Inject("key:end"),
    Do::Wait("settings: volume 100"),
    HOLD_LONG,
];

/// The level at each step: the square of the slider's place.
const LEVELS: &[(&str, f64)] = &[
    ("full volume", 1.0),
    ("90, by the volume keys", 0.81),
    ("70, by the panel's slider", 0.49),
    ("50, by the Sound page's slider", 0.25),
    ("52, by a volume key", 0.2704),
    ("100, by the Sound page's slider", 1.0),
];

/// An effect's name, as the game says it, and its samples.
type Effect = (&'static str, fn() -> Vec<i16>);

const EFFECTS: [Effect; 4] = [("start", start), ("laser", laser), ("boom", boom), ("hit", hit)];

/// A file's name and what makes its contents.
type File = (&'static str, fn() -> Vec<u8>);

/// What the game looks for beside itself.
const FILES: &[File] = &[
    ("music.wav", || wav_file(RATE as u32, 1, &music())),
    ("start.wav", || wav_file(RATE as u32, 1, &start())),
    ("laser.wav", || wav_file(RATE as u32, 1, &laser())),
    ("boom.wav", || wav_file(RATE as u32, 1, &boom())),
    ("hit.wav", || wav_file(RATE as u32, 1, &hit())),
];

/// Without its effects the game must play on.
const TONE_ONLY: &[File] = &[("music.wav", || wav_file(RATE as u32, 1, &tone()))];

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario { programs: &["meteors"], files: FILES, pads: true, seconds: 180, ..Scenario::new("played", Opos::Shell(PLAY), |r, log| blame(heard(r, &said(log)), log)) },
        Scenario { programs: &["meteors"], files: TONE_ONLY, expect: &["meteors: cannot open laser.wav"], ..Scenario::new("volume", Opos::Shell(TURN), |r, _| held_in_turn(r, LEVELS)) },
    ]
}

// ---------------------------------------------------------- the checks ----

/// The effects the game started, in its order.
fn said(log: &Log) -> Vec<&str> {
    log.lines.iter().filter_map(|l| l.split_once("meteors: sound ")).map(|(_, name)| name.trim()).collect()
}

/// The recording is the music, round and round, and the effects `said`, each
/// from the start of a pass on and none before the one said before it.
///
/// The music is taken away first. The first sound left must then be the
/// next effect said; it is taken away too, and so on, until nothing is left.
fn heard(r: &Recording, said: &[&str]) -> Checked {
    if (r.channels, r.rate as usize) != (2, RATE) {
        return Err(format!("the WAV has {} channels at {} Hz", r.channels, r.rate));
    }
    let frames = r.samples.as_chunks::<2>().0;
    let sounds = |f: &[i16; 2]| *f != [0, 0];
    let (Some(first), Some(last)) = (frames.iter().position(sounds), frames.iter().rposition(sounds)) else {
        return Err("nothing was heard at all".into());
    };
    if let Some(n) = frames.iter().position(|[left, right]| left != right) {
        return Err(format!("frame {n} of the WAV is {:?}: the two sides differ", frames[n]));
    }
    let music = music();
    let mut rest: Vec<i32> = frames[first..=last].iter().zip(music.iter().cycle()).map(|(f, &m)| i32::from(f[0]) - i32::from(m)).collect();
    let effects: Vec<(&str, Vec<i16>)> = EFFECTS.iter().map(|(name, samples)| (*name, samples())).collect();

    let mut next = said.iter();
    let mut counts = [0; EFFECTS.len()];
    let mut at = 0;
    while let Some(n) = rest[at..].iter().position(|&s| s != 0) {
        at += n;
        let wrong = |what: String| Err(format!("frame {at} of the music (frame {} of the WAV): {what}", first + at));
        if !at.is_multiple_of(PERIOD) {
            return wrong(format!("the sample is off by {}, and no sound begins there", rest[at]));
        }
        // More than one may begin in a pass. What is left of the pass must
        // then be silence: the others begin later.
        let pass = at..(at + PERIOD).min(rest.len());
        let mut begun = Vec::new();
        // How many samples were wrong at best, and the first of them.
        let mut nearest = (PERIOD, at);
        while let Some(n) = rest[pass.clone()].iter().position(|&s| s != 0) {
            nearest = nearest.min((rest[pass.clone()].iter().filter(|&&s| s != 0).count(), at + n));
            if begun.len() == 4 {
                return wrong(format!("what begins there is not what the game said ({}); at best {} samples were wrong, from frame {} on", begun.join(", "), nearest.0, nearest.1));
            }
            let Some(&name) = next.next() else {
                return wrong(if begun.is_empty() { "a sound the game did not say".into() } else { format!("what begins there is not the last the game said ({})", begun.join(", ")) });
            };
            let Some(k) = effects.iter().position(|e| e.0 == name) else { return Err(format!("the game has no sound {name:?}")) };
            rest[at..].iter_mut().zip(&effects[k].1).for_each(|(r, &s)| *r -= i32::from(s));
            counts[k] += 1;
            begun.push(name);
        }
        at = pass.end;
    }
    if let Some(name) = next.next() {
        return Err(format!("the last {} of the {} sounds the game said were not heard, from a {name} on", next.len() + 1, said.len()));
    }
    if let Some(k) = counts.iter().position(|&n| n == 0) {
        return Err(format!("the game never played {}", EFFECTS[k].0));
    }
    let each: Vec<String> = EFFECTS.iter().zip(counts).map(|(e, n)| format!("{n} {}", e.0)).collect();
    Ok(vec![format!("{} frames are the exact sum of the music and {} effects ({})", rest.len(), said.len(), each.join(", "))])
}

/// Goes by what the mixer counted, as the mixer's own scenarios do: what it
/// missed itself is a failure even if every sample is right, and interrupts
/// that came late excuse what is wrong.
fn blame(found: Checked, log: &Log) -> Checked {
    let (Some(host), Some(own)) = (missed(log, "host="), missed(log, "own=")) else {
        return Err("audiodg.exe did not say which periods were missed".into());
    };
    let heard = match found {
        Ok(report) if own == 0 => return Ok(report),
        Ok(_) => "all the samples are right all the same".into(),
        Err(e) => e,
    };
    if host > 0 {
        return Err(host_stall(&format!("{host} interrupts came late, and the mixer for {own} periods; {heard}")));
    }
    // "period=7 to=9 stream=2 starved=960": a stream whose program was late.
    let faults: Vec<&str> = log.lines.iter().filter_map(|l| l.split_once("audiodg: fault ")).map(|(_, f)| f.trim()).take(10).collect();
    let faults = if faults.is_empty() { String::new() } else { format!(" (the mixer's faults: {})", faults.join("; ")) };
    Err(if own > 0 { format!("OpOS itself was late for {own} periods: {heard}{faults}") } else { format!("no period was missed, and yet: {heard}{faults}") })
}

/// The sum of the numbers behind `key` wherever the mixer stopped.
fn missed(log: &Log, key: &str) -> Option<u64> {
    let stops = log.lines.iter().filter_map(|l| l.split_once(STOPPED)).map(|(_, rest)| rest);
    let counts: Vec<u64> = stops.map(|s| s.split([' ', ',']).find_map(|w| w.trim().strip_prefix(key)?.parse().ok())).collect::<Option<_>>()?;
    if counts.is_empty() { None } else { Some(counts.iter().sum()) }
}

// ---------------------------------------------------------- the sounds ----

/// The loudest sample of the music and of an effect: with all eight of the
/// game's voices at once the sum stays within 16 bits.
const MUSIC_PEAK: f64 = 5_000.0;
const EFFECT_PEAK: f64 = 3_300.0;

/// `seconds` of `wave`, which is given the time and stays within -1 and 1.
/// Every sample is odd, so none is silence, and the first is above zero.
fn samples(seconds: f64, peak: f64, mut wave: impl FnMut(f64) -> f64) -> Vec<i16> {
    let mut all: Vec<i16> = (0..(seconds * RATE as f64) as usize).map(|i| (wave(i as f64 / RATE as f64) * (peak - 1.0)) as i16 | 1).collect();
    all[0] = 1;
    all
}

/// How loud a note is `t` seconds after it began, if it lasts `length`: up
/// at once, then fading, and silent at its end.
fn fade(t: f64, length: f64) -> f64 {
    (t / 0.004).min(1.0) * (1.0 - t / length).max(0.0)
}

/// A mellow tone: `turns` periods after its beginning.
fn voice(turns: f64) -> f64 {
    let x = TAU * turns;
    0.7 * x.sin() + 0.2 * (3.0 * x).sin() + 0.1 * (5.0 * x).sin()
}

/// The frequency of the note `n` half tones above A at 440 Hz.
fn note(n: i32) -> f64 {
    440.0 * 2f64.powf(f64::from(n) / 12.0)
}

/// Four bars of eight quavers over a bass, in A minor: 6.4 seconds.
fn music() -> Vec<i16> {
    const MELODY: [i32; 32] = [0, 3, 7, 12, 10, 7, 3, 7, -4, 0, 3, 8, 7, 3, 0, 3, -2, 2, 5, 10, 8, 5, 2, 5, -5, -1, 2, 7, 8, 7, 2, -1];
    const BASS: [i32; 4] = [-24, -28, -26, -29];
    const QUAVER: f64 = 0.2;
    samples(QUAVER * MELODY.len() as f64, MUSIC_PEAK, |t| {
        let quaver = ((t / QUAVER) as usize).min(MELODY.len() - 1);
        let (since, beat) = (t - quaver as f64 * QUAVER, t % (2.0 * QUAVER));
        0.55 * voice(note(MELODY[quaver]) * since) * fade(since, QUAVER) + 0.45 * voice(note(BASS[quaver / 8]) * beat) * fade(beat, 2.0 * QUAVER)
    })
}

/// Four notes upwards.
fn start() -> Vec<i16> {
    const NOTES: [i32; 4] = [3, 7, 10, 15];
    const LENGTH: f64 = 0.12;
    samples(LENGTH * NOTES.len() as f64, EFFECT_PEAK, |t| {
        let n = ((t / LENGTH) as usize).min(NOTES.len() - 1);
        let since = t - n as f64 * LENGTH;
        voice(note(NOTES[n]) * since) * fade(since, LENGTH)
    })
}

/// A sweep from 2,200 Hz down to 300.
fn laser() -> Vec<i16> {
    const LENGTH: f64 = 0.16;
    samples(LENGTH, EFFECT_PEAK, |t| voice(2_200.0 * t - 1_900.0 * t * t / (2.0 * LENGTH)) * fade(t, LENGTH))
}

/// Noise between -1 and 1, the darker the smaller `bright` is.
fn rumble(mut seed: u32, bright: f64) -> impl FnMut() -> f64 {
    let mut level = 0.0;
    move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        level += bright * (f64::from(seed >> 16) / 32_768.0 - 1.0 - level);
        level
    }
}

/// A meteor breaks: a short roar.
fn boom() -> Vec<i16> {
    let mut noise = rumble(1, 0.25);
    samples(0.45, EFFECT_PEAK, |t| noise() * fade(t, 0.45).powi(2))
}

/// The ship breaks: a longer, darker one over a falling tone.
fn hit() -> Vec<i16> {
    let mut noise = rumble(2, 0.1);
    samples(0.8, EFFECT_PEAK, |t| (0.5 * noise() + 0.5 * voice(220.0 * t - 100.0 * t * t)) * fade(t, 0.8))
}

/// 440 Hz, whose periods join up when it is played again.
fn tone() -> Vec<i16> {
    samples(1.0, 8_192.0, |t| (TAU * 440.0 * t).sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long the played recordings last.
    const LONG: usize = 12 * RATE;
    /// Effects by the pass in which they begin; some overlap, two begin
    /// together.
    const GAME: &[(usize, &str)] = &[(100, "start"), (110, "laser"), (125, "laser"), (125, "boom"), (140, "laser"), (150, "boom"), (700, "hit"), (720, "start")];

    /// What the card plays of `game`, between silences.
    fn recording(game: &[(usize, &str)]) -> Recording {
        let mut sum: Vec<i32> = music().iter().cycle().take(LONG).map(|&s| i32::from(s)).collect();
        for (pass, name) in game {
            let effect = EFFECTS.iter().find(|e| e.0 == *name).unwrap().1();
            sum[pass * PERIOD..].iter_mut().zip(effect).for_each(|(to, s)| *to += i32::from(s));
        }
        let sound = sum.iter().flat_map(|&s| [i16::try_from(s).unwrap(); 2]);
        let samples = [0; 2_000].into_iter().chain(sound).chain([0; 2_000]).collect();
        Recording { channels: 2, rate: RATE as u32, samples }
    }

    fn names(game: &[(usize, &'static str)]) -> Vec<&'static str> {
        game.iter().map(|g| g.1).collect()
    }

    fn without(n: usize) -> Vec<(usize, &'static str)> {
        let mut game = GAME.to_vec();
        game.remove(n);
        game
    }

    #[test]
    fn a_game_is_the_sum_of_its_sounds() {
        let report = heard(&recording(GAME), &names(GAME)).unwrap().remove(0);
        assert_eq!(report, format!("{LONG} frames are the exact sum of the music and 8 effects (2 start, 3 laser, 2 boom, 1 hit)"));
        // Three sounds in one pass.
        let mut together = GAME.to_vec();
        together.insert(3, (125, "laser"));
        assert!(heard(&recording(&together), &names(&together)).is_ok());
    }

    #[test]
    fn a_missing_sound_is_found_out() {
        // In the middle, and at the end.
        let e = heard(&recording(&without(1)), &names(GAME)).unwrap_err();
        assert!(e.starts_with(&format!("frame {} of the music", 125 * PERIOD)) && e.contains("not what the game said"), "{e}");
        let e = heard(&recording(&without(7)), &names(GAME)).unwrap_err();
        assert!(e.starts_with("the last 1 of the 8 sounds") && e.contains("a start"), "{e}");
    }

    #[test]
    fn a_sound_too_many_is_found_out() {
        let e = heard(&recording(GAME), &names(&without(7))).unwrap_err();
        assert!(e.starts_with(&format!("frame {} of the music", 720 * PERIOD)) && e.contains("did not say"), "{e}");
        assert!(heard(&recording(GAME), &names(&without(1))).is_err());
        assert!(heard(&recording(GAME), &["start", "bell"]).unwrap_err().contains("no sound \"bell\""));
    }

    #[test]
    fn one_wrong_sample_is_found_out() {
        // In the midst of an effect, under the music alone, at the start of
        // a pass.
        for frame in [111 * PERIOD + 77, 500 * PERIOD + 1, 500 * PERIOD] {
            let mut r = recording(GAME);
            r.samples[2_000 + 2 * frame] += 1;
            assert!(heard(&r, &names(GAME)).unwrap_err().contains("sides differ"));
            r.samples[2_001 + 2 * frame] += 1;
            let e = heard(&r, &names(GAME)).unwrap_err();
            assert!(e.starts_with(&format!("frame {frame} of the music (frame {} of the WAV)", 1_000 + frame)), "{e}");
        }
        // In the pass in which an effect begins.
        let mut r = recording(GAME);
        let frame = 110 * PERIOD + 77;
        r.samples[2_000 + 2 * frame..][..2].iter_mut().for_each(|s| *s += 1);
        assert!(heard(&r, &names(GAME)).unwrap_err().ends_with(&format!("at best 1 samples were wrong, from frame {frame} on")));
    }

    #[test]
    fn a_gap_is_found_out() {
        let mut r = recording(GAME);
        let at = 2_000 + 2 * 300 * PERIOD;
        r.samples.splice(at..at, [0; 2 * PERIOD]);
        assert!(heard(&r, &names(GAME)).unwrap_err().starts_with(&format!("frame {} of the music", 300 * PERIOD)));
        assert!(heard(&Recording { channels: 2, rate: RATE as u32, samples: vec![0; 100] }, &[]).unwrap_err().starts_with("nothing was heard"));
        // A sound that is part of the test never came.
        assert!(heard(&recording(&without(6)), &names(&without(6))).unwrap_err().ends_with("never played hit"));
    }

    #[test]
    fn the_sounds_cannot_clip() {
        let peak = |s: Vec<i16>| s.iter().map(|s| i32::from(s.unsigned_abs())).max().unwrap();
        let loudest = EFFECTS.iter().map(|e| peak(e.1())).max().unwrap();
        assert!(peak(music()) + 8 * loudest <= i32::from(i16::MAX), "{} and {loudest}", peak(music()));
        assert!(loudest > 1_500 && peak(music()) > 2_500);
        // The music goes round, and the tone has whole periods.
        assert_eq!((music().len(), tone().len()), (307_200, RATE));
        assert!(EFFECTS.iter().all(|e| e.1()[0] == 1 && e.1().iter().all(|&s| s != 0)));
    }

    #[test]
    fn the_game_says_what_it_plays() {
        let log = log(&["meteors: sound start", "meteors: meteor hit, score 20", "1.5 meteors: sound boom\r"]);
        assert_eq!(said(&log), ["start", "boom"]);
    }

    fn log(lines: &[&str]) -> Log {
        Log { lines: lines.iter().map(|l| l.to_string()).collect() }
    }

    #[test]
    fn only_the_host_is_excused() {
        let after = |host: u32, own: u32| log(&["audiodg: fault period=70 to=71 stream=2 starved=960", &format!("{STOPPED} 1300 passes, missed host={host} own={own}")]);
        let (good, bad) = (|| Ok(vec!["exact".to_string()]), || Err("frame 7".to_string()));
        assert_eq!(blame(good(), &after(0, 0)), good());
        assert_eq!(blame(good(), &after(3, 0)), good());
        assert!(blame(bad(), &after(3, 0)).unwrap_err().starts_with(&host_stall("3 interrupts")));
        assert!(blame(bad(), &after(3, 1)).unwrap_err().starts_with(&host_stall("3 interrupts")));
        assert!(blame(good(), &after(0, 2)).unwrap_err().starts_with("OpOS itself was late for 2"));
        let e = blame(bad(), &after(0, 0)).unwrap_err();
        assert!(e.starts_with("no period was missed, and yet: frame 7") && e.contains("to=71 stream=2 starved=960"), "{e}");
        assert!(blame(good(), &log(&[])).is_err());
    }

    #[test]
    fn a_volume_that_does_not_follow_is_found_out() {
        let turned = |levels: &[f64]| {
            let tone = tone();
            let part = |&level: &f64| tone.iter().cycle().take(2 * RATE).flat_map(move |&s| [(f64::from(s) * level) as i16; 2]).collect::<Vec<_>>();
            Recording { channels: 2, rate: RATE as u32, samples: levels.iter().flat_map(part).collect() }
        };
        let mut levels: Vec<f64> = LEVELS.iter().map(|l| l.1).collect();
        assert_eq!(held_in_turn(&turned(&levels), LEVELS).unwrap().len(), LEVELS.len());
        // Settings' slider did nothing.
        levels[3] = levels[2];
        assert!(held_in_turn(&turned(&levels), LEVELS).unwrap_err().contains("50, by the Sound page's slider"));
    }
}
