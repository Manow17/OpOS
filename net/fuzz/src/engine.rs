//! The campaign: for each target, inputs made by its own generator or by
//! mutating inputs that showed something new, each run with three checks:
//!
//! * **no panic**: the run is caught; the input is saved and the campaign
//!   fails;
//! * **no hang**: a watchdog thread ends the process when one input runs
//!   longer than [`HANG`], after saving it;
//! * **no memory beyond the limits**: the counting allocator ([`heap`])
//!   gives the peak during each input ([`Memory::PerInput`]: what one
//!   message may cost) or the bytes alive after it ([`Memory::Live`]: what
//!   a stack that keeps state between packets may hold in all).
//!
//! Feedback: each run returns the features of what the input reached (each
//! of the stack's drop reasons it moved, each event, the error a parser
//! gave, how far it got). An input with a feature not seen before joins
//! the target's corpus, so later mutations start from inputs that reach
//! new places.
//!
//! Inputs of the stack's targets are records ([`records`]): several
//! packets, each with a byte of flags, so a mutation can also drop, repeat
//! or swap whole packets.

use crate::heap;
use crate::rng::Rng;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The longest one input may run (release builds).
pub const HANG: Duration = Duration::from_secs(5);
/// Inputs kept per target.
const CORPUS: usize = 2048;

/// How a target's memory is bounded.
#[derive(Clone, Copy, Debug)]
pub enum Memory {
    /// Bytes one input may allocate beyond what was alive before it.
    PerInput(usize),
    /// Bytes that may be alive after any input (state kept between them).
    Live(usize),
}

pub trait Target {
    fn name(&self) -> &'static str;
    /// A fresh input, made from the protocol's structure.
    fn generate(&mut self, r: &mut Rng) -> Vec<u8>;
    /// Runs one input; returns its features.
    fn run(&mut self, input: &[u8]) -> Vec<u64>;
    fn max_input(&self) -> usize;
    fn memory(&self) -> Memory;
    /// Whether inputs are [`records`].
    fn records(&self) -> bool {
        false
    }
}

/// What one target's campaign found.
#[derive(Debug, Default)]
pub struct Report {
    pub inputs: u64,
    pub features: usize,
    pub corpus: usize,
    /// The most memory one input took, or alive after one (bytes).
    pub memory: usize,
    pub slowest: Duration,
    pub failure: Option<String>,
}

/// The input the watchdog saves when one hangs.
struct Watch {
    target: Mutex<(String, Vec<u8>)>,
    started: AtomicU64,
    running: AtomicBool,
}

fn now_ms(t0: Instant) -> u64 {
    t0.elapsed().as_millis() as u64
}

/// Where failing inputs go (the engine's own tests' inputs, which fail
/// on purpose, to the system's temporary folder).
pub fn failures_dir() -> PathBuf {
    let d = if cfg!(test) { std::env::temp_dir().join("opos-fuzz-tests") } else { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/fuzz") };
    let _ = std::fs::create_dir_all(&d);
    d
}

fn save(target: &str, seed: u64, what: &str, input: &[u8]) -> PathBuf {
    let p = failures_dir().join(format!("{target}-{what}-{seed:x}.bin"));
    let _ = std::fs::write(&p, input);
    p
}

/// Runs `t` for `budget` (or `inputs` inputs), from `seed`.
pub fn campaign(t: &mut dyn Target, seed: u64, budget: Duration, inputs: Option<u64>) -> Report {
    let t0 = Instant::now();
    let watch = Arc::new(Watch { target: Mutex::new((t.name().to_string(), Vec::new())), started: AtomicU64::new(0), running: AtomicBool::new(false) });
    let done = Arc::new(AtomicBool::new(false));
    {
        let (w, d) = (watch.clone(), done.clone());
        std::thread::spawn(move || {
            while !d.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
                if w.running.load(Ordering::Relaxed) && now_ms(t0).saturating_sub(w.started.load(Ordering::Relaxed)) > HANG.as_millis() as u64 {
                    let g = w.target.lock().unwrap_or_else(|e| e.into_inner());
                    let p = save(&g.0, seed, "hang", &g.1);
                    eprintln!("\nFUZZ FAILURE: {}: an input ran longer than {} s (saved in {})", g.0, HANG.as_secs(), p.display());
                    std::process::exit(3);
                }
            }
        });
    }
    let mut r = Rng::new(seed ^ name_hash(t.name()));
    let mut corpus: Vec<Vec<u8>> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut rep = Report::default();
    let max = t.max_input();
    let limit = t.memory();
    loop {
        if inputs.map_or(t0.elapsed() >= budget, |n| rep.inputs >= n) {
            break;
        }
        let input = if corpus.len() < 32 || r.one_in(4) {
            t.generate(&mut r)
        } else {
            let base = corpus[r.below(corpus.len())].clone();
            let other = &corpus[r.below(corpus.len())];
            let mut m = if t.records() { mutate_records(&mut r, &base, other) } else { mutate(&mut r, &base, other) };
            m.truncate(max);
            m
        };
        {
            let mut g = watch.target.lock().unwrap_or_else(|e| e.into_inner());
            g.1.clear();
            g.1.extend_from_slice(&input);
        }
        let before = heap::live();
        heap::reset_peak();
        watch.started.store(now_ms(t0), Ordering::Relaxed);
        watch.running.store(true, Ordering::Relaxed);
        let start = Instant::now();
        let out = catch_unwind(AssertUnwindSafe(|| t.run(&input)));
        let took = start.elapsed();
        watch.running.store(false, Ordering::Relaxed);
        rep.inputs += 1;
        rep.slowest = rep.slowest.max(took);
        let features = match out {
            Ok(f) => f,
            Err(e) => {
                let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                let p = save(t.name(), seed, "panic", &input);
                rep.failure = Some(format!("panic \"{why}\" (input saved in {})", p.display()));
                break;
            }
        };
        let (used, bound) = match limit {
            Memory::PerInput(n) => (heap::peak().saturating_sub(before), n),
            Memory::Live(n) => (heap::live(), n),
        };
        rep.memory = rep.memory.max(used);
        if used > bound {
            let p = save(t.name(), seed, "memory", &input);
            rep.failure = Some(format!("{used} bytes of memory where {bound} is the limit ({limit:?}; input saved in {})", p.display()));
            break;
        }
        let mut new = false;
        for f in features {
            new |= seen.insert(f);
        }
        if new {
            if corpus.len() >= CORPUS {
                let k = r.below(corpus.len());
                corpus[k] = input;
            } else {
                corpus.push(input);
            }
        }
    }
    done.store(true, Ordering::Relaxed);
    rep.features = seen.len();
    rep.corpus = corpus.len();
    rep
}

/// Runs one saved input again (to see a failure under a debugger).
pub fn replay(t: &mut dyn Target, input: &[u8]) -> Vec<u64> {
    t.run(input)
}

fn name_hash(s: &str) -> u64 {
    s.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
}

/// Features from parts: each part with its place, and all of them
/// together.
pub fn features(parts: &[u64]) -> Vec<u64> {
    let mut f: Vec<u64> = parts.iter().enumerate().map(|(i, &p)| sig(&[i as u64, p])).collect();
    f.push(sig(parts));
    f
}

/// A hash of parts (FNV-1a over them).
pub fn sig(parts: &[u64]) -> u64 {
    parts.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &p| (h ^ p).wrapping_mul(0x100_0000_01B3))
}

/// A variant's name from its Debug text (`Bad(3)` and `Bad(4)` are one).
pub fn variant(debug: &str) -> u64 {
    name_hash(debug.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or(""))
}

/// A number's order of magnitude, for signatures.
pub fn bucket(n: usize) -> u64 {
    (usize::BITS - n.leading_zeros()) as u64
}

const INTERESTING8: [u8; 9] = [0, 1, 0x7F, 0x80, 0xFF, 0x40, 0x10, 0x20, 0x08];
const INTERESTING16: [u16; 10] = [0, 1, 0x7FFF, 0x8000, 0xFFFF, 0x00FF, 0x0100, 1500, 1514, 65_507];

/// One to four of the byte-level mutations of `base` (`other`: another
/// input, for splicing).
pub fn mutate(r: &mut Rng, base: &[u8], other: &[u8]) -> Vec<u8> {
    let mut v = base.to_vec();
    for _ in 0..1 + r.below(4) {
        let n = v.len();
        match r.below(12) {
            0 if n > 0 => {
                let k = r.below(n);
                v[k] ^= 1 << r.below(8);
            }
            1 if n > 0 => {
                let k = r.below(n);
                v[k] = *r.pick(&INTERESTING8);
            }
            2 if n > 1 => {
                let k = r.below(n - 1);
                let x = r.pick(&INTERESTING16).to_be_bytes();
                v[k..k + 2].copy_from_slice(&x);
            }
            3 if n > 1 => {
                // A length or count a little off.
                let k = r.below(n - 1);
                let x = u16::from_be_bytes([v[k], v[k + 1]]).wrapping_add([1u16, 0xFFFF, 2, 0xFFFE, 8, 0xFFF8][r.below(6)]);
                v[k..k + 2].copy_from_slice(&x.to_be_bytes());
            }
            4 if n > 0 => {
                let k = r.below(n);
                v[k] = r.byte();
            }
            5 => {
                let k = r.below(n + 1);
                let add = { let n = 1 + r.size(32); r.bytes(n) };
                v.splice(k..k, add);
            }
            6 if n > 0 => {
                let k = r.below(n);
                let len = 1 + r.below((n - k).min(64));
                v.drain(k..k + len);
            }
            7 if n > 0 => {
                // A piece repeated.
                let k = r.below(n);
                let len = 1 + r.below((n - k).min(128));
                let piece = v[k..k + len].to_vec();
                let at = r.below(v.len() + 1);
                v.splice(at..at, piece);
            }
            8 => v.truncate(r.below(n + 1)),
            9 if !other.is_empty() => {
                // Spliced with another input.
                let a = r.below(n + 1);
                let b = r.below(other.len());
                v.truncate(a);
                v.extend_from_slice(&other[b..]);
            }
            10 if n > 0 => {
                let k = r.below(n);
                v[k] = v[k].wrapping_add(if r.one_in(2) { 1 } else { 0xFF });
            }
            _ => {
                let add = r.bytes_upto(64);
                v.extend_from_slice(&add);
            }
        }
    }
    v
}

/// Records: each a 16-bit length (little-endian), then its bytes.
pub fn records(input: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 2 <= input.len() {
        let n = usize::from(u16::from_le_bytes([input[at], input[at + 1]]));
        at += 2;
        let end = (at + n).min(input.len());
        out.push(&input[at..end]);
        at = end;
    }
    out
}

pub fn join(recs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in recs {
        let n = r.len().min(0xFFFF);
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.extend_from_slice(&r[..n]);
    }
    out
}

/// A mutation of a record list: of one record's bytes (most often), or of
/// the list (a record dropped, repeated, moved, or taken from `other`).
pub fn mutate_records(r: &mut Rng, base: &[u8], other: &[u8]) -> Vec<u8> {
    let mut recs: Vec<Vec<u8>> = records(base).into_iter().map(|x| x.to_vec()).collect();
    let others: Vec<&[u8]> = records(other);
    if recs.is_empty() {
        return mutate(r, base, other);
    }
    for _ in 0..1 + r.below(2) {
        let n = recs.len();
        match r.below(8) {
            0 if n > 1 => {
                recs.remove(r.below(n));
            }
            1 if n < 32 => {
                let k = r.below(n);
                let copy = recs[k].clone();
                recs.insert(r.below(n + 1), copy);
            }
            2 if n > 1 => {
                let (a, b) = (r.below(n), r.below(n));
                recs.swap(a, b);
            }
            3 if !others.is_empty() && n < 32 => {
                let x = others[r.below(others.len())].to_vec();
                recs.insert(r.below(n + 1), x);
            }
            _ => {
                let k = r.below(n);
                let o = others.get(r.below(others.len().max(1))).copied().unwrap_or(&[]);
                // The flags byte is kept most of the time.
                if recs[k].is_empty() || r.one_in(8) {
                    recs[k] = mutate(r, &recs[k], o);
                } else {
                    let tail = mutate(r, &recs[k][1..], o.get(1..).unwrap_or(&[]));
                    recs[k].truncate(1);
                    recs[k].extend_from_slice(&tail);
                }
            }
        }
    }
    join(&recs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_and_survive_damage() {
        let recs = vec![vec![1, 2, 3], vec![], vec![9; 300]];
        let j = join(&recs);
        let back: Vec<Vec<u8>> = records(&j).into_iter().map(|x| x.to_vec()).collect();
        assert_eq!(back, recs);
        // Cut anywhere: no panic, a shorter list.
        for k in 0..j.len() {
            let _ = records(&j[..k]);
        }
        let mut r = Rng::new(3);
        for _ in 0..10_000 {
            let m = mutate_records(&mut r, &j, &j);
            let _ = records(&m);
        }
    }

    struct Panics;
    impl Target for Panics {
        fn name(&self) -> &'static str {
            "panics"
        }
        fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
            r.bytes(4)
        }
        fn run(&mut self, input: &[u8]) -> Vec<u64> {
            assert!(input.first() != Some(&7), "seven");
            vec![input.len() as u64]
        }
        fn max_input(&self) -> usize {
            16
        }
        fn memory(&self) -> Memory {
            Memory::PerInput(1 << 20)
        }
    }

    #[test]
    fn a_panic_is_caught_and_its_input_kept() {
        let rep = campaign(&mut Panics, 1, Duration::from_secs(30), Some(1_000_000));
        let f = rep.failure.expect("the campaign found the panic");
        assert!(f.contains("seven"), "{f}");
    }

    struct Hungry;
    impl Target for Hungry {
        fn name(&self) -> &'static str {
            "hungry"
        }
        fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
            r.bytes(2)
        }
        fn run(&mut self, input: &[u8]) -> Vec<u64> {
            let v = vec![1u8; usize::from(input[0]) * 4096];
            std::hint::black_box(&v);
            vec![0]
        }
        fn max_input(&self) -> usize {
            2
        }
        fn memory(&self) -> Memory {
            Memory::PerInput(200 * 4096)
        }
    }

    #[test]
    fn memory_beyond_the_limit_is_caught() {
        let rep = campaign(&mut Hungry, 2, Duration::from_secs(30), Some(1_000_000));
        assert!(rep.failure.expect("found").contains("memory"));
    }
}
