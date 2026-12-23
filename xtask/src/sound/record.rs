//! What QEMU recorded: the WAV file read back, and compared exactly with
//! what was played.
//!
//! The guest plays `noise(seed, ..)`; `Recording::compare` finds it in the
//! file and names every frame that is missing, repeated, wrong or not the
//! guest's.
//!
//! ```text
//! let first = rec.compare(0, &noise(1, 48_000));
//! let second = rec.compare(first.end, &noise(2, 48_000));
//! if !first.is_exact() {
//!     return Err(first.to_string());
//! }
//! assert!(rec.silent(first.end..second.start));
//! ```
//!
//! Positions in the file are `usize` and those in the played sequence
//! `u64`; both count frames (one sample for each channel) from 0.

use super::{Card, Do, Log, Opos, Scenario, host_stall};
use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::path::Path;

/// One sample for the left and one for the right channel.
pub type Frame = [i16; 2];

const SILENT: Frame = [0, 0];

// ------------------------------------------------------------- the file ----

/// 16-bit samples, the channels of a frame side by side.
#[derive(Debug, PartialEq)]
pub struct Recording {
    pub channels: usize,
    pub rate: u32,
    pub samples: Vec<i16>,
}

impl Recording {
    pub fn read(path: &Path) -> Result<Recording, String> {
        Self::parse(&crate::read(path)?).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Reads the WAV file QEMU's `wav` back end writes: a header of 44
    /// bytes, then the samples to the end of the file.
    ///
    /// QEMU 11.1 leaves both lengths in the header at 0, also after QMP's
    /// `quit` (tried on both controllers); the samples are then all there,
    /// where a killed QEMU loses up to 4 KiB of them, and even the header
    /// if nothing was played. So a length of 0 means "to the end", and that
    /// QEMU ended well is for the step to see (its exit code).
    fn parse(file: &[u8]) -> Result<Recording, String> {
        const HEADER: usize = 44;
        if file.is_empty() {
            return Err("the recording is empty: QEMU was killed, not ended with `quit`".into());
        }
        let u16_at = |o: usize| u16::from_le_bytes([file[o], file[o + 1]]);
        let u32_at = |o: usize| u32::from_le_bytes([file[o], file[o + 1], file[o + 2], file[o + 3]]);
        if file.len() < HEADER || &file[..4] != b"RIFF" || &file[8..16] != b"WAVEfmt " || &file[36..40] != b"data" {
            return Err("not a WAV file as QEMU writes them".into());
        }
        let (format, channels, rate, bits) = (u16_at(20), usize::from(u16_at(22)), u32_at(24), u16_at(34));
        if format != 1 || bits != 16 || channels == 0 || rate == 0 {
            return Err(format!("format {format} with {channels} channels of {bits} bits at {rate} Hz, not 16-bit PCM"));
        }
        let data = &file[HEADER..];
        let length = match u32_at(40) as usize {
            0 => data.len(),
            n if n <= data.len() => n,
            n => return Err(format!("cut short: {} of {n} bytes of samples", data.len())),
        };
        if !length.is_multiple_of(2 * channels) {
            return Err(format!("{length} bytes of samples end within a frame"));
        }
        Ok(Recording { channels, rate, samples: data[..length].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect() })
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// Frame `i`, which must be in the file: its first two channels, or a
    /// mono file's only one twice.
    pub fn frame(&self, i: usize) -> Frame {
        let f = &self.samples[i * self.channels..][..self.channels];
        [f[0], f[1.min(self.channels - 1)]]
    }

    pub fn is_silent(&self) -> bool {
        self.samples.iter().all(|&s| s == 0)
    }

    /// Whether a range of frames is silent. What lies past the end of the
    /// file counts as silent.
    pub fn silent(&self, range: Range<usize>) -> bool {
        let end = range.end.min(self.frames());
        self.samples[range.start.min(end) * self.channels..end * self.channels].iter().all(|&s| s == 0)
    }

    /// The first frame from which the recording holds exactly the samples
    /// `want` (whole frames), all of them in a row.
    #[allow(dead_code)] // Until the pieces' checks use it.
    pub fn find_exact(&self, want: &[i16]) -> Option<usize> {
        if want.is_empty() || !want.len().is_multiple_of(self.channels) {
            return None;
        }
        self.samples.windows(want.len()).step_by(self.channels).position(|w| w == want)
    }

    /// Finds the frames `want` at or after frame `from` and compares every
    /// one.
    ///
    /// The sequence starts at the first place where 8 frames in a row are
    /// its own, so other sounds may come before it. To be told apart, faults
    /// need a sequence that does not repeat itself: `noise` with another
    /// seed for each playing. Silence inside a sequence is fine. A mono file
    /// has its samples in both channels of a frame.
    pub fn compare(&self, from: usize, want: &[Frame]) -> Report {
        let file = match self.channels {
            2 => Cow::Borrowed(self.samples.as_chunks().0),
            _ => (0..self.frames()).map(|i| self.frame(i)).collect(),
        };
        Walk::new(&file, want, from.min(file.len())).report()
    }
}

// ------------------------------------------------------- the scenarios ----

/// The driver's own tests (`kernel/src/tests/hda.rs`).
const HDA: Opos = Opos::KernelTests(&[
    "hda_outputs",
    "hda_samples_exact",
    "hda_start_stop_start",
    "hda_silence",
    "hda_immediate",
    "hda_ring_wraps",
    "hda_positions",
    "hda_interrupts",
    "hda_jack_report",
]);

pub fn scenarios() -> Vec<Scenario> {
    let hda = |name, card, rate, cmdline| Scenario { card, rate, cmdline, ..Scenario::new(name, HDA, everything_was_heard) };
    vec![
        // OpOS boots beside a sound card nobody plays on.
        Scenario::new("empty", Opos::Shell(&[Do::Type("echo sound-card-idle"), Do::Wait("sound-card-idle"), Do::Rest(500)]), nothing_played),
        hda("ich9-48000", Card::Ich9, 48_000, "opos.sound_rates=48000"),
        hda("ich9-44100", Card::Ich9, 44_100, "opos.sound_rates=44100"),
        hda("intel-48000", Card::Intel, 48_000, "opos.sound_rates=48000"),
        hda("intel-44100", Card::Intel, 44_100, "opos.sound_rates=44100"),
    ]
}

fn nothing_played(r: &Recording, _: &Log) -> Result<Vec<String>, String> {
    if (r.channels, r.rate) != (2, 48_000) {
        return Err(format!("the WAV has {} channels at {} Hz", r.channels, r.rate));
    }
    if !r.is_silent() {
        return Err("sound came out of a machine that played nothing".into());
    }
    Ok(vec![format!("a valid WAV of {} silent frames", r.frames())])
}

/// What the driver's tests play: a sound, one with stops in it, one with a
/// pause in it, and a ring that goes round.
const KINDS: [&str; 4] = ["exact", "stops", "gap", "loop"];

/// Looks up everything the guest says it played, in its order:
/// `OPOS-SOUND card=0 rate=48000 kind=exact seed=7 frames=72000 period=480 ring=7680 stops=`.
/// Each of the [`KINDS`] must be heard without a fault once; the others of
/// its kind may have what a busy host does to them, and nothing else.
fn everything_was_heard(rec: &Recording, log: &Log) -> Result<Vec<String>, String> {
    let (mut from, mut quiet, mut lines, mut clean, mut stalled) = (0, true, Vec::new(), Vec::new(), Vec::new());
    for line in log.lines.iter().filter_map(|l| l.split_once("OPOS-SOUND ")).map(|(_, l)| l) {
        let number = |key| crate::parse_kv(line, key).ok_or(format!("no {key} in {line:?}"));
        let (seed, frames, period, ring) = (number("seed")?, number("frames")?, number("period")?, number("ring")?);
        let word = |key| line.split_whitespace().find_map(|w| w.strip_prefix(key)).unwrap_or("");
        let kind = word("kind=");
        let stops: Vec<u64> = word("stops=").split(',').filter_map(|s| s.parse().ok()).collect();
        let mut want = noise(seed, if kind == "loop" { ring } else { frames } as usize);
        match kind {
            "exact" | "stops" => {}
            "gap" => want[4_800..19_200].fill(SILENT),
            "loop" => want = want.iter().copied().cycle().take(frames as usize).collect(),
            _ => return Err(format!("what is {line:?}?")),
        }
        let mut report = rec.compare(from, &want);
        // Such a ring is heard until the card is stopped, a little later.
        if kind == "loop" {
            report.faults.retain(|d| d.frame < report.start + frames as usize);
        }
        let verdict = if kind == "loop" { judge_ring(&report) } else { judge(&report, &stops, period) };
        if verdict == Verdict::Wrong {
            return Err(format!("{kind}: {report}"));
        }
        if quiet && !rec.silent(from..report.start) {
            return Err(format!("{kind}: something was heard before it, in frames {from}..{}", report.start));
        }
        if verdict == Verdict::Clean { &mut clean } else { &mut stalled }.push(kind);
        lines.push(format!("{kind}: {report}{}", if verdict == Verdict::Clean { "" } else { " (the host stalled)" }));
        from = report.end;
        quiet = kind != "loop";
    }
    if let Some(kind) = KINDS.iter().find(|kind| !clean.contains(kind) && !stalled.contains(kind)) {
        return Err(format!("the tests played no {kind:?}"));
    }
    match stalled.iter().find(|kind| !clean.contains(kind)) {
        Some(_) => Err(host_stall(&lines.join("; "))),
        None => Ok(lines),
    }
}

/// Frames of the 128 bytes at whose multiples the engine can start.
const BLOCK: u64 = 32;
/// Frames QEMU's codec holds at most (8 KiB).
const HELD: u64 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Everything was heard, but for what a stop costs.
    Clean,
    /// So it was, but for what a host that stood still does to QEMU's card.
    Stalled,
    Wrong,
}

/// Judges how a sequence was heard that a ring with periods of `period`
/// frames played, and that stood still at the positions `stops`.
///
/// A stop costs the frames the codec held then, and those up to the block at
/// which the engine starts again; from exactly there on every frame must be
/// in the file. A host that stood still shows in three ways (seen in QEMU
/// 11.1's recordings), and in no other:
///
/// * silence, with nothing lost: QEMU itself stood still;
/// * exactly `HELD` frames lost: the codec's buffer filled up and was
///   thrown away;
/// * old frames again after the last one of a period: the controller waits
///   there until the interrupt was handled, and the codec meanwhile plays
///   what its buffer had before.
fn judge(report: &Report, stops: &[u64], period: u64) -> Verdict {
    let mut verdict = Verdict::Clean;
    // Frames missing so far, and frames too many: they give the frame that
    // is due at each fault.
    let (mut lost, mut added) = (0, 0);
    for d in &report.faults {
        let due = (d.frame - report.start) as u64 + lost - added;
        match d.fault {
            Fault::Missing { at, count } => {
                lost += count;
                if count >= HELD + BLOCK || !stops.iter().any(|s| s.next_multiple_of(BLOCK) == at + count) {
                    if count != HELD {
                        return Verdict::Wrong;
                    }
                    verdict = Verdict::Stalled;
                }
            }
            Fault::Silence { count, .. } => {
                added += count;
                verdict = Verdict::Stalled;
            }
            Fault::Repeated { count, .. } if due.is_multiple_of(period) => {
                added += count;
                verdict = Verdict::Stalled;
            }
            _ => return Verdict::Wrong,
        }
    }
    verdict
}

/// Judges how a ring was heard that goes round with the same frames. What
/// was lost and what came again cannot be told apart in it, so any fault in
/// which all frames are the ring's own may be the host's.
fn judge_ring(report: &Report) -> Verdict {
    match report.faults.iter().any(|d| matches!(d.fault, Fault::Wrong { .. } | Fault::Extra { .. })) {
        _ if report.is_exact() => Verdict::Clean,
        true => Verdict::Wrong,
        false => Verdict::Stalled,
    }
}

// ---------------------------------------------------------------- noise ----

/// The samples of the exact tests (ARCHITECTURE.md, `opos-audio`'s
/// `measure::noise`), left and right in turn: xorshift64* from `seed`, of
/// which 0 is taken for 1. The guest's tests hold a copy.
pub fn noise(seed: u64, frames: usize) -> Vec<Frame> {
    let mut x = seed.max(1);
    let mut next = || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16
    };
    (0..frames).map(|_| [next(), next()]).collect()
}

// ----------------------------------------------------------- the report ----

/// One way in which the file differs from what was played. `at` is a frame
/// of the played sequence, `count` a number of frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Played frames that did not reach the file where they belong. (Should
    /// they come later, they are `Repeated` there.)
    Missing { at: u64, count: u64 },
    /// The file jumps back: the frames from `at` are heard again.
    Repeated { at: u64, count: u64 },
    /// Zeros inserted before frame `at`. Zeros in the place of frames are
    /// this and `Missing`.
    Silence { at: u64, count: u64 },
    /// Other samples in the place of the frames from `at`.
    Wrong { at: u64, count: u64 },
    /// Samples that were never played, inserted before frame `at`.
    Extra { at: u64, count: u64 },
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Fault::Missing { at, count } => write!(f, "{count} missing from {at}"),
            Fault::Repeated { at, count } => write!(f, "{count} repeated from {at}"),
            Fault::Silence { at, count } => write!(f, "{count} of silence before {at}"),
            Fault::Wrong { at, count } => write!(f, "{count} wrong from {at}"),
            Fault::Extra { at, count } => write!(f, "{count} never played before {at}"),
        }
    }
}

/// A fault and the frame of the file where it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    pub frame: usize,
    pub fault: Fault,
}

/// What `Recording::compare` found. The faults explain the file completely:
/// between them, `start..end` holds the played frames in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The file's first frame that belongs to the sequence.
    pub start: usize,
    /// The file's first frame after the sequence: the next search starts here.
    pub end: usize,
    /// Frames that were played.
    pub played: u64,
    /// Frames heard in their order. Those missing and wrong make up the rest.
    pub matched: u64,
    /// The differences in the file's order.
    pub faults: Vec<Difference>,
}

impl Report {
    /// Whether every played frame is in the file, in order, with nothing between.
    pub fn is_exact(&self) -> bool {
        self.faults.is_empty()
    }
}

impl fmt::Display for Report {
    /// One line; of many faults the first six.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const SHOWN: usize = 6;
        let Report { start, played, matched, .. } = self;
        if self.is_exact() {
            return write!(f, "{played} of {played} frames exact from frame {start}");
        }
        write!(f, "{matched} of {played} frames heard from frame {start}")?;
        for (i, d) in self.faults.iter().take(SHOWN).enumerate() {
            write!(f, "{}{} (file {})", if i == 0 { ": " } else { ", " }, d.fault, d.frame)?;
        }
        if self.faults.len() > SHOWN {
            write!(f, " and {} more", self.faults.len() - SHOWN)?;
        }
        Ok(())
    }
}

// ------------------------------------------------------- the comparison ----

/// Frames in a row that say where in the sequence the file is.
const WINDOW: usize = 8;
/// Zeros in a row inside other wrong samples that count as silence (fewer
/// are a wave's own crossings).
const QUIET: usize = 4;
/// Zeros in a row that end a stretch of sound at the ends of a sequence.
const PAUSE: usize = 8;
/// How far around the ends, and back from the present, pieces shorter than
/// `WINDOW` are looked for: beyond any sound buffer's length in use.
const NEAR: usize = 16384;

fn is_sound(f: &Frame) -> bool {
    *f != SILENT
}

fn key(f: Frame) -> u32 {
    u32::from(f[0] as u16) | u32::from(f[1] as u16) << 16
}

/// How many frames two stretches have in common from their starts.
fn common(a: &[Frame], b: &[Frame]) -> usize {
    a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()))
}

fn zeros(frames: &[Frame]) -> usize {
    frames.iter().position(is_sound).unwrap_or(frames.len())
}

/// The length of the sound at the start of `frames`: up to `quiet` zeros in
/// a row, or up to zeros that last to the end.
fn sound(frames: &[Frame], quiet: usize) -> usize {
    let mut n = 0;
    loop {
        n += frames[n..].iter().position(|f| !is_sound(f)).unwrap_or(frames.len() - n);
        let z = zeros(&frames[n..]);
        if z >= quiet || n + z == frames.len() {
            return n;
        }
        n += z;
    }
}

/// Hashes of the windows of `frames`, each from the one before.
struct Rolling {
    size: usize,
    hash: u64,
    /// The weight of the frame that leaves the window.
    leaving: u64,
}

impl Rolling {
    const BASE: u64 = 0x9E37_79B9_7F4A_7C15;

    /// Starts with the window at the start of `frames`.
    fn new(frames: &[Frame], size: usize) -> Rolling {
        let hash = frames[..size].iter().fold(0u64, |h, &f| h.wrapping_mul(Self::BASE).wrapping_add(u64::from(key(f))));
        Rolling { size, hash, leaving: Self::BASE.wrapping_pow(size as u32) }
    }

    /// Goes from the window at `at` to the next one, if there is one.
    fn step(&mut self, frames: &[Frame], at: usize) {
        if let Some(&new) = frames.get(at + self.size) {
            let old = u64::from(key(frames[at])).wrapping_mul(self.leaving);
            self.hash = self.hash.wrapping_mul(Self::BASE).wrapping_add(u64::from(key(new))).wrapping_sub(old);
        }
    }
}

/// Where in the sequence each window occurs: positions sorted by a hash of
/// the window and then by place. Silent windows (hash 0) say nothing about
/// the place and are left out.
struct Index {
    size: usize,
    shift: u32,
    /// Bucket `b` is `places[starts[b]..starts[b + 1]]`.
    starts: Vec<u32>,
    places: Vec<u32>,
}

impl Index {
    fn new(want: &[Frame]) -> Index {
        let size = WINDOW.min(want.len());
        let windows = want.len() - size + 1;
        let bits = windows.next_power_of_two().trailing_zeros().max(1);
        let mut index = Index { size, shift: 64 - bits, starts: vec![0; (1 << bits) + 1], places: Vec::new() };
        const NONE: u32 = u32::MAX;
        let mut roll = Rolling::new(want, size);
        let mut buckets = Vec::with_capacity(windows);
        for at in 0..windows {
            buckets.push(if roll.hash != 0 { index.bucket(roll.hash) as u32 } else { NONE });
            roll.step(want, at);
        }
        // Counted first, then each bucket is filled from its end.
        for &b in buckets.iter().filter(|&&b| b != NONE) {
            index.starts[b as usize] += 1;
        }
        let mut sum = 0;
        for s in &mut index.starts {
            sum += *s;
            *s = sum;
        }
        index.places = vec![0; sum as usize];
        for (at, &b) in buckets.iter().enumerate().rev().filter(|&(_, &b)| b != NONE) {
            index.starts[b as usize] -= 1;
            index.places[index.starts[b as usize] as usize] = at as u32;
        }
        index
    }

    fn bucket(&self, hash: u64) -> usize {
        ((hash ^ (hash >> 32)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> self.shift) as usize
    }

    /// Where `window` occurs in the sequence: at one of the `likely` places,
    /// otherwise the occurrence nearest to `near`.
    fn find(&self, want: &[Frame], window: &[Frame], hash: u64, likely: [usize; 2], near: usize) -> Option<usize> {
        let b = self.bucket(hash);
        let places = &self.places[self.starts[b] as usize..self.starts[b + 1] as usize];
        if places.is_empty() {
            return None;
        }
        if let Some(&at) = likely.iter().find(|&&at| want.get(at..at + self.size) == Some(window)) {
            return Some(at);
        }
        // Of a sequence that repeats itself only the nearest places are
        // tried, so that no bucket costs much.
        const TRIED: usize = 32;
        let is_here = |at: &usize| want[*at] == window[0] && want[*at..*at + self.size] == *window;
        let middle = places.partition_point(|&at| (at as usize) < near);
        let after = places[middle..].iter().take(TRIED).map(|&at| at as usize).find(is_here);
        let before = places[..middle].iter().rev().take(TRIED).map(|&at| at as usize).find(is_here);
        match (before, after) {
            (Some(b), Some(a)) => Some(if near - b < a - near { b } else { a }),
            (b, a) => b.or(a),
        }
    }
}

/// `len` frames of the file from `file` that are those of the sequence from `at`.
#[derive(Clone, Copy, Debug)]
struct Piece {
    file: usize,
    at: usize,
    len: usize,
}

/// The walk through the file and the sequence.
struct Walk<'a> {
    file: &'a [Frame],
    want: &'a [Frame],
    from: usize,
    /// Frames of the sequence before the first that is not silent.
    lead: usize,
    /// Made at the first fault that needs it.
    index: Option<Index>,
    /// Where another playing of the same sequence starts, or the file's end.
    limit: usize,
    /// No window of the sequence occurs any more before `limit`.
    exhausted: bool,
    /// The next frame of the sequence that was not dealt with yet.
    due: usize,
    /// How often `heard_before` may still search, so that thousands of
    /// faults do not take minutes.
    searches: usize,
    matched: usize,
    faults: Vec<Difference>,
}

impl<'a> Walk<'a> {
    fn new(file: &'a [Frame], want: &'a [Frame], from: usize) -> Walk<'a> {
        assert!(want.len() < u32::MAX as usize, "a sequence of {} frames", want.len());
        let lead = zeros(want);
        // With nothing but silence to look for, there is nothing to find.
        let exhausted = lead == want.len();
        Walk { file, want, from, lead, index: None, limit: file.len(), exhausted, due: 0, searches: 4000, matched: 0, faults: Vec::new() }
    }

    fn report(mut self) -> Report {
        let (start, mut f, mut at) = self.begin();
        loop {
            let n = common(&self.file[f..self.limit], &self.want[at..]);
            self.piece(Piece { file: f, at, len: n });
            f += n;
            at += n;
            if self.due == self.want.len() {
                // All was heard; a card that was not stopped in time goes on
                // with old frames.
                match self.echo(f) {
                    Some(e) => at = e,
                    None => break,
                }
            } else {
                match self.resume(f, at) {
                    Some((next, e)) => {
                        self.gap(f, next, e);
                        (f, at) = (next, e);
                    }
                    None => break,
                }
            }
        }
        // The rest did not come: other samples right here stand in its
        // place, but nothing that follows a silence.
        let left = self.want.len() - self.due;
        let wrong = sound(&self.file[f..self.limit.min(f + left)], QUIET);
        self.gap(f, f + wrong, self.due + wrong);
        self.gap(f + wrong, f + wrong, self.want.len());
        Report { start, end: f + wrong, played: self.want.len() as u64, matched: self.matched as u64, faults: self.faults }
    }

    /// Finds the start of the sequence: its first frame in the file, and
    /// where to walk on from in the file and in the sequence.
    fn begin(&mut self) -> (usize, usize, usize) {
        let (file, want) = (self.file, self.want);
        if self.exhausted {
            return (self.from, self.from, 0);
        }
        let first = self.from + zeros(&file[self.from..]);
        let head = &want[self.lead..want.len().min(self.lead + WINDOW)];
        let anchor = if file[first..].starts_with(head) { None } else { self.anchor(first, 0) };
        let Some((mut f, mut at)) = anchor else {
            // It starts with the first sound, after as much of the silence it
            // begins with as there is.
            if first == file.len() {
                return (self.from, self.from, 0);
            }
            let quiet = self.lead.min(first - self.from);
            self.gap(first - quiet, first - quiet, self.lead - quiet);
            return (first - quiet, first - quiet, self.lead - quiet);
        };
        // Pieces too short for a window may come before.
        let mut pieces = vec![Piece { file: f, at, len: 0 }];
        for _ in 0..64 {
            if at == 0 {
                break;
            }
            let mut end = f;
            while end > self.from && !is_sound(&file[end - 1]) {
                end -= 1;
            }
            let (mut start, mut quiet) = (end, 0);
            while start > self.from && end - start < NEAR.min(at + NEAR / 4) && quiet < PAUSE {
                start -= 1;
                quiet = if is_sound(&file[start]) { 0 } else { quiet + 1 };
            }
            let found = short_pieces(file, start..end, want, 0..want.len().min(at + WINDOW), 1);
            let Some(p) = found.first() else { break };
            (f, at) = (p.file, p.at);
            pieces.splice(0..0, found);
        }
        // Sound right before that is not the sequence's stands in the place
        // of its first frames.
        let wrong = file[self.from..f].iter().rev().take(at).take_while(|f| is_sound(f)).count();
        let start = f - wrong;
        self.gap(start, start, at - wrong);
        let mut here = start;
        for p in pieces {
            self.gap(here, p.file, p.at);
            self.piece(p);
            here = p.file + p.len;
            at = p.at + p.len;
        }
        (start, here, at)
    }

    /// The first place in the file from `f` on where a whole window is the
    /// sequence's, and where in the sequence that is, if the frame at `f`
    /// should have been `at`.
    fn anchor(&mut self, f: usize, at: usize) -> Option<(usize, usize)> {
        let (file, want, due) = (self.file, self.want, self.due);
        let index = self.index.get_or_insert_with(|| Index::new(want));
        let size = index.size;
        if f + size > file.len() {
            return None;
        }
        let mut roll = Rolling::new(&file[f..], size);
        for i in f..=file.len() - size {
            if roll.hash != 0
                && let Some(mut e) = index.find(want, &file[i..i + size], roll.hash, [at + (i - f), due], due)
            {
                // Silence before it that the index knows nothing of.
                let (mut i, floor) = (i, if e >= due { due } else { 0 });
                while i > f && e > floor && file[i - 1] == want[e - 1] {
                    i -= 1;
                    e -= 1;
                }
                return Some((i, e));
            }
            roll.step(file, i);
        }
        None
    }

    /// Where the sequence goes on after a fault at `f` in the file, `at`
    /// being the frame that should have been there.
    fn resume(&mut self, f: usize, at: usize) -> Option<(usize, usize)> {
        let (file, want) = (&self.file[..self.limit], self.want);
        if f == file.len() {
            return None;
        }
        // The usual cases need no index: a few frames changed in their place,
        let same = |k: &usize| file.get(f + k).is_some_and(|x| is_sound(x) && want.get(at + k) == Some(x));
        if (1..=WINDOW).filter(same).count() >= WINDOW / 2 {
            return (1..=WINDOW).find(same).map(|k| (f + k, at + k));
        }
        // or silence between frames or in their place.
        let quiet = zeros(&file[f..]);
        if quiet > 0 {
            for e in [self.due, self.due + quiet] {
                let next = &want[e.min(want.len())..want.len().min(e + WINDOW)];
                if !next.is_empty() && file[f + quiet..].starts_with(next) {
                    return Some((f + quiet, e));
                }
            }
        }
        if !self.exhausted {
            match self.anchor(f, at) {
                // Its beginning is another playing, unless it follows
                // directly: then the card went back to it.
                Some((next, e)) if e <= self.lead && self.due > self.lead && (next > f || !is_sound(&file[f - 1])) => self.limit = next,
                None => {}
                found => return found,
            }
            self.exhausted = true;
        }
        // Only pieces shorter than a window can follow.
        let file = &self.file[..self.limit];
        let start = f + zeros(&file[f..]);
        let end = file.len().min(start + NEAR.min(want.len() - self.due + NEAR / 4));
        let end = start + sound(&file[start..end], PAUSE);
        let (near, last) = (self.due..want.len().min(self.due + NEAR), self.due.max(want.len().saturating_sub(NEAR))..want.len());
        let found = [last, near].into_iter().find_map(|at| short_pieces(file, start..end, want, at, 1).pop());
        found.map(|p| (p.file, p.at))
    }

    /// Frames of the sequence that are heard again right after its end, at `f`.
    fn echo(&mut self, f: usize) -> Option<usize> {
        let file = self.file;
        let len = sound(&file[f..file.len().min(f + WINDOW)], 1);
        let at = if len == WINDOW {
            let here = &file[f..f + WINDOW];
            let index = self.index.get_or_insert_with(|| Index::new(self.want));
            if index.size < WINDOW {
                return None;
            }
            index.find(self.want, here, Rolling::new(here, WINDOW).hash, [usize::MAX - WINDOW; 2], self.want.len())
        } else {
            self.heard_before(&file[f..f + len]).filter(|&(_, n)| n == len).map(|(at, _)| at)
        };
        // Its beginning is another playing.
        at.filter(|&at| at > self.lead)
    }

    /// The longest start of `frames` among the last `NEAR` frames that were
    /// due, and its length: two frames or more, or the very last one again.
    fn heard_before(&mut self, frames: &[Frame]) -> Option<(usize, usize)> {
        let stutter = frames.first().is_some_and(|f| self.due > 0 && self.want[self.due - 1] == *f).then(|| (self.due - 1, 1));
        if frames.len() < 2 || self.searches == 0 {
            return stutter;
        }
        self.searches -= 1;
        let past = self.due.saturating_sub(NEAR)..self.due;
        let mut best = stutter;
        for at in past.clone().rev() {
            if self.want[at] == frames[0] {
                let n = common(&self.want[at..past.end], frames);
                if n >= 2 && best.is_none_or(|(_, b)| n > b) {
                    best = Some((at, n));
                }
            }
        }
        best
    }

    /// Notes a fault, together with the one before if it only goes on.
    fn fault(&mut self, frame: usize, fault: Fault) {
        use Fault::*;
        let (Missing { count: new, .. } | Repeated { count: new, .. } | Silence { count: new, .. } | Wrong { count: new, .. } | Extra { count: new, .. }) = fault;
        if new == 0 {
            return;
        }
        if let Some(last) = self.faults.last_mut() {
            let follows = |count: &u64| last.frame + *count as usize == frame;
            match (&mut last.fault, fault) {
                (Missing { at, count }, Missing { at: next, .. }) if last.frame == frame && *at + *count == next => return *count += new,
                (Wrong { at, count }, Wrong { at: next, .. }) if follows(count) && *at + *count == next => return *count += new,
                (Repeated { at, count }, Repeated { at: next, .. }) if follows(count) && *at + *count == next => return *count += new,
                (Extra { at, count }, Extra { at: next, .. }) if follows(count) && *at == next => return *count += new,
                _ => {}
            }
        }
        self.faults.push(Difference { frame, fault });
    }

    /// Notes frames that are the sequence's: again, up to the one due, and
    /// from there on as they should be.
    fn piece(&mut self, p: Piece) {
        let again = p.len.min(self.due.saturating_sub(p.at));
        self.fault(p.file, Fault::Repeated { at: p.at as u64, count: again as u64 });
        self.matched += p.len - again;
        self.due = self.due.max(p.at + p.len);
    }

    /// Explains the file's frames `f..end`, after which the sequence goes on
    /// with frame `at`.
    fn gap(&mut self, mut f: usize, end: usize, at: usize) {
        let to = at.max(self.due);
        // Frames from `to` on may be there too, if the file goes back to it.
        let last = self.want.len().min(to + WINDOW);
        let least = if to > self.due { 1 } else { 2 };
        // Of long stretches only the ends are searched: a piece that is not
        // near either end is longer than a window, or there by chance.
        let mut ranges = vec![(f..end, self.due..last)];
        if (end - f).min(last - self.due) > NEAR {
            ranges = vec![(f..f + NEAR / 2, self.due..self.due + NEAR / 2), (end - NEAR / 2..end, last - NEAR / 2..last)];
        }
        for (file, want) in ranges {
            for p in short_pieces(self.file, file, self.want, want, least) {
                self.fill(f, p.file, p.at);
                self.piece(p);
                f = p.file + p.len;
            }
        }
        self.fill(f, end, to);
    }

    /// Explains the file's frames `f..end`, in which no piece of what is due
    /// was found, and passes over the sequence up to `to`.
    fn fill(&mut self, mut f: usize, end: usize, to: usize) {
        let to = to.max(self.due);
        enum Part {
            Quiet(usize),
            Again(usize, usize),
            Other(usize),
        }
        let file = self.file;
        let (mut parts, mut others, mut i) = (Vec::new(), 0, f);
        while i < end {
            let quiet = zeros(&file[i..end]);
            if quiet > 0 {
                parts.push(Part::Quiet(quiet));
                i += quiet;
                continue;
            }
            let len = sound(&file[i..end], QUIET);
            let mut k = 0;
            while k < len {
                // Longer pieces of the past were found through the index.
                match if len <= 4 * WINDOW { self.heard_before(&file[i + k..i + len]) } else { None } {
                    Some((at, n)) => {
                        parts.push(Part::Again(at, n));
                        k += n;
                    }
                    None => {
                        let n = if len <= 4 * WINDOW { 1 } else { len };
                        parts.push(Part::Other(n));
                        others += n;
                        k += n;
                    }
                }
            }
            i += len;
        }
        // Other samples stand in the place of as many frames as there are,
        // and silence in the place of the rest.
        let mut lost = (to - self.due).saturating_sub(others);
        for part in parts {
            let due = self.due as u64;
            match part {
                Part::Quiet(n) => {
                    self.fault(f, Fault::Silence { at: due, count: n as u64 });
                    f += n;
                    let missing = n.min(lost);
                    self.fault(f, Fault::Missing { at: due, count: missing as u64 });
                    self.due += missing;
                    lost -= missing;
                }
                Part::Again(at, n) => {
                    self.fault(f, Fault::Repeated { at: at as u64, count: n as u64 });
                    f += n;
                }
                Part::Other(n) => {
                    let (wrong, next) = (f + n.min(to - self.due - lost), f + n);
                    while f < wrong {
                        // A frame may still be right where it is, if it
                        // comes more than once.
                        let right = common(&file[f..wrong], &self.want[self.due..]);
                        self.piece(Piece { file: f, at: self.due, len: right });
                        f += right;
                        let other = file[f..wrong].iter().zip(&self.want[self.due..]).take_while(|(a, b)| a != b).count();
                        self.fault(f, Fault::Wrong { at: self.due as u64, count: other as u64 });
                        self.due += other;
                        f += other;
                    }
                    self.fault(f, Fault::Extra { at: self.due as u64, count: (next - f) as u64 });
                    f = next;
                }
            }
        }
        self.fault(f, Fault::Missing { at: self.due as u64, count: (to - self.due) as u64 });
        self.due = to;
    }
}

/// Pieces of the sequence's range `at` in the file's range `f`, in order in
/// both, however short: found through the frames that occur exactly once in
/// each, of which the longest rising series counts (as in "patience diff").
/// Pieces have `least` frames or more, or 2 among so many that a single one
/// can be the same by chance.
fn short_pieces(file: &[Frame], f: Range<usize>, want: &[Frame], at: Range<usize>, least: usize) -> Vec<Piece> {
    if f.is_empty() || at.is_empty() {
        return Vec::new();
    }
    // The shorter range is sorted, the longer one looked up in it, most of it
    // stopped by a table of the hashes that occur.
    let swap = f.len() > at.len();
    let (few, many) = if swap { (&want[at.clone()], &file[f.clone()]) } else { (&file[f.clone()], &want[at.clone()]) };
    let mut keys: Vec<(u32, usize)> = few.iter().enumerate().filter(|(_, x)| is_sound(x)).map(|(i, &x)| (key(x), i)).collect();
    keys.sort_unstable();
    let bits = (8 * few.len()).next_power_of_two().trailing_zeros().min(20);
    let slot = |k: u32| (k.wrapping_mul(0x9E37_79B1) >> (32 - bits)) as usize;
    let mut known = vec![false; 1 << bits];
    for &(k, _) in &keys {
        known[slot(k)] = true;
    }
    // For each key how often the longer range has it, and where last.
    let mut seen = vec![(0u32, 0usize); keys.len()];
    for (j, &x) in many.iter().enumerate() {
        let k = key(x);
        if known[slot(k)] {
            let n = keys.partition_point(|e| e.0 < k);
            if keys.get(n).is_some_and(|e| e.0 == k) {
                seen[n] = (seen[n].0 + 1, j);
            }
        }
    }
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (n, &(k, i)) in keys.iter().enumerate() {
        let once = (n == 0 || keys[n - 1].0 != k) && keys.get(n + 1).is_none_or(|e| e.0 != k);
        if once && seen[n].0 == 1 {
            let (i, j) = if swap { (seen[n].1, i) } else { (i, seen[n].1) };
            pairs.push((f.start + i, at.start + j));
        }
    }
    pairs.sort_unstable();
    // The longest rising series: `ends[n]` is the pair with the lowest place
    // that ends a series of n + 1.
    let (mut ends, mut previous): (Vec<usize>, Vec<Option<usize>>) = (Vec::new(), Vec::with_capacity(pairs.len()));
    for (i, p) in pairs.iter().enumerate() {
        let n = ends.partition_point(|&e| pairs[e].1 < p.1);
        previous.push(n.checked_sub(1).map(|n| ends[n]));
        if n == ends.len() {
            ends.push(i);
        } else {
            ends[n] = i;
        }
    }
    let mut series = Vec::new();
    let mut next = ends.last().copied();
    while let Some(i) = next {
        series.push(pairs[i]);
        next = previous[i];
    }
    let least = if f.len().saturating_mul(at.len()) > 1 << 20 { 2 } else { least };
    let mut pieces: Vec<Piece> = Vec::new();
    let (mut f0, mut at0) = (f.start, at.start);
    for &(i, j) in series.iter().rev() {
        if i < f0 || j < at0 {
            continue; // in the piece before
        }
        let back = (0..(i - f0).min(j - at0)).take_while(|k| file[i - 1 - k] == want[j - 1 - k]).count();
        let len = back + common(&file[i..f.end], &want[j..at.end]);
        if len >= least {
            pieces.push(Piece { file: i - back, at: j - back, len });
            (f0, at0) = (i - back + len, j - back + len);
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::Fault::*;
    use super::*;
    use std::time::Instant;

    /// A file as QEMU writes it, with `length` in its header.
    fn wav(samples: &[i16], length: u32) -> Vec<u8> {
        let mut f = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
        f.extend(48_000u32.to_le_bytes());
        f.extend(192_000u32.to_le_bytes());
        f.extend(b"\x04\0\x10\0data");
        f.extend(length.to_le_bytes());
        f.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        f
    }

    fn stereo(frames: &[Frame]) -> Recording {
        Recording { channels: 2, rate: 48_000, samples: frames.as_flattened().to_vec() }
    }

    fn compare(file: &[Frame], from: usize, want: &[Frame]) -> Report {
        let r = stereo(file).compare(from, want);
        explains(&r, file, want);
        r
    }

    /// Checks that the sequence with the report's faults applied is the file,
    /// and that the report's numbers add up.
    fn explains(r: &Report, file: &[Frame], want: &[Frame]) {
        let (mut made, mut due, mut lost) = (Vec::new(), 0, 0);
        for d in &r.faults {
            let exact = d.frame - r.start - made.len();
            made.extend_from_slice(&want[due..due + exact]);
            due += exact;
            match d.fault {
                Missing { at, count } => {
                    assert_eq!(at, due as u64, "{r}");
                    due += count as usize;
                    lost += count;
                }
                Repeated { at, count } => {
                    assert!(at + count <= due as u64, "{r}");
                    made.extend_from_slice(&want[at as usize..(at + count) as usize]);
                }
                Silence { at, count } => {
                    assert_eq!(at, due as u64, "{r}");
                    made.extend(vec![SILENT; count as usize]);
                }
                Wrong { at, count } => {
                    assert_eq!(at, due as u64, "{r}");
                    let there = &file[d.frame..d.frame + count as usize];
                    assert!(there.iter().zip(&want[due..]).all(|(a, b)| a != b), "right frames called wrong: {r}");
                    made.extend_from_slice(there);
                    due += count as usize;
                    lost += count;
                }
                Extra { at, count } => {
                    assert_eq!(at, due as u64, "{r}");
                    made.extend_from_slice(&file[d.frame..d.frame + count as usize]);
                }
            }
        }
        made.extend_from_slice(&want[due..]);
        assert!(made == file[r.start..r.end], "the faults do not give the file: {r}");
        assert_eq!((r.matched + lost, r.played), (want.len() as u64, want.len() as u64), "{r}");
    }

    fn faults(r: &Report) -> Vec<Fault> {
        r.faults.iter().map(|d| d.fault).collect()
    }

    /// Seeded random numbers below `n`.
    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (self.0 >> 33) as usize % n
        }
    }

    #[test]
    fn qemus_files_are_read() {
        let samples = [1, -2, 300, -32768];
        let want = Recording { channels: 2, rate: 48_000, samples: samples.to_vec() };
        // With no length in the header, and with one.
        assert_eq!(Recording::parse(&wav(&samples, 0)).unwrap(), want);
        assert_eq!(Recording::parse(&wav(&samples, 8)).unwrap(), want);
        assert_eq!(Recording::parse(&wav(&samples, 4)).unwrap().samples, [1, -2]);
        assert_eq!((want.frame(0), want.frame(1)), ([1, -2], [300, -32768]));
        let mono = Recording { channels: 1, ..want };
        assert_eq!((mono.frames(), mono.frame(2)), (4, [300, 300]));
        let nothing = Recording::parse(&wav(&[], 0)).unwrap();
        assert!(nothing.is_silent() && nothing.frames() == 0);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = wav(&[1, 2, 3, 4], 0);
        for cut in 0..44 {
            assert!(Recording::parse(&good[..cut]).is_err(), "{cut} bytes were read");
        }
        assert!(Recording::parse(&good[..46]).unwrap_err().contains("within a frame"));
        assert!(Recording::parse(&wav(&[1, 2], 8)).unwrap_err().contains("cut short"));
        let mut float = good.clone();
        float[20] = 3;
        assert!(Recording::parse(&float).unwrap_err().contains("not 16-bit PCM"));
        // Hostile bytes give an error or whole frames, never a panic.
        let mut random = Random(0);
        for _ in 0..20_000 {
            let mut bad = good.clone();
            for _ in 0..=random.below(4) {
                bad[random.below(good.len())] = random.below(256) as u8;
            }
            bad.truncate(good.len() - random.below(12));
            if let Ok(r) = Recording::parse(&bad) {
                assert_eq!(r.frames() * r.channels, r.samples.len());
                r.compare(0, &noise(1, 2));
            }
        }
    }

    #[test]
    fn samples_are_found_on_whole_frames() {
        let r = Recording { channels: 2, rate: 48_000, samples: vec![0, 0, 0, 5, 6, 7, 8, 9] };
        assert_eq!(r.find_exact(&[6, 7, 8, 9]), Some(2));
        assert_eq!(r.find_exact(&[5, 6]), None, "found across two frames");
        assert_eq!(r.find_exact(&[6, 7, 8, 8]), None);
        assert_eq!(r.find_exact(&[]), None);
        assert_eq!(r.find_exact(&[0; 10]), None);
    }

    #[test]
    fn silence_is_told_from_sound() {
        let r = stereo(&[SILENT, SILENT, [0, 1], SILENT, SILENT]);
        assert!(r.silent(0..2) && r.silent(3..5) && r.silent(3..100) && r.silent(9..12) && r.silent(2..2));
        assert!(!r.silent(0..3) && !r.silent(2..100) && !r.is_silent());
    }

    #[test]
    fn noise_has_these_values() {
        // Worked out from the formula by other means; the guest's tests, the
        // C programs and `opos-audio` have the same.
        assert_eq!(noise(1, 4), [[18404, -21553], [-17967, 19892], [3681, -14233], [-12206, -21391]]);
        assert_eq!(noise(7, 2), [[-11781, -4700], [5855, 7053]]);
        assert_eq!(noise(0x201, 2), [[-19333, 18280], [27015, -22331]]);
        assert_eq!(noise(1, 1_000)[999], [21831, -32163]);
        assert_eq!(noise(0, 9), noise(1, 9));
        assert!(noise(3, 200_000).iter().all(is_sound));
    }

    #[test]
    fn a_perfect_recording_is_exact() {
        let want = noise(1, 5000);
        for (before, after) in [(0, 0), (1, 0), (1024, 0), (0, 7), (777, 4096)] {
            let file = [vec![SILENT; before], want.clone(), vec![SILENT; after]].concat();
            let r = compare(&file, 0, &want);
            assert_eq!((r.start, r.end, r.matched, r.is_exact()), (before, before + 5000, 5000, true));
            assert_eq!(r.to_string(), format!("5000 of 5000 frames exact from frame {before}"));
        }
        // Short sequences, none at all, and one channel.
        for n in 0..12 {
            let r = compare(&[&[SILENT; 5], &want[..n], &[SILENT; 5]].concat(), 0, &want[..n]);
            assert!(r.is_exact() && r.matched == n as u64, "{n}: {r}");
        }
        let mono = Recording { channels: 1, rate: 48_000, samples: want.iter().map(|f| f[0]).collect() };
        assert!(mono.compare(0, &want.iter().map(|f| [f[0]; 2]).collect::<Vec<_>>()).is_exact());
    }

    #[test]
    fn each_fault_is_named_wherever_it_is() {
        let want = noise(2, 3000);
        let other = noise(99, 3000);
        for n in [1usize, 2, 7, 8, 9, 480] {
            let count = n as u64;
            for at in [0, 1, 5, 8, 1500, 2990 - n, 3000 - n - 1, 3000 - n] {
                let (a, all) = (at as u64, 3000);
                let around = |inner: &[Frame], next: usize| [&[SILENT; 100][..], &want[..at], inner, &want[next..], &[SILENT; 100]].concat();
                let r = compare(&around(&[], at + n), 0, &want);
                assert_eq!(faults(&r), [Missing { at: a, count }], "{r}");
                let r = compare(&around(&other[..n], at + n), 0, &want);
                assert_eq!(faults(&r), [Wrong { at: a, count }], "{r}");
                assert_eq!((r.start, r.end), (100, 3100));
                // Zeros before the first frame are not the sequence's.
                if at > 0 {
                    let r = compare(&around(&vec![SILENT; n], at), 0, &want);
                    assert_eq!(faults(&r), [Silence { at: a, count }], "{r}");
                    let r = compare(&around(&vec![SILENT; n], at + n), 0, &want);
                    let missing = Missing { at: a, count };
                    // At the very end that is the same as being cut off.
                    assert_eq!(faults(&r), if at + n == all { vec![missing] } else { vec![Silence { at: a, count }, missing] }, "{r}");
                    let r = compare(&around(&other[..n], at), 0, &want);
                    assert_eq!(faults(&r), [Extra { at: a, count }], "{r}");
                }
                // The file jumps back from the frame after the stretch.
                let r = compare(&around(&want[at..at + n], at), 0, &want);
                if at == 0 && n < WINDOW || at + n == all && n == 1 {
                    // Too little to be the sequence's: before or after it.
                    assert!(r.matched == 3000, "{r}");
                } else {
                    assert_eq!(faults(&r), [Repeated { at: a, count }], "{r}");
                }
            }
        }
    }

    #[test]
    fn faults_close_together_are_told_apart() {
        let want = noise(3, 2000);
        let other = noise(98, 100);
        let quiet = [SILENT; 50];
        // 3 lost, 4 good, 20 of silence, 3 good, 2 wrong, 13 good, 5 again.
        let file = [&want[..500], &want[503..507], &quiet[..20], &want[507..510], &other[..2], &want[512..525], &want[520..]].concat();
        let r = compare(&file, 0, &want);
        let named = [Missing { at: 500, count: 3 }, Silence { at: 507, count: 20 }, Wrong { at: 510, count: 2 }, Repeated { at: 520, count: 5 }];
        assert_eq!((r.matched, faults(&r)), (1995, named.to_vec()), "{r}");
        // Old frames of a ring, not right before: 30 again and no loss.
        let r = compare(&[&want[..1000], &want[600..630], &want[1000..]].concat(), 0, &want);
        assert_eq!(faults(&r), [Repeated { at: 600, count: 30 }]);
        // The same in the place of the frames that were due.
        let r = compare(&[&want[..1000], &want[600..630], &want[1030..]].concat(), 0, &want);
        assert_eq!(faults(&r), [Repeated { at: 600, count: 30 }, Missing { at: 1000, count: 30 }]);
        // Every fifth frame wrong, so that no window is right.
        let file: Vec<Frame> = want.iter().enumerate().map(|(i, &f)| if i % 5 == 2 { [1, 1] } else { f }).collect();
        let r = compare(&file, 0, &want);
        assert_eq!((r.start, r.matched, r.faults.len()), (0, 1600, 400));
        // Two periods in the wrong order.
        let r = compare(&[&want[..480], &want[960..1440], &want[480..960], &want[1440..]].concat(), 0, &want);
        assert_eq!(faults(&r), [Missing { at: 480, count: 480 }, Repeated { at: 480, count: 480 }]);
    }

    #[test]
    fn sequences_may_hold_silence() {
        let mut want = noise(4, 4000);
        want[..100].fill(SILENT);
        want[1000..1500].fill(SILENT);
        want[3900..].fill(SILENT);
        let file = [vec![SILENT; 300], want.clone(), vec![SILENT; 200]].concat();
        let r = compare(&file, 0, &want);
        assert!(r.is_exact() && (r.start, r.end) == (300, 4300), "{r}");
        // Less silence before it than it starts with.
        let r = compare(&want[60..], 0, &want);
        assert_eq!((faults(&r), r.start), (vec![Missing { at: 0, count: 60 }], 0));
        // The pause too short, too long; which of its zeros cannot be known.
        let r = compare(&[&want[..1200], &want[1210..]].concat(), 0, &want);
        assert_eq!(faults(&r), [Missing { at: 1490, count: 10 }]);
        let r = compare(&[&want[..1200], &[SILENT; 10], &want[1200..]].concat(), 0, &want);
        assert_eq!(faults(&r), [Silence { at: 1500, count: 10 }]);
        // Nothing but silence.
        assert!(compare(&[SILENT; 50], 10, &[SILENT; 40]).is_exact());
        assert_eq!(faults(&compare(&[SILENT; 50], 20, &[SILENT; 40])), [Missing { at: 30, count: 10 }]);
    }

    #[test]
    fn playings_follow_one_another() {
        let (a, b) = (noise(5, 2000), noise(6, 2500));
        // Another sound first, then a, b cut off, a pause, a again and b.
        let file = [&[[7, 7]; 33][..], &a, &b[..700], &[SILENT; 64], &a, &b, &[SILENT; 9]].concat();
        let first = compare(&file, 0, &a);
        assert!(first.is_exact() && (first.start, first.end) == (33, 2033), "{first}");
        let cut = compare(&file, first.end, &b);
        assert_eq!((cut.start, cut.end, faults(&cut)), (2033, 2733, vec![Missing { at: 700, count: 1800 }]));
        assert_eq!(cut.to_string(), "700 of 2500 frames heard from frame 2033: 1800 missing from 700 (file 2733)");
        let again = compare(&file, cut.end, &a);
        assert!(again.is_exact() && again.start == 2797, "{again}");
        let last = compare(&file, again.end, &b);
        assert!(last.is_exact() && last.end == file.len() - 9, "{last}");
        // The card goes on with old frames after the end.
        let r = compare(&[&a[..], &a[1200..1600], &[SILENT; 9]].concat(), 0, &a);
        assert_eq!((faults(&r), r.end), (vec![Repeated { at: 1200, count: 400 }], 2400));
        // The first half of the ring again instead of the second playing.
        let r = compare(&[&a[..960], &a[..480], &a[960..]].concat(), 0, &a);
        assert_eq!(faults(&r), [Repeated { at: 0, count: 480 }]);
    }

    #[test]
    fn what_was_not_played_is_not_found() {
        let want = noise(7, 1000);
        let r = compare(&[SILENT; 500], 20, &want);
        assert_eq!((r.start, r.end, r.matched, faults(&r)), (20, 20, 0, vec![Missing { at: 0, count: 1000 }]));
        assert_eq!(r.to_string(), "0 of 1000 frames heard from frame 20: 1000 missing from 0 (file 20)");
        assert_eq!(compare(&[], 9, &want).matched, 0);
        // At half the volume every frame is wrong.
        let half: Vec<Frame> = want.iter().map(|f| f.map(|s| s / 2)).collect();
        let r = compare(&[&[SILENT; 30], &half[..], &[SILENT; 30]].concat(), 0, &want);
        assert_eq!((r.start, r.end, faults(&r)), (30, 1030, vec![Wrong { at: 0, count: 1000 }]));
    }

    #[test]
    fn long_lists_of_faults_are_cut() {
        let want = noise(8, 1000);
        let file: Vec<Frame> = want.iter().enumerate().filter(|(i, _)| i % 100 != 50).map(|(_, &f)| f).collect();
        let text = compare(&file, 0, &want).to_string();
        assert!(text.starts_with("990 of 1000 frames heard from frame 0: 1 missing from 50 (file 50), 1 missing from 150 (file 149), "), "{text}");
        assert!(text.ends_with(" and 4 more") && !text.contains('\n'), "{text}");
    }

    /// Random faults on noise, close together and far apart: the report must
    /// explain the file and need no more than was done to it.
    #[test]
    fn random_faults_are_explained() {
        // `compare` checks each report against the file.
        let mut random = Random(1 << 32);
        for round in 0..1000u64 {
            let len = 20 + random.below(if round % 3 == 0 { 60 } else { 3000 });
            let mut want = noise(round, len);
            if round % 4 == 0 {
                let at = random.below(len);
                want[at..len.min(at + 100)].fill(SILENT);
            }
            let mut file = vec![SILENT; random.below(50)];
            let strange = noise(!round, 40 * 3_000);
            let (mut at, mut foreign) = (0, &strange[..]);
            let spacing = [4, 12, 40, 800][random.below(4)];
            while at < len {
                let good = (1 + random.below(spacing)).min(len - at);
                file.extend_from_slice(&want[at..at + good]);
                at += good;
                let most = [3, 20, 200][random.below(3)];
                let n = 1 + random.below(most);
                match random.below(5) {
                    0 => {
                        at = len.min(at + n);
                    }
                    1 => {
                        let from = at - n.min(at - 1);
                        file.extend_from_slice(&want[from..at]);
                    }
                    2 if at < len => {
                        file.extend(vec![SILENT; n]);
                    }
                    kind if at < len => {
                        file.extend_from_slice(&foreign[..n]);
                        foreign = &foreign[n..];
                        if kind == 3 {
                            at = len.min(at + n);
                        }
                    }
                    _ => {}
                }
            }
            file.extend(vec![SILENT; random.below(50)]);
            compare(&file, 0, &want);
        }
    }

    /// A stop costs what the codec held and the rest of a block, no more;
    /// what a stalled host does is told from what a driver might.
    #[test]
    fn stops_and_stalls_are_judged() {
        use Verdict::*;
        let want = noise(3, 9_000);
        let judged = |file: &[&[Frame]], stops: &[u64]| judge(&compare(&file.concat(), 0, &want), stops, 480);
        let (a, z) = (&want[..4_800], &[SILENT; 480]);
        assert_eq!(judged(&[&want], &[]), Clean);
        assert_eq!(judged(&[a, &want[5_024..]], &[5_001]), Clean);
        assert_eq!(judged(&[&want[..1_000], &want[1_024..5_000], &want[5_024..]], &[1_024, 5_010]), Clean);
        for (stops, next) in [(&[][..], 5_024), (&[5_025], 5_024), (&[4_990], 5_024), (&[5_010], 5_025), (&[6_900], 6_912)] {
            assert_eq!(judged(&[a, &want[next..]], stops), Wrong, "{stops:?} {next}");
        }
        // A stop, a lost buffer, a stop.
        let file = [&want[..500], &want[640..2_000], &want[4_048..5_000], &want[5_024..]];
        assert_eq!(judged(&file, &[610, 5_010]), Stalled);
        assert_eq!(judged(&[a, z, &want[4_800..]], &[]), Stalled);
        assert_eq!(judged(&[a, &want[4_800 + 2_048..]], &[]), Stalled);
        for lost in [1, 480, 2_047, 2_049] {
            assert_eq!(judged(&[a, &want[4_800 + lost..]], &[]), Wrong, "{lost}");
        }
        // Old frames, also after a gap: at a period's end or not.
        assert_eq!(judged(&[a, &want[2_752..2_900], &want[4_800..]], &[]), Stalled);
        assert_eq!(judged(&[&want[..1_000], z, &want[1_000..4_800], &want[2_752..2_900], &want[4_800..]], &[]), Stalled);
        assert_eq!(judged(&[&want[..4_801], &want[2_753..2_900], &want[4_801..]], &[]), Wrong);
        assert_eq!(judged(&[a, z, &want[5_280..]], &[]), Wrong);
        assert_eq!(judged(&[a, &[[7, 7]], &want[4_801..]], &[]), Wrong);
    }

    #[test]
    fn every_kind_must_have_been_played() {
        let run = |kinds: &[&str]| {
            let (mut file, mut lines) = (vec![SILENT; 100], Vec::new());
            for (seed, kind) in (1..).zip(kinds) {
                let mut sound = noise(seed, 24_000);
                match *kind {
                    "gap" => sound[4_800..19_200].fill(SILENT),
                    "loop" => sound = noise(seed, 7_680).into_iter().cycle().take(24_000).collect(),
                    _ => {}
                }
                file.extend(sound);
                file.extend([SILENT; 100]);
                lines.push(format!("OPOS-SOUND card=0 rate=48000 kind={kind} seed={seed} frames=24000 period=480 ring=7680 stops="));
            }
            everything_was_heard(&stereo(&file), &Log { lines })
        };
        assert_eq!(run(&KINDS).unwrap().len(), 4);
        for left_out in KINDS {
            let others: Vec<&str> = KINDS.into_iter().filter(|k| *k != left_out).collect();
            assert_eq!(run(&others), Err(format!("the tests played no {left_out:?}")));
        }
        assert!(run(&[]).is_err());
    }

    #[test]
    fn a_ring_is_judged() {
        let want: Vec<Frame> = noise(4, 960).into_iter().cycle().take(20_000).collect();
        let judged = |file: &[&[Frame]]| judge_ring(&compare(&file.concat(), 0, &want));
        assert_eq!(judged(&[&want]), Verdict::Clean);
        assert_eq!(judged(&[&want[..7_000], &want[7_000 + 2_048..]]), Verdict::Stalled);
        assert_eq!(judged(&[&want[..7_200], &want[7_200 - 128..]]), Verdict::Stalled);
        assert_eq!(judged(&[&want[..7_000], &[[7, 7]], &want[7_001..]]), Verdict::Wrong);
    }

    #[test]
    fn long_recordings_are_compared_fast() {
        const LEN: usize = 1_000_000;
        let want = noise(9, LEN);
        let time = |name: &str, file: &[Frame]| {
            let r = stereo(file);
            let start = Instant::now();
            let report = r.compare(0, &want);
            // Milliseconds, if the host is not busy.
            assert!(start.elapsed().as_secs() < 20, "{name}: {:?}", start.elapsed());
            explains(&report, file, &want);
            report
        };
        assert!(time("exact", &want).is_exact());
        time("one stall", &[&want[..LEN / 2], &[SILENT; 480], &want[LEN / 2..]].concat());
        time("one jump", &[&want[..LEN / 2], &want[LEN / 2 + 480..]].concat());
        time("cut at once", &[&want[..100], &[SILENT; LEN]].concat());
        time("another's noise", &noise(10, LEN));
        let mut file = Vec::new();
        for (i, part) in want.chunks(500).enumerate() {
            file.extend_from_slice(&part[i % 4 * 3..]);
            file.extend_from_slice(&part[500 - i % 3 * 20..]);
        }
        time("a fault every 500", &file);
        let file: Vec<Frame> = want.iter().enumerate().map(|(i, &f)| if i % 5 == 2 { [1, 1] } else { f }).collect();
        time("every fifth wrong", &file);
    }
}
