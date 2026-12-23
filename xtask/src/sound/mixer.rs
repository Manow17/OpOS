//! The mixer (`audiodg.exe`) heard: exact streams, sums, glitches, latency.
//! Piece 6 owns this file.
//!
//! `audio/tests/sound/mixplay.c` plays, with a mode for each scenario; it
//! writes its rings by hand, so no audio DLL is between it and the mixer.
//! Its samples are [`noise`], made here a second time and compared with the
//! recording frame by frame.
//!
//! When the sound card stops, ten seconds after the last sound, the mixer
//! writes a line that says how many periods were missed and by whose fault.
//! Every scenario with sound waits for it, and [`blame`] goes by it:
//! periods missed by OpOS fail even if every sample was found, unless the
//! card's interrupts came late as well. Then the host was stalling, and it
//! stalls the mixer after an interrupt as it does before one: the scenario
//! is tried again.

use super::{Check, Do, Log, Opos, Recording, Scenario, host_stall};
use std::collections::HashMap;
use std::ops::Range;
use std::str::FromStr;

type Frame = [i16; 2];
type Checked = Result<Vec<String>, String>;

const RATE: usize = 48_000;
const PERIOD: usize = 480;

/// What the mixer writes when the card stops.
const STOPPED: &str = "audiodg: stopped after";

pub fn scenarios() -> Vec<Scenario> {
    vec![
        played("exact", &[Do::Run("{mixplay} exact"), Do::Wait(STOPPED)], |r, log| blame(sound(&frames(r)?, 1, 3 * RATE), log)),
        played("sum", &[Do::Run("{mixplay} sum"), Do::Wait(STOPPED)], |r, log| blame(sum(&frames(r)?), log)),
        played("harm", &[Do::Run("{mixplay} harm"), Do::Wait(STOPPED)], harm),
        played("hogs", &[Do::Run("{mixplay} hogs"), Do::Wait(STOPPED)], hogs),
        // The program rests between its two sounds; the card stops there
        // and once more at the end.
        played("idle", &[Do::Run("{mixplay} idle"), Do::Wait(STOPPED)], |r, log| blame(idle(&frames(r)?, log), log)),
        played("latency", &[Do::Run("{mixplay} latency"), Do::Wait(STOPPED)], |_, log| blame(latency(log), log)),
        Scenario::new("bench", Opos::Shell(&[Do::Run("audiodg.exe bench")]), bench),
        // The kernel's test of its audio devices, with a mixer of its own;
        // the other kernel tests have no card.
        Scenario::new("card", Opos::KernelTests(&["audio_on_the_hda_card"]), card),
    ]
}

fn played(name: &'static str, steps: &'static [Do], check: Check) -> Scenario {
    Scenario { programs: &["mixplay"], expect: &["mixplay: done"], ..Scenario::new(name, Opos::Shell(steps), check) }
}

// ---------------------------------------------------------- the checks ----

/// Players and mixers were killed while the card ran. The test's mixer
/// checks the frames it takes and gives the card silence: only how long the
/// card ran can be seen here, and the test's sounds alone take six seconds.
fn card(r: &Recording, log: &Log) -> Checked {
    if log.lines.iter().any(|l| l.contains("OPOS-WAITS")) {
        return Err("the kernel's test found no card".into());
    }
    if r.frames() < 6 * RATE {
        return Err(format!("the card ran for {} frames only", r.frames()));
    }
    Ok(vec![format!("players and mixers killed on the card, which ran for {} frames", r.frames())])
}

fn harm(r: &Recording, log: &Log) -> Checked {
    let mut report = blame(sound(&frames(r)?, 3, 4 * RATE), log)?;
    let killed: u64 = figure(log, "mixplay: harm ", "killed_at")?;
    if killed >= 4 * RATE as u64 {
        // Nothing was proved, and only a slow host needs four seconds for it.
        return Err(host_stall("the bad programs were ready only when the stream they should harm had ended"));
    }
    report.push(format!("one bad program killed at frame {killed}, three more until the end"));
    Ok(report)
}

fn hogs(r: &Recording, log: &Log) -> Checked {
    let mut report = blame(sound(&frames(r)?, 4, 5 * RATE), log)?;
    let (high, never_ran): (u32, u32) = (figure(log, "mixplay: hogs ", "high")?, figure(log, "mixplay: hogs ", "never_ran")?);
    if never_ran > 0 {
        return Err(format!("{never_ran} of the {high} hogs at priority 15 never ran in five seconds"));
    }
    report.push(format!("beside {high} hogs at priority 15 and as many at 8"));
    Ok(report)
}

/// Two sounds with sixteen seconds between them. The card plays silence for
/// the first ten and then stops, and while it stands QEMU records nothing:
/// so the recording has ten seconds of silence there.
fn idle(rec: &[Frame], log: &Log) -> Checked {
    let rested: u64 = figure(log, "mixplay: idle ", "rested_ms")?;
    if rested < 15_000 {
        return Err(format!("the program rested for {rested} ms only"));
    }
    let first = find(rec, &noise(5, RATE), 0).map_err(|e| format!("the first sound: {e}"))? + RATE;
    let second = find(rec, &noise(6, RATE), first).map_err(|e| format!("the sound after the rest: {e}"))?;
    silent(rec, 0..first - RATE)?;
    silent(rec, first..second)?;
    silent(rec, second + RATE..rec.len())?;
    let silence = (second - first) as f64 / RATE as f64;
    // More than ten: the card's start, and what its buffer holds.
    if !(9.5..=10.7).contains(&silence) {
        return Err(format!("the card played {silence:.2} s of silence in a rest of {:.2} s, not ten seconds", rested as f64 / 1e3));
    }
    Ok(vec![format!("the card stopped after {silence:.2} s of silence in a rest of {:.2} s", rested as f64 / 1e3)])
}

fn latency(log: &Log) -> Checked {
    const TARGET: f64 = 30.0;
    const LIMIT: f64 = 60.0;
    let of = |key| figure::<f64>(log, "OPOS-METRIC audio_latency ", key);
    let (median, worst, least) = (of("median_ms")?, of("worst_ms")?, of("least_ms")?);
    if least < 0.0 {
        return Err(format!("a period was heard {:.2} ms before it was written", -least));
    }
    if worst > LIMIT {
        return Err(format!("a period was heard {worst:.2} ms after it was written ({LIMIT} at most; the median is {median:.2})"));
    }
    // The figures themselves are in the report as a metric.
    Ok(if median > TARGET { vec![format!("the median of {median:.2} ms is over the target of {TARGET}")] } else { Vec::new() })
}

fn bench(_: &Recording, log: &Log) -> Checked {
    if log.has("OPOS-METRIC audio_mix ") { Ok(Vec::new()) } else { Err("`audiodg.exe bench` printed no audio_mix figure".into()) }
}

/// Goes by what the mixer counted: a check's result with the blame put
/// where it belongs.
fn blame(found: Checked, log: &Log) -> Checked {
    let (host, own): (Vec<u64>, Vec<u64>) = (figures(log, STOPPED, "host"), figures(log, STOPPED, "own"));
    if host.is_empty() || host.len() != own.len() {
        return Err("audiodg.exe did not say which periods were missed".into());
    }
    let (host, own): (u64, u64) = (host.iter().sum(), own.iter().sum());
    if own > 0 {
        let heard = found.err().unwrap_or("all the samples are right all the same".into());
        return Err(match host {
            0 => format!("OpOS itself was late for {own} periods: {heard}"),
            _ => host_stall(&format!("{host} interrupts came late, and the mixer for {own} periods; {heard}")),
        });
    }
    match found {
        Ok(report) => Ok(report),
        Err(e) if host > 0 => Err(host_stall(&format!("{host} interrupts came late; {e}"))),
        Err(e) => {
            // The program's own fault, or that of who should have woken it.
            let starved: u64 = figures::<u64>(log, "mixplay: ", "starved").into_iter().sum();
            let dry = if starved > 0 { format!(" (the program's ring was empty for {starved} frames)") } else { String::new() };
            Err(format!("no period was missed, and yet: {e}{dry}"))
        }
    }
}

/// The numbers behind `key=` on every line with `text`.
fn figures<T: FromStr>(log: &Log, text: &str, key: &str) -> Vec<T> {
    let words = log.lines.iter().filter_map(|l| l.split_once(text)).flat_map(|(_, rest)| rest.split([' ', ',']));
    words.filter_map(|w| w.trim().strip_prefix(key)?.strip_prefix('=')?.parse().ok()).collect()
}

fn figure<T: FromStr>(log: &Log, text: &str, key: &str) -> Result<T, String> {
    figures(log, text, key).into_iter().next().ok_or_else(|| format!("the log has no {key}= after {text:?}"))
}

// --------------------------------------------------------- the samples ----

/// xorshift32, as in `mixplay.c`: its state is never 0, so no frame is
/// silence.
fn noise(seed: u32, count: usize) -> Vec<Frame> {
    let mut x = seed.wrapping_mul(0x9E37_79B9);
    let step = |_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        [x as i16, (x >> 16) as i16]
    };
    (0..count).map(step).collect()
}

fn frames(r: &Recording) -> Result<Vec<Frame>, String> {
    if r.channels != 2 || r.rate as usize != RATE {
        return Err(format!("the WAV has {} channels at {} Hz", r.channels, r.rate));
    }
    Ok(r.samples.chunks_exact(2).map(|f| [f[0], f[1]]).collect())
}

/// The noise of `seed` is in `rec` in one piece, and nothing else is.
fn sound(rec: &[Frame], seed: u32, count: usize) -> Checked {
    let at = find(rec, &noise(seed, count), 0)?;
    silent(rec, 0..at)?;
    silent(rec, at + count..rec.len())?;
    Ok(vec![format!("{count} frames exact, from frame {at} of the WAV")])
}

fn silent(rec: &[Frame], range: Range<usize>) -> Result<(), String> {
    match rec[range.clone()].iter().position(|f| *f != [0, 0]) {
        None => Ok(()),
        Some(i) => Err(format!("frame {} of the WAV sounds, where there should be silence (frames {range:?})", range.start + i)),
    }
}

/// Where `want` begins in `rec`, at `from` or later, all of it in a row; or
/// the first frame that is wrong and what is there instead.
fn find(rec: &[Frame], want: &[Frame], from: usize) -> Result<usize, String> {
    let Some((at, n)) = part(rec, want, from) else { return Err(format!("nothing of its {} frames is in the WAV", want.len())) };
    if n > 0 {
        return Err(format!("frame 0 of {} is wrong: its first {n} frames are not in the WAV", want.len()));
    }
    let same = rec[at..].iter().zip(want).take_while(|(r, w)| r == w).count();
    if same == want.len() {
        return Ok(at);
    }
    let wrong = at + same;
    if wrong == rec.len() {
        return Err(format!("the WAV ends before frame {same} of {}", want.len()));
    }
    let then = match part(rec, want, wrong) {
        Some((to, n)) if to == wrong => format!("frame {n} is there"),
        Some((to, n)) => {
            let what = if rec[wrong..to].iter().all(|f| *f == [0, 0]) { "of silence" } else { "of something else" };
            format!("after {} frames {what} it goes on with frame {n}", to - wrong)
        }
        None => "nothing more of it follows".into(),
    };
    Err(format!("frame {same} of {} is wrong (frame {wrong} of the WAV): {then}", want.len()))
}

/// The first place of `rec`, at `from` or later, that holds a piece of
/// `want`: where, and from which of its frames on.
fn part(rec: &[Frame], want: &[Frame], from: usize) -> Option<(usize, usize)> {
    /// No two places of the noise share so many frames.
    const PIECE: usize = 32;
    // A frame of mono noise is there more than once.
    let mut starts: HashMap<Frame, Vec<usize>> = HashMap::new();
    for (n, piece) in want.windows(PIECE).enumerate() {
        starts.entry(piece[0]).or_default().push(n);
    }
    (from..rec.len()).find_map(|at| {
        let n = starts.get(&rec[at])?.iter().copied().find(|&n| rec[at..].starts_with(&want[n..n + PIECE]))?;
        Some((at, n))
    })
}

// ------------------------------------------------------------- the sum ----

/// Five streams at once. They start on different periods, and from their
/// sum alone it would take a search over every combination to tell which.
/// So each has a marker that is heard alone, in a slot of half a second of
/// its own, before the noise that is summed: found exactly, it gives the
/// stream's first frame, whatever the sum holds, and proves the stream's
/// volume by itself.
const STREAMS: usize = 5;
const SLOT: usize = 24_000;
const MARKER: usize = 4_800;
const TOGETHER: usize = STREAMS * SLOT;
const SUM_FRAMES: usize = TOGETHER + 2 * RATE;

/// Stream 1 is mono; 2 is at half its own volume, 3 at half its session's.
const MONO: usize = 1;
const HALF: [usize; 2] = [2, 3];

/// What stream `k` gives to the sum, in halves of a sample's step: so every
/// number is whole and nothing is rounded before the end.
fn halves(k: usize) -> Vec<[i32; 2]> {
    let gain = if HALF.contains(&k) { 1 } else { 2 };
    let part = |seed: u32, count| {
        let sides = move |f: Frame| if k == MONO { [f[0] | 1; 2] } else { f };
        noise(seed + k as u32, count).into_iter().map(move |f| sides(f).map(|s| i32::from(s) * gain))
    };
    let mut all = vec![[0; 2]; k * SLOT];
    all.extend(part(0x100, MARKER));
    all.resize(TOGETHER, [0; 2]);
    all.extend(part(0x200, SUM_FRAMES - TOGETHER));
    all
}

/// The card's sample: the nearest, of two as near the even one.
fn rounded(halves: i32) -> i16 {
    let below = halves >> 1;
    (below + (halves & below & 1)).clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

fn sum(rec: &[Frame]) -> Checked {
    let streams: Vec<Vec<[i32; 2]>> = (0..STREAMS).map(halves).collect();
    let mut starts = Vec::new();
    for (k, s) in streams.iter().enumerate() {
        let marker: Vec<Frame> = s[k * SLOT..][..MARKER].iter().map(|f| f.map(rounded)).collect();
        let at = find(rec, &marker, 0).map_err(|e| format!("the marker of stream {k}: {e}"))?;
        starts.push(at.checked_sub(k * SLOT).ok_or(format!("stream {k} began before the WAV did"))?);
    }
    let (first, last) = starts.iter().fold((usize::MAX, 0), |(a, b), &s| (a.min(s), b.max(s)));
    let mut total = vec![[0i32; 2]; last - first + SUM_FRAMES];
    for (s, start) in streams.iter().zip(&starts) {
        for (t, f) in total[start - first..].iter_mut().zip(s) {
            *t = [t[0] + f[0], t[1] + f[1]];
        }
    }
    let want: Vec<Frame> = total.iter().map(|f| f.map(rounded)).collect();
    let end = first + want.len();
    if rec.len() < end {
        return Err(format!("the WAV ends {} frames before the sum does", end - rec.len()));
    }
    if let Some(n) = (0..want.len()).find(|&n| rec[first + n] != want[n]) {
        return Err(format!("frame {n} of the sum is {:?}, not {:?} (frame {} of the WAV)", rec[first + n], want[n], first + n));
    }
    silent(rec, 0..first)?;
    silent(rec, end..rec.len())?;
    let periods: Vec<String> = starts.iter().map(|s| ((s - first) as f64 / PERIOD as f64).to_string()).collect();
    Ok(vec![format!("{} frames of the sum of {STREAMS} exact; they started at periods {}", want.len(), periods.join(", "))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(lines: &[&str]) -> Log {
        Log { lines: lines.iter().map(|l| l.to_string()).collect() }
    }

    /// Silence, `parts` in a row, silence.
    fn recording(parts: &[&[Frame]]) -> Vec<Frame> {
        [quiet(1_000), parts.concat(), quiet(1_000)].concat()
    }

    fn quiet(count: usize) -> Vec<Frame> {
        vec![[0, 0]; count]
    }

    #[test]
    fn the_noise_is_the_programs() {
        assert_eq!(noise(1, 4), [[17945, 20748], [21822, -8146], [-28870, 31673], [-22347, 387]]);
        assert_eq!(noise(7, 2), [[-14035, -1602], [21856, 13300]]);
        assert_eq!(noise(0x201, 2), [[-28297, 23521], [-2160, 20519]]);
        assert_eq!(noise(1, 1_000)[999], [16529, -24945]);
        assert!(noise(3, 200_000).iter().all(|f| *f != [0, 0]));
    }

    #[test]
    fn a_sound_is_found_in_one_piece() {
        let want = noise(1, 5_000);
        assert_eq!(find(&recording(&[&want]), &want, 0), Ok(1_000));
        assert!(sound(&recording(&[&want]), 1, 5_000).unwrap()[0].contains("5000 frames exact, from frame 1000"));
        // Only from `from` on.
        assert!(find(&recording(&[&want]), &want, 1_001).unwrap_err().contains("first 1 frames"));
        assert!(find(&recording(&[&noise(2, 5_000)]), &want, 0).unwrap_err().contains("nothing of its 5000"));
        assert!(find(&[], &want, 0).is_err());
    }

    #[test]
    fn what_is_wrong_with_a_sound_is_named() {
        let want = noise(1, 5_000);
        let wrong = |parts: &[&[Frame]]| find(&recording(parts), &want, 0).unwrap_err();
        let e = wrong(&[&want[..2_000], &want[2_001..]]);
        assert!(e.contains("frame 2000 of 5000 is wrong (frame 3000 of the WAV)") && e.contains("frame 2001 is there"), "{e}");
        let e = wrong(&[&want[..2_400], &quiet(480), &want[2_400..]]);
        assert!(e.contains("frame 2400 of") && e.contains("after 480 frames of silence it goes on with frame 2400"), "{e}");
        // A period heard again.
        let e = wrong(&[&want[..2_400], &want[1_920..]]);
        assert!(e.contains("frame 2400 of") && e.contains("frame 1920 is there"), "{e}");
        let e = wrong(&[&want[480..]]);
        assert!(e.contains("frame 0 of") && e.contains("first 480 frames"), "{e}");
        let mut one = want.clone();
        one[4_990][1] ^= 1;
        let e = wrong(&[&one]);
        assert!(e.contains("frame 4990 of") && e.contains("nothing more"), "{e}");
        assert!(find(&want[..4_000], &want, 0).unwrap_err().contains("ends before frame 4000"));
        // Sound behind the sound: the card's buffer was not cleared.
        let e = sound(&recording(&[&want, &quiet(480), &want[..480]]), 1, 5_000).unwrap_err();
        assert!(e.contains("frame 6480 of the WAV sounds"), "{e}");
    }

    #[test]
    fn halves_are_rounded_to_even() {
        let of = [(0, 0), (1, 0), (2, 1), (3, 2), (5, 2), (7, 4), (-1, 0), (-3, -2), (-5, -2), (65_534, 32_767), (65_535, 32_767), (90_000, 32_767), (-65_536, -32_768), (-65_537, -32_768), (-90_000, -32_768)];
        for (halves, sample) in of {
            assert_eq!(rounded(halves), sample, "{halves} halves");
        }
    }

    /// The five streams mixed as the mixer does it, in `f32`.
    fn mixed(starts: [usize; STREAMS]) -> Vec<Frame> {
        let mut out = vec![[0f32; 2]; 1_000 + SUM_FRAMES + 5_000];
        for (k, start) in starts.into_iter().enumerate() {
            let gain = if k == 2 || k == 3 { 0.5 } else { 1.0 };
            let sounds = [(k * SLOT, noise(0x100 + k as u32, 4_800)), (120_000, noise(0x200 + k as u32, 96_000))];
            for (at, sound) in sounds {
                for (o, f) in out[start + at..].iter_mut().zip(sound) {
                    let f = if k == 1 { [f[0] | 1; 2] } else { f };
                    *o = [0, 1].map(|c| o[c] + f32::from(f[c]) / 32_768.0 * gain);
                }
            }
        }
        out.iter().map(|f| f.map(|x| (x * 32_768.0).round_ties_even().clamp(-32_768.0, 32_767.0) as i16)).collect()
    }

    #[test]
    fn a_sum_is_checked_wherever_its_streams_start() {
        let line = sum(&mixed([1_000; STREAMS])).unwrap().remove(0);
        assert!(line.contains("216000 frames") && line.contains("periods 0, 0, 0, 0, 0"), "{line}");
        let mut rec = mixed([1_480, 1_000, 1_000, 1_960, 4_360]);
        assert!(rec.iter().any(|f| f[0] == i16::MAX) && rec.iter().any(|f| f[0] == i16::MIN), "nothing saturates");
        assert!(sum(&rec).unwrap()[0].contains("periods 1, 0, 0, 2, 7"));
        // One sample one step off, in the midst of the sum.
        rec[200_000][1] = rec[200_000][1].wrapping_add(1);
        assert!(sum(&rec).unwrap_err().contains("frame 199000 of the sum"));
        // Stream 3 not at half its volume, but silent.
        let mut rec = mixed([1_000; STREAMS]);
        rec[1_000 + 3 * SLOT..][..MARKER].fill([0, 0]);
        assert!(sum(&rec).unwrap_err().contains("the marker of stream 3: nothing"));
    }

    #[test]
    fn the_silence_of_a_rest_is_measured() {
        let (a, b) = (noise(5, RATE), noise(6, RATE));
        let rested = log(&["mixplay: idle seed=5 frames=48000", "mixplay: idle rested_ms=16010"]);
        let rest = |count: usize| idle(&recording(&[&a, &quiet(count), &b]), &rested);
        assert!(rest(481_440).unwrap()[0].contains("after 10.03 s of silence in a rest of 16.01 s"));
        // The card never stopped; it stopped at once.
        assert!(rest(16 * RATE).unwrap_err().contains("16.00 s of silence"));
        assert!(rest(PERIOD).unwrap_err().contains("0.01 s of silence"));
        assert!(idle(&recording(&[&a]), &rested).unwrap_err().contains("the sound after the rest"));
        let mut spoilt = quiet(10 * RATE);
        spoilt[777] = [0, 1];
        assert!(idle(&recording(&[&a, &spoilt, &b]), &rested).unwrap_err().contains("frame 49777 of the WAV sounds"));
        // Without a real rest ten seconds would prove nothing.
        assert!(idle(&recording(&[&a, &quiet(10 * RATE), &b]), &log(&["mixplay: idle rested_ms=10000"])).is_err());
    }

    #[test]
    fn the_blame_goes_where_it_belongs() {
        let missed = |host: u32, own: u32| log(&["mixplay: exact seed=1 starved=96", &format!("{STOPPED} 1300 passes, missed host={host} own={own}")]);
        let (good, bad) = (|| Ok(vec!["exact".to_string()]), || Err("frame 7 is wrong".to_string()));
        assert_eq!(blame(good(), &missed(0, 0)), good());
        // The host may stall where nothing was playing.
        assert_eq!(blame(good(), &missed(2, 0)), good());
        assert!(blame(good(), &missed(0, 1)).unwrap_err().starts_with("OpOS itself was late for 1"));
        let e = blame(bad(), &missed(5, 1)).unwrap_err();
        assert!(e.starts_with(&host_stall("5 interrupts came late, and the mixer for 1")) && e.contains("frame 7"), "{e}");
        let e = blame(bad(), &missed(5, 0)).unwrap_err();
        assert!(e.starts_with(&host_stall("5 interrupts")) && e.contains("frame 7"), "{e}");
        let e = blame(bad(), &missed(0, 0)).unwrap_err();
        assert!(!e.starts_with(&host_stall("")) && e.contains("frame 7") && e.contains("empty for 96 frames"), "{e}");
        assert!(blame(good(), &log(&[])).is_err());
        // Two stops: either one counts.
        let twice = log(&[&format!("{STOPPED} 9 passes, missed host=0 own=1"), &format!("{STOPPED} 9 passes, missed host=0 own=0")]);
        assert!(blame(good(), &twice).is_err());
    }

    #[test]
    fn latency_fails_only_far_from_its_target() {
        let of = |median: f64, worst: f64, least: f64| latency(&log(&[&format!("OPOS-METRIC audio_latency median_ms={median:.2} worst_ms={worst:.2} least_ms={least:.2} periods=298 starved=0")]));
        assert_eq!(of(29.9, 41.0, 20.0), Ok(Vec::new()));
        assert!(of(35.0, 59.9, 20.0).unwrap()[0].contains("over the target"));
        assert!(of(30.0, 60.1, 20.0).unwrap_err().contains("60.10 ms after"));
        assert!(of(30.0, 40.0, -1.0).unwrap_err().contains("before it was written"));
        assert!(latency(&log(&[])).is_err());
    }
}
