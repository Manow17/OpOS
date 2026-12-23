//! WASAPI heard: a program's samples in the recording bit for bit, and given
//! back by a loopback client; every volume; a loop that renders a minute.
//! Piece 14 owns this file.
//!
//! `audio/tests/sound/wasapiplay.c` plays, with a mode for each scenario;
//! `wasapidevs.c` hears of another output being chosen, `wasapiother.c` of
//! another process's session, `wasapilost.c` ends the mixer until its
//! streams are lost.
//! Its samples are [`noise`], made here a second time. A sample that is not
//! right is the host's fault only if the mixer, which counts the periods
//! that were missed and says whose fault each was when the card stops, says
//! so ([`blame`]).

use super::{Check, Do, Log, Opos, Recording, Scenario, host_stall};

type Checked = Result<Vec<String>, String>;

const RATE: usize = 48_000;

/// What the mixer writes when the card stops, ten seconds after the last
/// sound.
const STOPPED: &str = "audiodg: stopped after";

pub fn scenarios() -> Vec<Scenario> {
    vec![
        played("exact", &[Do::Run("{wasapiplay} exact"), Do::Wait(STOPPED)], |r, log| {
            blame(log, noises(r, &[(noise(11, 3 * RATE, !0), "16-bit on events"), (noise(12, 2 * RATE, !0), "float polled")]))
        }),
        played("loopback", &[Do::Run("{wasapiplay} loopback"), Do::Wait(STOPPED)], |r, log| blame(log, loopback(r, log))),
        played("shared3", &[Do::Run("{wasapiplay} shared3"), Do::Wait(STOPPED)], |r, log| {
            blame(log, noises(r, &[(noise(15, 2 * RATE, !0), "IAudioClient3")]))
        }),
        played("halfrate", &[Do::Run("{wasapiplay} halfrate"), Do::Wait(STOPPED)], |r, log| blame(log, half_rate(r))),
        played("volumes", &[Do::Run("{wasapiplay} volumes"), Do::Wait(STOPPED)], |r, log| blame(log, volumes(r))),
        Scenario {
            programs: &["wasapidevs"],
            expect: &["wasapidevs: done"],
            ..Scenario::new("outputs", Opos::Shell(&[Do::Run("{wasapidevs}")]), |_, _| Ok(vec!["another output chosen, and chosen back, and told of".into()]))
        },
        Scenario {
            programs: &["wasapiother"],
            expect: &["wasapiother: done"],
            ..Scenario::new("other", Opos::Shell(&[Do::Run("{wasapiother}")]), |_, _| Ok(vec!["another process's session announced, active and expired, as on Windows".into()]))
        },
        Scenario {
            programs: &["wasapilost"],
            expect: &["wasapilost: done"],
            ..Scenario::new("lost", Opos::Shell(&[Do::Run("{wasapilost}")]), |_, _| Ok(vec!["the mixer ended until its streams were lost, and told of; a new one plays".into()]))
        },
        Scenario {
            seconds: 180,
            ..played("minute", &[Do::Run("{wasapiplay} minute"), Do::Wait(STOPPED)], |r, log| blame(log, noises(r, &[(noise(14, 60 * RATE, !0), "a minute")])))
        },
    ]
}

fn played(name: &'static str, steps: &'static [Do], check: Check) -> Scenario {
    Scenario { programs: &["wasapiplay"], expect: &["wasapiplay: done"], ..Scenario::new(name, Opos::Shell(steps), check) }
}

/// Every noise is in the recording in one piece, in this order, with
/// silence around them.
fn noises(r: &Recording, wanted: &[(Vec<i16>, &str)]) -> Checked {
    let mut report = Vec::new();
    let mut end = 0;
    for (want, what) in wanted {
        let at = 2 * find(r, want).map_err(|e| format!("{what}: {e}"))?;
        silent(r, end, at.max(end))?;
        end = at + want.len();
        report.push(format!("{what}: {} frames exact, from frame {} of the WAV", want.len() / 2, at / 2));
    }
    silent(r, end, r.samples.len())?;
    Ok(report)
}

fn loopback(r: &Recording, log: &Log) -> Checked {
    let mut report = noises(r, &[(noise(13, 2 * RATE, !0), "played")])?;
    let line = log.after("wasapiplay: loopback ").ok_or("the program said nothing of its loopback client")?;
    let of = |key: &str| line.split(' ').find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse::<usize>().ok()).ok_or(format!("no {key}= in {line:?}"));
    let (exact, after) = (of("exact")?, of("sounding_after")?);
    if exact != 2 * RATE || after != 0 {
        return Err(format!("the loopback client was given something else: {line}"));
    }
    report.push(format!("a loopback client was given all {exact} frames back"));
    Ok(report)
}

/// Left: 1/4 of the stream's volume, right: 1/2 of the channel's; both: 1/2
/// of the session's and 1/4 of the PC's (its slider at a half).
fn volumes(r: &Recording) -> Checked {
    let mut want = noise(16, 2 * RATE, !31);
    for frame in want.chunks_exact_mut(2) {
        frame[0] /= 32;
        frame[1] /= 16;
    }
    noises(r, &[(want, "scaled by 1/32 and 1/16")])
}

/// Samples played at half their rate: each frame of the noise, and one
/// between it and the next that the resampler made.
fn half_rate(r: &Recording) -> Checked {
    /// Frames of the WAV around the noise that the resampler's filter fills.
    const RINGING: usize = 80;
    let want = noise(17, RATE, !0);
    let every_second = |first: usize| {
        let samples = r.samples.chunks_exact(2).skip(first).step_by(2).flatten().copied().collect();
        find(&Recording { channels: 2, rate: r.rate, samples }, &want).map(|at| 2 * at + first)
    };
    let at = every_second(0).or_else(|even| every_second(1).map_err(|odd| format!("{even}; or, one frame on: {odd}")))?;
    let end = at + 2 * (want.len() / 2);
    silent(r, 0, 2 * at.saturating_sub(RINGING))?;
    silent(r, (2 * (end + RINGING)).min(r.samples.len()), r.samples.len())?;
    // Neither silence nor the frame before once more.
    let frames = r.samples[2 * at..2 * end].chunks_exact(4);
    let made = frames.filter(|f| f[2..] != [0, 0] && f[2..] != f[..2]).count();
    if made < RATE * 99 / 100 {
        return Err(format!("only {made} of the {RATE} frames between the noise's are new"));
    }
    Ok(vec![format!("at half the rate: {RATE} frames exact, {made} made between them, from frame {at} of the WAV")])
}

/// Where `want` begins, by its first frames; an error says how far it was
/// right.
fn find(r: &Recording, want: &[i16]) -> Result<usize, String> {
    let at = r.find_exact(&want[..want.len().min(64)]).ok_or(format!("nothing of its {} frames is in the WAV", want.len() / 2))?;
    let same = r.samples[2 * at..].iter().zip(want).take_while(|(a, b)| a == b).count();
    if same < want.len() {
        return Err(format!("frame {} of {} is wrong (frame {} of the WAV)", same / 2, want.len() / 2, at + same / 2));
    }
    Ok(at)
}

/// Samples `from` to `to` are all zero.
fn silent(r: &Recording, from: usize, to: usize) -> Result<(), String> {
    match r.samples[from..to].iter().position(|s| *s != 0) {
        None => Ok(()),
        Some(i) => Err(format!("frame {} of the WAV sounds, where there should be silence", (from + i) / 2)),
    }
}

/// A check's result with the blame put where the mixer's count says it
/// belongs.
fn blame(log: &Log, found: Checked) -> Checked {
    let missed = |key: &str| {
        let words = log.lines.iter().filter_map(|l| l.split_once(STOPPED)).flat_map(|(_, rest)| rest.split([' ', ',']));
        words.filter_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.trim().parse::<u64>().ok()).reduce(|a, b| a + b)
    };
    let (Some(host), Some(own)) = (missed("host"), missed("own")) else { return Err("audiodg.exe did not say which periods were missed".into()) };
    match found {
        _ if own > 0 => Err(format!("OpOS itself was late for {own} periods (the host for {host}): {}", found.err().unwrap_or_else(|| "the samples are right all the same".into()))),
        Err(e) if host > 0 => Err(host_stall(&format!("{host} periods missed; {e}"))),
        r => r,
    }
}

/// The noise of the exact tests, as in `wasapiplay.c` (`opos_audio` has it
/// too once piece 7 is merged), the bits outside `mask` cleared.
fn noise(seed: u64, frames: usize, mask: i16) -> Vec<i16> {
    let mut x = seed;
    let step = |_| {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16 & mask
    };
    (0..2 * frames).map(step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded(samples: Vec<i16>) -> Recording {
        Recording { channels: 2, rate: RATE as u32, samples }
    }

    fn log(line: &str) -> Log {
        Log { lines: vec![line.into()] }
    }

    #[test]
    fn a_noise_is_found_between_silences() {
        let want = noise(1, 500, !0);
        let samples = [vec![0; 20], want.clone(), vec![0; 8]].concat();
        assert!(noises(&recorded(samples.clone()), &[(want.clone(), "it")]).unwrap()[0].contains("500 frames exact, from frame 10 "));
        let mut wrong = samples.clone();
        wrong[20 + 300] ^= 1;
        assert!(noises(&recorded(wrong), &[(want.clone(), "it")]).unwrap_err().contains("frame 150 of 500"));
        let mut loud = samples;
        loud[3] = 1;
        assert!(noises(&recorded(loud), &[(want, "it")]).unwrap_err().contains("frame 1 of the WAV sounds"));
    }

    #[test]
    fn a_noise_is_found_at_half_its_rate() {
        let want = noise(17, RATE, !0);
        let played = |silence: usize, between: fn(i16, i16) -> i16| {
            let mut samples = vec![0i16; 2 * silence];
            for (i, f) in want.chunks_exact(2).enumerate() {
                let next = want.get(2 * i + 2..2 * i + 4).unwrap_or(&[0, 0]);
                samples.extend([f[0], f[1], between(f[0], next[0]), between(f[1], next[1])]);
            }
            samples.extend([0i16; 200]);
            samples
        };
        let mean = |a: i16, b: i16| ((i32::from(a) + i32::from(b)) / 2) as i16;
        for silence in [10, 11] {
            assert!(half_rate(&recorded(played(silence, mean))).unwrap()[0].ends_with(&format!("from frame {silence} of the WAV")));
        }
        assert!(half_rate(&recorded(played(10, |a, _| a))).unwrap_err().contains("only 0 of"));
        assert!(half_rate(&recorded(played(10, |_, _| 0))).unwrap_err().contains("only 0 of"));
        let mut wrong = played(10, mean);
        wrong[2 * (10 + 600)] ^= 1;
        assert!(half_rate(&recorded(wrong)).unwrap_err().contains("frame 300 of 48000"));
        let mut loud = played(10, mean);
        *loud.last_mut().unwrap() = 1;
        assert!(half_rate(&recorded(loud)).unwrap_err().contains("sounds"));
    }

    #[test]
    fn the_mixers_count_says_whose_fault_it_was() {
        let wrong = || Err("a frame is wrong".to_string());
        let clean = log("audiodg: stopped after 300 periods, host=0 own=0");
        let host = log("audiodg: stopped after 300 periods, host=2 own=0");
        let own = log("audiodg: stopped after 300 periods, host=2 own=1");
        assert!(blame(&clean, Ok(Vec::new())).is_ok() && blame(&host, Ok(Vec::new())).is_ok());
        assert_eq!(blame(&clean, wrong()), wrong());
        assert!(blame(&host, wrong()).unwrap_err().starts_with("OPOS-HOST-STALL"));
        assert!(blame(&own, Ok(Vec::new())).unwrap_err().contains("late for 1 periods"));
        assert!(blame(&log("nothing"), Ok(Vec::new())).is_err());
    }
}
