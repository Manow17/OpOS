//! Long runs: four programs, one on each sound API, play a loop of noise
//! each while the desktop animates, or while busy threads want every
//! processor; and every frame of the recording is explained.
//! Piece 21 owns this file.
//!
//! A frame is the sum of the four loops where each has got to ([`Walk`]).
//! Where it is something else, a fault began, and what it was is found in
//! what goes on after it: silence, a stream that is silent alone, frames
//! lost or heard again. Every fault heard must be one the mixer counted at
//! that time (its `audiodg: fault` lines, [`Counted`]), and the only reason
//! allowed is that the host was late ([`account`]).

use super::record::{Frame, noise};
use super::{Do, Log, Opos, Recording, STOPPED, Scenario, host_stall, unproven, wav_file};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

type Checked = Result<Vec<String>, String>;

const RATE: usize = 48_000;
/// Frames of the mixer's period.
const PERIOD: usize = 480;
/// Frames QEMU's codec holds, and throws away at once when it gets too many.
const HELD: usize = 2048;

// ------------------------------------------------------- the scenarios ----

/// A program and its loop.
struct Player {
    name: &'static str,
    seed: u64,
    /// The loop's frames: no whole periods, and no two alike.
    frames: usize,
    /// What the program has written ahead at most: so long before its
    /// silence is heard it was kept from running.
    ahead: usize,
}

const PLAYERS: usize = 4;

/// In the order in which they are started.
const PLAYER: [Player; PLAYERS] = [
    // WASAPI: a buffer of 200 ms.
    Player { name: "listen", seed: 2101, frames: 336_011, ahead: RATE / 5 },
    // waveOut: eight buffers of 50 ms, and the DLL's 100 ms.
    Player { name: "jukebox", seed: 2102, frames: 384_013, ahead: RATE / 2 },
    // DirectSound: a buffer of one second.
    Player { name: "mixdesk", seed: 2103, frames: 432_017, ahead: RATE },
    // XAudio2: its engine's own buffers, less than 100 ms.
    Player { name: "meteors", seed: 2104, frames: 240_019, ahead: RATE / 10 },
];

/// The one whose file is mono.
const METEORS: usize = 3;

/// Noise a quarter as loud as it could be, so that four of them never clip,
/// and in which no frame is silent.
pub(super) fn quiet(seed: u64, frames: usize) -> Vec<Frame> {
    noise(seed, frames).into_iter().map(|[l, r]| [l >> 2 | 1, r >> 2]).collect()
}

/// Player `i`'s loop as it is heard: a mono one on both sides.
fn turn(i: usize) -> Vec<Frame> {
    let mut frames = quiet(PLAYER[i].seed, PLAYER[i].frames);
    if i == METEORS {
        frames.iter_mut().for_each(|f| f[1] = f[0]);
    }
    frames
}

const FILES: &[(&str, fn() -> Vec<u8>)] = &[
    ("listen.wav", || wav_file(48_000, 2, turn(0).as_flattened())),
    ("jukebox.wav", || wav_file(48_000, 2, turn(1).as_flattened())),
    ("mixdesk.wav", || wav_file(48_000, 2, turn(2).as_flattened())),
    // Meteors finds its music by this name, beside the program.
    ("music.wav", || wav_file(48_000, 1, &turn(METEORS).iter().map(|f| f[0]).collect::<Vec<_>>())),
];

/// The steps of a scenario: the programs go into the launcher and are
/// started from it one after the other, each `(name, command, what it says
/// when it runs)`; then the steps that follow.
macro_rules! from_the_launcher {
    ([$(($name:literal, $command:literal, $says:literal)),* $(,)?], $($then:expr),* $(,)?) => {
        &[
            $(
                Do::Type(concat!(r"reg set HKLM\SOFTWARE\OpOS\Shell\Programs\", $name, " Command ", $command)),
                Do::Wait("OPOS-REG set Command"),
            )*
            Do::Type("run opcomp desktop"),
            Do::Wait("opshell: ready"),
            Do::Rest(1000),
            $(
                LAUNCHER,
                OPENED,
                Do::Inject(concat!("type:", $name)),
                TYPED,
                CHOSEN,
                Do::Wait($says),
                Do::Rest(500),
            )*
            $($then),*
        ]
    };
}

/// The launcher brings a program that runs to the front.
const LAUNCHER: Do = Do::Inject("key:meta_l");
const OPENED: Do = Do::Wait("opshell: launcher open");
const TYPED: Do = Do::Rest(700);
const CHOSEN: Do = Do::Inject("key:ret");
/// Closes the window in front.
const CLOSE: Do = Do::Inject("key:alt:down key:f4 key:alt:up");

/// Seconds for which Listen, Jukebox and Mixdesk play (`-l` below).
const FOUR: usize = 140;
const HOGS: usize = 60;

const FOUR_STEPS: &[Do] = from_the_launcher!(
    [
        ("orbits", "{orbits}", "orbits: shown"),
        ("listen", "{listen} -l 140 {listen.wav}", "listen: playing"),
        ("jukebox", "{jukebox} -l 140 {jukebox.wav}", "jukebox: "),
        ("mixdesk", "{mixdesk} -l 140 {mixdesk.wav}", "mixdesk: playing"),
        ("meteors", "{meteors}", "meteors: ready"),
    ],
    // The others began before it.
    Do::Wait("mixdesk: exit 0"),
    Do::Rest(1000),
    CLOSE,
    Do::Wait("meteors: exit 0"),
    Do::Rest(1000),
    LAUNCHER,
    OPENED,
    Do::Inject("type:orbits"),
    TYPED,
    CHOSEN,
    Do::Rest(1000),
    CLOSE,
    Do::Wait("orbits: exit 0"),
    Do::Wait(STOPPED),
);

/// Without Orbits: a window cannot animate while threads of priority 15
/// want every processor, on Windows neither.
const HOGS_STEPS: &[Do] = from_the_launcher!(
    [
        ("listen", "{listen} -l 60 {listen.wav}", "listen: playing"),
        ("jukebox", "{jukebox} -l 60 {jukebox.wav}", "jukebox: "),
        ("mixdesk", "{mixdesk} -l 60 {mixdesk.wav}", "mixdesk: playing"),
        ("meteors", "{meteors}", "meteors: ready"),
        ("hogs", "{hogs} 25", "hogs: running"),
    ],
    Do::Wait("hogs: done"),
    Do::Wait("mixdesk: exit 0"),
    Do::Rest(1000),
    // The launcher closed for a program without a window: none is in front.
    LAUNCHER,
    OPENED,
    Do::Inject("type:meteors"),
    TYPED,
    CHOSEN,
    Do::Rest(1000),
    CLOSE,
    Do::Wait("meteors: exit 0"),
    Do::Wait(STOPPED),
);

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            programs: &["listen", "jukebox", "mixdesk", "meteors", "orbits"],
            files: FILES,
            expect: &["listen: done", "meteors: music"],
            seconds: 300,
            ..Scenario::new("four", Opos::Shell(FOUR_STEPS), four)
        },
        Scenario {
            programs: &["listen", "jukebox", "mixdesk", "meteors", "hogs"],
            files: FILES,
            expect: &["listen: done", "meteors: music"],
            seconds: 200,
            ..Scenario::new("hogs", Opos::Shell(HOGS_STEPS), hogs)
        },
    ]
}

/// Two minutes of four streams while Orbits animates.
fn four(r: &Recording, log: &Log) -> Checked {
    let mut report = check(r, log, 120, FOUR)?;
    let rates: Vec<f64> = log.lines.iter().filter_map(|l| l.split_once("orbits: frames ")?.1.split_once(": ")?.1.split_once(" fps")?.0.parse().ok()).collect();
    if rates.is_empty() {
        return Err("Orbits did not say how fast it ran".into());
    }
    let (least, most) = rates.iter().fold((f64::MAX, 0.0f64), |(a, b), &r| (a.min(r), b.max(r)));
    report.push(format!("Orbits beside them: {least:.1} to {most:.1} frames a second, by its own count"));
    Ok(report)
}

/// Four streams while two busy threads for each processor run for 25 s.
fn hogs(r: &Recording, log: &Log) -> Checked {
    let line = |text: &str| log.lines.iter().position(|l| l.contains(text)).ok_or(format!("the log has no {text:?}"));
    // Meteors, the last to begin, plays before they run; Listen, the first
    // to end, until they are done.
    if line("meteors: ready")? > line("hogs: running")? || line("listen: done")? < line("hogs: done")? {
        return Err("the four did not play for as long as the busy threads ran".into());
    }
    let mut report = check(r, log, 25, HOGS)?;
    report.push(format!("busy threads on every processor: {}", log.after("hogs: running, ").unwrap_or("")));
    Ok(report)
}

/// Explains the recording: all four play at once for `together` seconds, and
/// Listen and Jukebox, which end by themselves, for `whole` seconds exactly.
fn check(r: &Recording, log: &Log, together: usize, whole: usize) -> Checked {
    let heard: Vec<Frame> = (0..r.frames()).map(|i| r.frame(i)).collect();
    let loops = [turn(0), turn(1), turn(2), turn(METEORS)];
    explain(&heard, &loops, log, together * RATE, [whole * RATE; 2])
}

// ------------------------------------------------- what the mixer said ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Host,
    Own,
    Stream(u64),
}

/// One `audiodg: fault` line: so many periods, or frames of one stream, in
/// the card's periods `first` to `last`.
#[derive(Clone, Copy, Debug)]
struct Line {
    first: u64,
    last: u64,
    count: u64,
    by: By,
}

impl Line {
    /// The card's frames in which it was.
    fn frames(&self) -> Range<i64> {
        self.first as i64 * PERIOD as i64..(self.last as i64 + 1) * PERIOD as i64
    }
}

/// What the mixer counted.
struct Counted {
    lines: Vec<Line>,
    /// Periods missed in all, and whose fault it was.
    host: u64,
    own: u64,
    /// How often the card was stopped. Its periods then begin at 0 again.
    stops: usize,
}

impl Counted {
    fn of(log: &Log) -> Result<Counted, String> {
        let number = |line: &str, key| crate::parse_kv(line, key).ok_or(format!("no {key} in {line:?}"));
        let mut c = Counted { lines: Vec::new(), host: 0, own: 0, stops: 0 };
        for line in log.lines.iter().filter_map(|l| l.split_once("audiodg: ")).map(|(_, l)| l.trim()) {
            if line.ends_with(" more faults") {
                return Err(format!("the mixer counted more faults than it can tell apart: {line}"));
            } else if line.starts_with("stopped after ") {
                c.stops += 1;
                c.host += number(line, "host")?;
                c.own += number(line, "own")?;
            } else if line.starts_with("fault ") {
                let (by, count) = match crate::parse_kv(line, "stream") {
                    Some(id) => (By::Stream(id), "starved"),
                    None if line.contains("by=host") => (By::Host, "count"),
                    None if line.contains("by=own") => (By::Own, "count"),
                    None => return Err(format!("whose fault is {line:?}?")),
                };
                c.lines.push(Line { first: number(line, "period")?, last: number(line, "to")?, count: number(line, count)?, by });
            }
        }
        let sum = |by| c.lines.iter().filter(|l| l.by == by).map(|l| l.count).sum::<u64>();
        if c.stops == 0 {
            return Err("audiodg.exe did not say which periods were missed".into());
        }
        if (sum(By::Host), sum(By::Own)) != (c.host, c.own) {
            return Err(format!("audiodg.exe counted {} periods missed by the host and {} by itself, but its lines tell of {} and {}", c.host, c.own, sum(By::Host), sum(By::Own)));
        }
        Ok(c)
    }
}

// ------------------------------------------------- what the recording has ----

/// What is wrong at a frame of the recording.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// Nothing is heard of any stream, and all go on after it.
    Silence,
    /// The same, but they have moved on meanwhile.
    Covered,
    /// The next frames of all streams are not heard.
    Lost,
    /// What was heard a moment before is heard again.
    Again,
    /// This stream alone is not heard, and goes on after it.
    Starved(usize),
    /// This stream alone goes on so many frames from where it was.
    Jumped(usize, i64),
    /// Nothing explains it. The search ends there.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fault {
    frame: usize,
    count: usize,
    what: What,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Fault { frame, count, .. } = self;
        match self.what {
            What::Silence => write!(f, "{count} frames of silence"),
            What::Covered => write!(f, "{count} frames of silence in the place of sound"),
            What::Lost => write!(f, "{count} frames lost"),
            What::Again => write!(f, "{count} frames heard again"),
            What::Starved(s) => write!(f, "{} silent for {count} frames", PLAYER[s].name),
            What::Jumped(s, by) => write!(f, "{} goes on {by} frames from where it was", PLAYER[s].name),
            What::Unknown => write!(f, "nothing that was played explains what is heard"),
        }?;
        write!(f, " at frame {frame} ({:.2} s)", *frame as f64 / RATE as f64)
    }
}

/// A stretch in which the same streams are heard.
#[derive(Clone, Copy, Debug)]
struct Span {
    from: usize,
    to: usize,
    /// A bit for each stream.
    on: usize,
}

fn has(on: usize, stream: usize) -> bool {
    on >> stream & 1 == 1
}

/// Goes through the recording frame by frame.
struct Walk<'a> {
    heard: &'a [Frame],
    loops: &'a [Vec<Frame>; PLAYERS],
    /// The frame of its loop each stream comes to next, counted on through
    /// the turns; and the streams that are heard.
    at: [usize; PLAYERS],
    on: usize,
    /// Those that were heard last, if none is now.
    last: usize,
    spans: Vec<Span>,
    faults: Vec<Fault>,
}

/// Frames looked at to say how the recording goes on.
const AHEAD: usize = 64;
/// Frames that tell noise from any other.
const FEW: usize = 4;
/// How far back frames that are heard again are looked for: several times
/// what QEMU holds.
const BACK: usize = 16_384;
/// Jumps after which the search is given up.
const JUMPS: usize = 20;

impl<'a> Walk<'a> {
    fn new(heard: &'a [Frame], loops: &'a [Vec<Frame>; PLAYERS]) -> Walk<'a> {
        Walk { heard, loops, at: [0; PLAYERS], on: 0, last: 0, spans: Vec::new(), faults: Vec::new() }
    }

    fn run(mut self) -> Walk<'a> {
        let mut f = 0;
        while f < self.heard.len() {
            let n = self.same(f, &self.at, self.on, usize::MAX);
            if n > 0 {
                self.play(f, n);
                f += n;
            } else if self.goes_on(f) {
                // The next turn hears it.
            } else if let Some(n) = self.again(f) {
                self.faults.push(Fault { frame: f, count: n, what: What::Again });
                f += n;
            } else if !self.jumped(f) {
                self.faults.push(Fault { frame: f, count: 0, what: What::Unknown });
                break;
            }
        }
        self
    }

    /// How many frames from `f` on, `most` at most, are the sum of the
    /// streams `on` from where `at` says.
    fn same(&self, f: usize, at: &[usize; PLAYERS], on: usize, most: usize) -> usize {
        let on: Vec<(&[Frame], usize)> = (0..PLAYERS).filter(|&s| has(on, s)).map(|s| (&self.loops[s][..], at[s])).collect();
        let rest = &self.heard[f..];
        let rest = &rest[..rest.len().min(most)];
        let differs = |(i, h): (usize, &Frame)| {
            let mut sum = [0i32; 2];
            for &(turn, at) in &on {
                let x = turn[(at + i) % turn.len()];
                sum[0] += i32::from(x[0]);
                sum[1] += i32::from(x[1]);
            }
            sum != [i32::from(h[0]), i32::from(h[1])]
        };
        rest.iter().enumerate().position(differs).unwrap_or(rest.len())
    }

    /// Notes that `n` frames from `f` on are what they should be.
    fn play(&mut self, f: usize, n: usize) {
        for s in (0..PLAYERS).filter(|&s| has(self.on, s)) {
            self.at[s] += n;
        }
        if self.on != 0 {
            self.last = self.on;
        }
        match self.spans.last_mut() {
            Some(span) if span.on == self.on => span.to = f + n,
            _ => self.spans.push(Span { from: f, to: f + n, on: self.on }),
        }
    }

    /// The streams' places if those heard last had moved on by `frames`.
    fn moved(&self, frames: usize) -> [usize; PLAYERS] {
        std::array::from_fn(|s| self.at[s] + if has(self.last, s) { frames } else { 0 })
    }

    /// By how much the streams may have moved on unheard before frame `f`:
    /// not at all, by what QEMU throws away, or by the silence just heard.
    fn unheard(&self) -> Vec<(usize, What)> {
        let mut ways = vec![(0, What::Unknown), (HELD, What::Lost)];
        if let Some(s) = self.spans.last().filter(|s| s.on == 0 && self.last != 0) {
            ways.push((s.to - s.from, What::Covered));
        }
        ways
    }

    /// Whether other streams are heard from `f` on, or all of them from a
    /// later place: of all such ways the one that is right for longest.
    fn goes_on(&mut self, f: usize) -> bool {
        let mut best = (0, 0, 0, What::Unknown);
        for (moved, what) in self.unheard() {
            let at = self.moved(moved);
            for on in 0..1 << PLAYERS {
                let n = self.same(f, &at, on, AHEAD);
                if n > best.0 {
                    best = (n, on, moved, what);
                }
            }
        }
        let (n, on, moved, what) = best;
        if n == 0 {
            return false;
        }
        self.at = self.moved(moved);
        self.on = on;
        self.passed(f, moved, what);
        true
    }

    fn passed(&mut self, f: usize, moved: usize, what: What) {
        if moved > 0 {
            self.faults.push(Fault { frame: f, count: moved, what });
        }
    }

    /// Whether one stream goes on from anywhere else in its loop while the
    /// others are where they should be.
    fn jumped(&mut self, f: usize) -> bool {
        let jumps = self.faults.iter().filter(|x| matches!(x.what, What::Jumped(..))).count();
        let Some(few) = self.heard.get(f..f + FEW).filter(|_| jumps < JUMPS) else { return false };
        for (moved, what) in self.unheard() {
            let at = self.moved(moved);
            for (s, on) in (0..PLAYERS).flat_map(|s| (0..1 << PLAYERS).filter(move |&on| has(on, s)).map(move |on| (s, on))) {
                // What is left without the others.
                let left: [[i32; 2]; FEW] = std::array::from_fn(|i| {
                    let mut x = few[i].map(i32::from);
                    for o in (0..PLAYERS).filter(|&o| o != s && has(on, o)) {
                        let y = self.loops[o][(at[o] + i) % self.loops[o].len()];
                        x = [x[0] - i32::from(y[0]), x[1] - i32::from(y[1])];
                    }
                    x
                });
                let turn = &self.loops[s];
                let here = |&q: &usize| left.iter().enumerate().all(|(i, x)| turn[(q + i) % turn.len()].map(i32::from) == *x);
                let Some(place) = (0..turn.len()).find(here) else { continue };
                // The shorter way round the loop.
                let ahead = (place + turn.len() - at[s] % turn.len()) % turn.len();
                let by = if ahead > turn.len() / 2 { ahead as i64 - turn.len() as i64 } else { ahead as i64 };
                self.at = at;
                self.at[s] = place;
                self.on = on;
                self.passed(f, moved, what);
                self.faults.push(Fault { frame: f, count: 0, what: What::Jumped(s, by) });
                return true;
            }
        }
        false
    }

    /// How many frames from `f` on are those of a moment before.
    fn again(&self, f: usize) -> Option<usize> {
        let few = self.heard.get(f..f + FEW)?;
        let back = (f.saturating_sub(BACK)..f).rev().find(|&b| self.heard[b..b + FEW] == *few)?;
        Some(self.heard[f..].iter().zip(&self.heard[back..]).take_while(|(a, b)| a == b).count())
    }

    /// From each stream's first frame to its last; empty for one that was
    /// never heard.
    fn lives(&self) -> [Range<usize>; PLAYERS] {
        std::array::from_fn(|s| {
            let mut spans = self.spans.iter().filter(|x| has(x.on, s));
            let first = spans.next();
            let last = spans.next_back().or(first);
            first.map_or(0, |x| x.from)..last.map_or(0, |x| x.to)
        })
    }

    /// All faults in their order: those met on the way, and the silences
    /// within the streams' lives.
    fn faults(&self, lives: &[Range<usize>; PLAYERS]) -> Vec<Fault> {
        let mut all = self.faults.clone();
        for span in &self.spans {
            let missing = (0..PLAYERS).filter(|&s| lives[s].contains(&span.from) && !has(span.on, s));
            let fault = |what| Fault { frame: span.from, count: span.to - span.from, what };
            if span.on != 0 {
                all.extend(missing.map(|s| fault(What::Starved(s))));
            } else if missing.count() > 0 {
                all.push(fault(What::Silence));
            }
        }
        all.sort_by_key(|f| f.frame);
        all
    }
}

// ----------------------------------------------------------- the account ----

/// How far apart, in the card's frames, a fault heard and the line that
/// counts it may be: the mixer's ring of four periods and one more until
/// the next pass, and what QEMU's codec holds, make 4,448; twice that, as
/// the recording may begin as much after the card.
const NEAR: i64 = 2 * (5 * PERIOD + HELD) as i64;

fn meet(a: &Range<i64>, b: &Range<i64>) -> bool {
    a.start < b.end && b.start < a.end
}

fn wider(r: &Range<i64>, before: i64, after: i64) -> Range<i64> {
    r.start - before..r.end + after
}

/// Where in the card's frames frame `frame` of the recording was. It is not
/// quite known: silence that QEMU put there took none of the card's time,
/// silence that the mixer left did.
fn on_the_card(faults: &[Fault], frame: usize) -> Range<i64> {
    let (mut at, mut silent) = (frame as i64, 0);
    for f in faults.iter().take_while(|f| f.frame < frame) {
        match f.what {
            What::Lost => at += f.count as i64,
            What::Again => at -= f.count as i64,
            What::Silence => silent += f.count as i64,
            _ => {}
        }
    }
    at - silent..at + 1
}

/// Holds what is heard against what was counted. Allowed is only what the
/// host is to blame for, and that is listed by the caller.
///
/// * A fault of all streams must have a missed period near it.
/// * A stream silent alone must have been counted as starved, for as many
///   frames, and the host must have been late while the program should have
///   written.
/// * A period that OpOS missed is a failure, heard or not. If the host was
///   late at the same time the run proves nothing ([`unproven`]).
/// * A fault near the host's that cannot be explained is the host's.
///
/// ([`super::blame`] asks only whether the host was late at all. Here it must
/// have been at that time, which excuses less.)
fn account(faults: &[Fault], lives: &[Range<usize>; PLAYERS], counted: &Counted) -> Result<(), String> {
    let near = |f: &Fault, before: usize| wider(&on_the_card(faults, f.frame), NEAR + before as i64, NEAR + f.count as i64);
    let any = |r: &Range<i64>, by: By| counted.lines.iter().any(|l| l.by == by && meet(&l.frames(), r));
    let (mut wrong, mut open, mut stalled) = (Vec::new(), Vec::new(), Vec::new());

    for l in counted.lines.iter().filter(|l| l.by == By::Own) {
        let what = format!("OpOS itself was late for {} periods from the card's {} to {}", l.count, l.first, l.last);
        if any(&wider(&l.frames(), NEAR, NEAR), By::Host) { &mut open } else { &mut wrong }.push(what);
    }

    // Silent frames of each stream: at least, and with those that may be
    // the mixer's or its own.
    let mut silent = [(0u64, 0u64); PLAYERS];
    let mut starved: Vec<(&Fault, usize)> = Vec::new();
    let mut lost_track = false;
    for f in faults {
        let around = near(f, 0);
        let missed = any(&around, By::Host) || any(&around, By::Own);
        let count = f.count as u64;
        match f.what {
            What::Covered | What::Jumped(..) | What::Unknown => {
                lost_track = true;
                if any(&around, By::Host) { &mut stalled } else { &mut wrong }.push(f.to_string());
            }
            What::Lost | What::Again if missed => {}
            What::Lost | What::Again => wrong.push(format!("{f}: OpOS did not count it")),
            What::Silence | What::Starved(_) => {
                let of_all = f.what == What::Silence;
                for (s, silent) in silent.iter_mut().enumerate() {
                    if !(of_all && lives[s].contains(&f.frame) || f.what == What::Starved(s)) {
                        continue;
                    }
                    silent.1 += count;
                    if !(of_all && missed) {
                        silent.0 += count;
                        starved.push((f, s));
                    }
                }
            }
        }
    }

    // Which of the mixer's streams is which program is not said, but their
    // numbers rise in the order in which they began.
    let mut ids: BTreeMap<u64, Vec<&Line>> = BTreeMap::new();
    for l in &counted.lines {
        if let By::Stream(id) = l.by {
            ids.entry(id).or_default().push(l);
        }
    }
    let fits = |lines: &[&Line], s: usize| {
        // What a stream lacks before its first and after its last frame is
        // counted too, but nothing is missing then.
        let (begin, end) = (on_the_card(faults, lives[s].start).end + NEAR, on_the_card(faults, lives[s].end).start - NEAR);
        let certain: u64 = lines.iter().filter(|l| begin < l.frames().start && l.frames().end < end).map(|l| l.count).sum();
        let possible: u64 = lines.iter().map(|l| l.count).sum();
        let all_near = starved.iter().filter(|x| x.1 == s).all(|(f, _)| lines.iter().any(|l| meet(&l.frames(), &near(f, 0))));
        certain <= silent[s].1 && silent[s].0 <= possible && all_near
    };
    let matches = |which: usize| {
        let mut lines = ids.values();
        which.count_ones() as usize == ids.len() && (0..PLAYERS).all(|s| if has(which, s) { lines.next().is_some_and(|l| fits(l, s)) } else { silent[s].0 == 0 })
    };
    if !lost_track && !(0..1 << PLAYERS).any(matches) {
        let heard: Vec<String> = starved.iter().map(|(f, _)| f.to_string()).collect();
        let told: Vec<String> = ids.iter().flat_map(|(id, lines)| lines.iter().map(move |l| format!("{} frames of stream {id} in periods {} to {}", l.count, l.first, l.last))).collect();
        wrong.push(format!("OpOS did not count what is heard. Heard: {}. Counted: {}", list(&heard), list(&told)));
    }
    for (f, s) in &starved {
        if !any(&near(f, PLAYER[*s].ahead), By::Host) {
            wrong.push(format!("{f}: the host was not late, so OpOS did not let {} run in time", PLAYER[*s].name));
        }
    }

    if !wrong.is_empty() {
        Err(list(&wrong))
    } else if !open.is_empty() {
        Err(unproven(&list(&[open, stalled].concat())))
    } else if !stalled.is_empty() {
        Err(host_stall(&list(&stalled)))
    } else {
        Ok(())
    }
}

/// The first few of `items` in a line.
fn list(items: &[String]) -> String {
    const SHOWN: usize = 6;
    match items.len() {
        0 => "none".into(),
        n if n > SHOWN => format!("{} and {} more", items[..SHOWN].join("; "), n - SHOWN),
        _ => items.join("; "),
    }
}

/// The whole check: `together` frames of all four at once, and `whole`
/// frames of the first two, neither more nor less.
fn explain(heard: &[Frame], loops: &[Vec<Frame>; PLAYERS], log: &Log, together: usize, whole: [usize; 2]) -> Checked {
    let counted = Counted::of(log)?;
    if counted.stops != 1 {
        return Err(format!("the card was stopped {} times, not once after everything", counted.stops));
    }
    let walk = Walk::new(heard, loops).run();
    let lives = walk.lives();
    let faults = walk.faults(&lives);
    account(&faults, &lives, &counted)?;

    if let Some(s) = lives.iter().position(|l| l.is_empty()) {
        return Err(format!("{} is not in the recording", PLAYER[s].name));
    }
    let latest = lives.iter().map(|l| l.start).max().unwrap_or(0);
    let common = lives.iter().map(|l| l.end).min().unwrap_or(0).saturating_sub(latest);
    if common < together {
        return Err(format!("the four play at once for {:.1} s only", common as f64 / RATE as f64));
    }
    // Frames lost where a stream ends cannot be told from its last ones.
    let lost = faults.iter().any(|f| f.what == What::Lost);
    if let Some(s) = (0..2).find(|&s| walk.at[s] != whole[s] && !lost) {
        return Err(format!("{} frames of {} are heard, and it played {}", walk.at[s], PLAYER[s].name, whole[s]));
    }

    let (start, end) = (lives.iter().map(|l| l.start).min().unwrap_or(0), lives.iter().map(|l| l.end).max().unwrap_or(0));
    let (mut exact, mut from) = (0, start);
    let mut kinds: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for f in &faults {
        exact = exact.max(f.frame.saturating_sub(from));
        from = from.max(f.frame + if f.what == What::Lost { 0 } else { f.count });
        let kind = kinds
            .entry(match f.what {
                What::Silence => "silences",
                What::Lost => "losses",
                What::Again => "repeats",
                _ => "silences of one program",
            })
            .or_default();
        *kind = (kind.0 + 1, kind.1 + f.count);
    }
    exact = exact.max(end.saturating_sub(from));
    let seconds = |frames: usize| frames as f64 / RATE as f64;
    let heard = match kinds.is_empty() {
        true => "no fault is heard".to_string(),
        false => format!("heard and counted are {}", kinds.iter().map(|(kind, (n, frames))| format!("{n} {kind} ({frames} frames)")).collect::<Vec<_>>().join(", ")),
    };
    Ok(vec![
        format!("four streams on four APIs, all at once for {:.1} s: {} frames checked, each one explained; {:.1} s exact in one piece", seconds(common), end - start, seconds(exact)),
        format!("{heard}; the host was late for {} periods, OpOS for {}", counted.host, counted.own),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: usize = 0b1111;
    /// The period in which the tests' faults are: all four play by then.
    const WHEN: usize = 140;

    /// Shorter loops than the programs', as long in their own way.
    fn loops() -> [Vec<Frame>; PLAYERS] {
        let mut loops = [(2101, 20_011), (2102, 24_013), (2103, 27_017), (2104, 18_019)].map(|(seed, frames)| quiet(seed, frames));
        loops[METEORS].iter_mut().for_each(|f| f[1] = f[0]);
        loops
    }

    /// Four streams, mixed as the mixer does it.
    struct Mix {
        loops: [Vec<Frame>; PLAYERS],
        at: [usize; PLAYERS],
        heard: Vec<Frame>,
    }

    impl Mix {
        /// They have begun one after the other, and it is period `WHEN`.
        fn new() -> Mix {
            let mut m = Mix { loops: loops(), at: [0; PLAYERS], heard: Vec::new() };
            for on in [0, 0b1, 0b11, 0b111] {
                m.play(on, 10 * PERIOD);
            }
            m.play(ALL, (WHEN - 40) * PERIOD);
            m
        }

        fn play(&mut self, on: usize, frames: usize) {
            for _ in 0..frames {
                let mut sum = [0; 2];
                for s in (0..PLAYERS).filter(|&s| has(on, s)) {
                    let x = self.loops[s][self.at[s] % self.loops[s].len()];
                    sum = [sum[0] + x[0], sum[1] + x[1]];
                    self.at[s] += 1;
                }
                self.heard.push(sum);
            }
        }

        /// They play on, and end one after the other; then the check.
        fn check(mut self, lines: &[&str]) -> Checked {
            self.play(ALL, 100 * PERIOD);
            for on in [0b1110, 0b1100, 0b1000, 0] {
                self.play(on, 10 * PERIOD);
            }
            explain(&self.heard, &self.loops, &log(lines), 200 * PERIOD, [self.at[0], self.at[1]])
        }
    }

    /// The mixer's lines, and its last one with their sums.
    fn log(faults: &[&str]) -> Log {
        let sum = |by: &str| faults.iter().filter(|l| l.contains(by)).filter_map(|l| crate::parse_kv(l, "count")).sum::<u64>();
        let mut lines: Vec<String> = faults.iter().map(|l| format!("audiodg: fault {l}")).collect();
        lines.push(format!("{STOPPED} 400 passes, missed host={} own={}", sum("by=host"), sum("by=own")));
        Log { lines }
    }

    const HOST: &str = "period=140 to=140 count=1 by=host";
    const OWN: &str = "period=140 to=140 count=1 by=own";
    const FAR: &str = "period=20 to=20 count=1 by=host";

    fn stalled(r: Checked) -> bool {
        r.unwrap_err().contains("HOST-STALL")
    }

    /// The error, which must not blame the host.
    fn failed(r: Checked) -> String {
        let e = r.unwrap_err();
        assert!(!e.contains("HOST-STALL"), "{e}");
        e
    }

    #[test]
    fn a_clean_recording_is_explained() {
        let report = Mix::new().check(&[]).unwrap();
        // The four begin at periods 10, 20, 30 and 40, and end at 240 to 270.
        assert!(report[0].contains(&format!("{} frames checked", 260 * PERIOD)) && report[0].contains("2.6 s exact"), "{report:?}");
        assert!(report[1].starts_with("no fault is heard"));
        // The host may be late unheard; OpOS may not.
        assert!(Mix::new().check(&[HOST]).unwrap()[1].contains("the host was late for 1 periods"));
        assert!(failed(Mix::new().check(&[OWN])).contains("OpOS itself was late"));
        assert!(Mix::new().check(&[HOST, OWN]).unwrap_err().starts_with(&unproven("OpOS itself was late")));
    }

    #[test]
    fn a_missed_period_must_be_counted() {
        let silent = || {
            let mut m = Mix::new();
            m.play(0, PERIOD);
            m
        };
        assert!(silent().check(&[HOST]).unwrap()[1].contains("1 silences (480 frames)"));
        assert!(failed(silent().check(&[])).contains("did not count"));
        assert!(failed(silent().check(&[FAR])).contains("did not count"));
        assert!(failed(silent().check(&[OWN])).contains("OpOS itself was late"));
    }

    #[test]
    fn what_qemu_throws_away_must_be_counted() {
        let lost = || {
            let mut m = Mix::new();
            m.at.iter_mut().for_each(|at| *at += HELD);
            m
        };
        assert!(lost().check(&[HOST]).unwrap()[1].contains("1 losses (2048 frames)"));
        assert!(failed(lost().check(&[])).contains("2048 frames lost at frame 67200 (1.40 s): OpOS did not count it"));
    }

    #[test]
    fn frames_heard_again_must_be_counted() {
        let again = || {
            let mut m = Mix::new();
            m.heard.extend_from_within(m.heard.len() - PERIOD..);
            m
        };
        assert!(again().check(&[HOST]).unwrap()[1].contains("1 repeats (480 frames)"));
        assert!(failed(again().check(&[])).contains("480 frames heard again"));
    }

    #[test]
    fn a_starved_program_must_be_counted_and_the_host_be_late() {
        const COUNTED: &str = "period=140 to=140 stream=7 starved=480";
        let starved = || {
            let mut m = Mix::new();
            m.play(0b1101, PERIOD);
            m
        };
        assert!(starved().check(&[HOST, COUNTED]).unwrap()[1].contains("1 silences of one program (480 frames)"));
        assert!(failed(starved().check(&[COUNTED])).contains("did not let jukebox run in time"));
        assert!(failed(starved().check(&[HOST])).contains("did not count"));
        assert!(failed(starved().check(&[HOST, "period=140 to=140 stream=7 starved=240"])).contains("did not count"));
        assert!(failed(starved().check(&[HOST, COUNTED, "period=141 to=141 stream=8 starved=480"])).contains("did not count"));
        // What a stream lacks after its end is no fault.
        starved().check(&[HOST, COUNTED, "period=242 to=300 stream=6 starved=28000"]).unwrap();
        // The last frames before it ran dry, and one more.
        let mut m = Mix::new();
        m.play(ALL, 1);
        m.play(0b1101, PERIOD - 1);
        m.check(&[HOST, "period=140 to=140 stream=7 starved=479"]).unwrap();
    }

    #[test]
    fn silence_may_be_the_hosts_and_a_programs_at_once() {
        let mut m = Mix::new();
        m.play(0, 2 * PERIOD);
        m.play(0b0111, PERIOD);
        // Meteors lacked a period more than the one of all that was missed.
        m.check(&["period=140 to=141 count=2 by=host", "period=142 to=142 stream=9 starved=480"]).unwrap();
    }

    #[test]
    fn a_wrong_sample_is_never_explained() {
        let wrong = || {
            let mut m = Mix::new();
            let last = m.heard.len() - 1;
            m.heard[last][1] ^= 1;
            m
        };
        assert!(failed(wrong().check(&[])).contains("nothing that was played explains"));
        assert!(stalled(wrong().check(&[HOST])));
    }

    #[test]
    fn old_samples_of_one_program_are_named() {
        let mut m = Mix::new();
        m.at[2] -= 4_800;
        assert!(failed(m.check(&[])).contains("mixdesk goes on -4800 frames from where it was at frame 67200"));
    }

    #[test]
    fn sound_that_is_covered_is_a_failure() {
        let covered = || {
            let mut m = Mix::new();
            m.at.iter_mut().for_each(|at| *at += 100);
            m.heard.extend([[0; 2]; 100]);
            m
        };
        assert!(failed(covered().check(&[OWN])).contains("in the place of sound"));
        assert!(stalled(covered().check(&[HOST])));
    }

    #[test]
    fn the_mixer_s_lines_must_agree() {
        let c = Counted::of(&log(&[HOST, OWN, "period=3 to=5 stream=7 starved=960"])).unwrap();
        assert_eq!((c.host, c.own, c.stops, c.lines.len()), (1, 1, 1, 3));
        assert_eq!((c.lines[2].by, c.lines[2].frames()), (By::Stream(7), 1440..2880));
        let mut more = log(&[]);
        more.lines.insert(0, "audiodg: 12 more faults".into());
        assert!(Counted::of(&more).is_err_and(|e| e.contains("12 more faults")));
        let mut less = log(&[HOST]);
        less.lines.remove(0);
        assert!(Counted::of(&less).is_err_and(|e| e.contains("its lines tell of 0 and 0")));
        assert!(Counted::of(&Log { lines: Vec::new() }).is_err());
    }

    #[test]
    fn what_is_missing_or_too_short_is_seen() {
        let mut m = Mix::new();
        m.play(0b0111, 10 * PERIOD);
        m.play(0, PERIOD);
        let whole = [m.at[0], m.at[1]];
        let check = |together, whole| explain(&m.heard, &m.loops, &log(&[]), together, whole);
        check(100 * PERIOD, whole).unwrap();
        assert!(check(101 * PERIOD, whole).unwrap_err().contains("at once for 1.0 s only"));
        assert!(check(PERIOD, [whole[0] + 1, whole[1]]).unwrap_err().contains("frames of listen are heard"));
        let silent = vec![[0; 2]; 9_600];
        assert!(explain(&silent, &m.loops, &log(&[]), 0, [0; 2]).unwrap_err().contains("listen is not in the recording"));
    }
}
