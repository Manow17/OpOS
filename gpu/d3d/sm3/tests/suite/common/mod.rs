//! Cases drawn here and by Windows, and the two compared.
//!
//! What Windows drew is recorded in `tests/windows`, so that the tests run
//! without it. With `SM3_JUDGE` naming the program made of
//! `windows/judge.cpp` they ask it anew and write the records; `SM3_DEVICE`
//! asks another of its devices, for a look, and `SM3_REDUCE` names a case
//! whose shaders are made as small as they can be and still differ. The PC's
//! graphics card is left alone, and its records as they are, unless
//! `JUDGE_CARD` is set too.

pub mod case;
pub mod draw;
pub mod fixed;
pub mod points;
pub mod random;
pub mod write;

use case::Case;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// What Windows made of a case.
#[derive(Clone, PartialEq, Debug)]
pub enum Answer {
    Pixels(Vec<[f32; 4]>),
    /// Only their hash was kept: where they are compared to the last bit.
    Hash(u64),
    Error(String),
}

pub fn judge() -> Option<String> {
    std::env::var("SM3_JUDGE").ok()
}

/// Whether a device may be asked: the graphics card only if someone says so.
fn allowed(device: &str) -> bool {
    device != "hal" || std::env::var_os("JUDGE_CARD").is_some()
}

/// Calls the judge with something to read.
pub fn call(program: &str, args: &[&str], input: String) -> String {
    let mut child = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the judge");
    let mut to = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || drop(to.write_all(input.as_bytes())));
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn record(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/windows").join(format!("{name}.txt"))
}

/// What the judge says to something, now or when it was recorded.
pub fn kept(name: &str, args: &[&str], input: String) -> String {
    kept_as(name, args, input, |said| said.into())
}

/// Of what the judge says to something, what `part` makes of it.
pub fn kept_as(name: &str, args: &[&str], input: String, part: impl Fn(&str) -> String) -> String {
    let head = format!("{:016x}\n", hash(&input));
    if let Some(program) = judge() {
        let said = part(&call(&program, args, input).replace('\r', ""));
        std::fs::write(record(name), format!("{head}{said}")).unwrap();
        return said;
    }
    let text = std::fs::read_to_string(record(name)).unwrap_or_default();
    text.strip_prefix(&head).unwrap_or_else(|| panic!("{name} was not recorded; run with SM3_JUDGE")).to_string()
}

/// Asks a device of Windows: "ref", "warp" or "hal".
pub fn ask<'a>(program: &str, device: &str, cases: impl Iterator<Item = &'a Case>) -> BTreeMap<String, Answer> {
    let out = call(program, &["run", device], cases.map(Case::text).collect());
    let mut answers = BTreeMap::new();
    for block in out.split("case ").skip(1) {
        let mut lines = block.lines();
        let name = lines.next().unwrap_or("").trim().to_string();
        let rest: Vec<&str> = lines.collect();
        let answer = match rest.first().and_then(|l| l.strip_prefix("pixels")) {
            Some(_) => {
                let words: Vec<f32> = rest[1..].iter().flat_map(|l| l.split_whitespace()).filter_map(|w| u32::from_str_radix(w, 16).ok()).map(f32::from_bits).collect();
                Answer::Pixels(words.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect())
            }
            None => Answer::Error(rest.join(" ")),
        };
        answers.insert(name, answer);
    }
    answers
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Of the bits, but for those that say nothing: which NaN, which zero.
fn hash_pixels(p: &[[f32; 4]]) -> u64 {
    let bits = |f: &f32| if f.is_nan() { 0x7fc0_0000 } else if *f == 0.0 { 0 } else { f.to_bits() };
    p.as_flattened().iter().flat_map(|f| bits(f).to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// A number's bits in hex without the zeros at the end, and with no more
/// digits than its bound asks for: an eighth of it may go.
fn short(v: f32, Bound(relative, absolute): Bound) -> String {
    let bits = v.to_bits();
    let less = |digits: u32| {
        let kept = u64::from(bits) + (1 << (4 * digits) >> 1) >> (4 * digits) << (4 * digits);
        u32::try_from(kept).ok().filter(|k| near(f32::from_bits(*k), v, Bound(relative / 8.0, absolute / 8.0)))
    };
    let kept = (1..7).rev().find_map(less).unwrap_or(bits);
    let all = format!("{kept:08x}");
    all.trim_end_matches('0').to_string()
}

fn long(s: &str) -> Option<f32> {
    Some(f32::from_bits(u32::from_str_radix(&format!("{s:0<8}"), 16).ok()?))
}

/// A line of a record: name, the case's hash, pixels of four words with
/// commas; `=` is the word before, `*n` repeats the pixel. Of what is
/// compared exactly `#` and a hash.
fn line(c: &Case, bound: Bound, a: &Answer) -> String {
    let mut s = format!("{} {:016x}", c.name, hash(&c.text()));
    match a {
        Answer::Error(e) => write!(s, " ! {e}").unwrap(),
        Answer::Hash(h) => write!(s, " #{h:x}").unwrap(),
        Answer::Pixels(p) if bound == EXACT => write!(s, " #{:x}", hash_pixels(p)).unwrap(),
        Answer::Pixels(p) => {
            let words: Vec<[String; 4]> = p.iter().map(|p| p.map(|v| short(v, bound))).collect();
            for run in words.chunk_by(|a, b| a == b) {
                let p = &run[0];
                let part = |c: usize| if c > 0 && p[c] == p[c - 1] { "=" } else { p[c].as_str() };
                write!(s, " {},{},{},{}", part(0), part(1), part(2), part(3)).unwrap();
                if run.len() > 1 {
                    write!(s, " *{}", run.len() - 1).unwrap();
                }
            }
        }
    }
    s
}

fn answer(line: &str) -> Option<(String, u64, Answer)> {
    let mut words = line.split(' ');
    let (name, hash) = (words.next()?.to_string(), u64::from_str_radix(words.next()?, 16).ok()?);
    if let Some((_, e)) = line.split_once(" ! ") {
        return Some((name, hash, Answer::Error(e.into())));
    }
    let mut list: Vec<[f32; 4]> = Vec::new();
    for w in words {
        if let Some(h) = w.strip_prefix('#') {
            return Some((name, hash, Answer::Hash(u64::from_str_radix(h, 16).ok()?)));
        }
        if let Some(n) = w.strip_prefix('*') {
            list.extend(std::iter::repeat_n(*list.last()?, n.parse().ok()?));
            continue;
        }
        let (mut pixel, mut last) = ([0.0; 4], 0.0);
        for (c, w) in w.split(',').enumerate() {
            last = if w == "=" { last } else { long(w)? };
            *pixel.get_mut(c)? = last;
        }
        list.push(pixel);
    }
    Some((name, hash, Answer::Pixels(list)))
}

fn asked(program: &str, device: &str, cases: &[(Case, Bound)]) -> Vec<Answer> {
    let all = ask(program, device, cases.iter().map(|c| &c.0));
    cases.iter().map(|(c, _)| all.get(&c.name).cloned().unwrap_or(Answer::Error("no answer".into()))).collect()
}

/// What the device answered to a group of cases: now, or when it was recorded.
fn answers(group: &str, device: &str, cases: &[(Case, Bound)]) -> Vec<Answer> {
    let file = record(group);
    // Another device is asked for comparison; its answers are not kept.
    let other = std::env::var("SM3_DEVICE").ok();
    if let Some(program) = judge().filter(|_| other.is_some() || allowed(device)) {
        let list = asked(&program, other.as_deref().unwrap_or(device), cases);
        if other.is_some() {
            return list;
        }
        let text: String = cases.iter().zip(&list).map(|((c, bound), a)| line(c, *bound, a) + "\n").collect();
        std::fs::write(file, text).unwrap();
        return list;
    }
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let recorded: BTreeMap<String, (u64, Answer)> = text.lines().filter_map(answer).map(|(n, h, a)| (n, (h, a))).collect();
    let find = |c: &Case| recorded.get(&c.name).filter(|r| r.0 == hash(&c.text())).map(|r| r.1.clone());
    cases.iter().map(|(c, _)| find(c).unwrap_or_else(|| panic!("{group}: {} was not recorded; run with SM3_JUDGE", c.name))).collect()
}

/// How far a number may be from Windows's: relative, or absolute near zero.
#[derive(Clone, Copy, PartialEq)]
pub struct Bound(pub f32, pub f32);
pub const EXACT: Bound = Bound(0.0, 0.0);

pub fn near(a: f32, b: f32, bound: Bound) -> bool {
    a == b || a.is_nan() && b.is_nan() || (a - b).abs() <= (bound.0 * a.abs().max(b.abs())).max(bound.1) && a.is_finite() && b.is_finite()
}

/// The first few pixels that differ, or nothing.
pub fn differ(got: &[[f32; 4]], want: &[[f32; 4]], bound: Bound) -> Option<String> {
    if got.len() != want.len() {
        return Some(format!("{} pixels for {}", got.len(), want.len()));
    }
    let far: Vec<usize> = (0..got.len()).filter(|&n| (0..4).any(|c| !near(got[n][c], want[n][c], bound))).collect();
    let list: Vec<String> = far.iter().take(3).map(|&n| format!("pixel {n}: {:?} for {:?}", got[n], want[n])).collect();
    (!far.is_empty()).then(|| format!("{} pixels: {}", far.len(), list.join("; ")))
}

thread_local! {
    static NOTED: RefCell<Option<Vec<Case>>> = const { RefCell::new(None) };
}

/// The cases that tests hold, which draw nothing meanwhile.
pub fn noted(tests: &[fn()]) -> Vec<Case> {
    NOTED.set(Some(Vec::new()));
    tests.iter().for_each(|test| test());
    NOTED.take().unwrap()
}

/// Draws all cases and holds them against Windows.
pub fn hold(group: &str, device: &str, cases: &[(Case, Bound)]) {
    if NOTED.with_borrow_mut(|n| n.as_mut().map(|n| n.extend(cases.iter().map(|c| c.0.clone()))).is_some()) {
        return;
    }
    compared(group, cases, answers(group, device, cases));
}

/// The same with a judge at hand, and nothing recorded. What one device draws
/// another way the next ones are asked: each number has to be one's at least.
pub fn hold_now(devices: &[&str], cases: &[(Case, Bound)]) {
    let program = judge().expect("SM3_JUDGE");
    let mut left = cases.to_vec();
    let mut answers = asked(&program, devices[0], &left);
    for device in devices[1..].iter().filter(|d| allowed(d)) {
        (left, answers) = left.into_iter().zip(answers).filter(|((c, bound), a)| wrong(c, *bound, a).is_some()).unzip();
        for (((c, bound), a), other) in left.iter().zip(&mut answers).zip(asked(&program, device, &left)) {
            if let (Ok(got), Answer::Pixels(a), Answer::Pixels(other)) = (draw::draw(c), a, other) {
                let all = got.as_flattened().iter().zip(a.as_flattened_mut()).zip(other.as_flattened());
                all.filter(|((got, _), other)| near(**got, **other, *bound)).for_each(|((_, a), other)| *a = *other);
            }
        }
    }
    compared("judges", &left, answers);
}

fn wrong(c: &Case, bound: Bound, answer: &Answer) -> Option<String> {
    match (draw::draw(c), answer) {
        (_, Answer::Error(e)) => Some(format!("Windows: {e} {}", why(c))),
        (Err(r), _) => Some(format!("refused: {r:?}")),
        (Ok(got), Answer::Pixels(want)) => differ(&got, want, bound),
        (Ok(got), Answer::Hash(h)) => (hash_pixels(&got) != *h).then(|| "other pixels; run with SM3_JUDGE".into()),
    }
}

/// Takes lines out of a case's shaders for as long as Windows still draws
/// something else with them, and shows what is left.
fn reduce(c: &Case, bound: Bound) {
    let program = judge().expect("SM3_JUDGE");
    let device = std::env::var("SM3_DEVICE").unwrap_or("ref".into());
    // Of cases without these lines, each a set, how those differ that do.
    let differing = |lines: &[(bool, String)], sets: &[Vec<usize>]| -> Vec<Option<String>> {
        let without = |(n, set): (usize, &Vec<usize>)| {
            let text = |pixel| lines.iter().enumerate().filter(|(at, l)| l.0 == pixel && !set.contains(at)).map(|(_, l)| l.1.as_str()).collect::<Vec<_>>().join("\n");
            let mut c = c.clone();
            c.name = n.to_string();
            (c.vertex, c.pixel) = (c.vertex.map(|_| write::assemble(&text(false))), c.pixel.map(|_| write::assemble(&text(true))));
            c
        };
        let cases: Vec<Case> = sets.iter().enumerate().map(without).collect();
        let mut all = ask(&program, &device, cases.iter());
        let differ = |c: &Case| match (draw::draw(c), all.remove(&c.name)) {
            (Ok(got), Some(Answer::Pixels(want))) => differ(&got, &want, bound),
            _ => None,
        };
        cases.iter().map(differ).collect()
    };
    let text = |words: &Option<Vec<u32>>| words.as_ref().map_or(String::new(), |w| opos_sm3::decode(w).unwrap().to_string());
    let mut lines: Vec<(bool, String)> = [(false, text(&c.vertex)), (true, text(&c.pixel))].iter().flat_map(|(p, t)| t.lines().map(|l| (*p, l.to_string()))).collect();
    // Without its first value a register has anybody's.
    let kept = |l: &str| ["vs_", "ps_", "    dcl", "    mov", "    setp", "    mul r6", "    add r6"].iter().any(|k| l.starts_with(k));
    let mut size = 16_usize;
    while size > 0 {
        let sets: Vec<Vec<usize>> = (0..lines.len()).step_by(size.div_ceil(2)).map(|at| (at..(at + size).min(lines.len())).filter(|&at| !kept(&lines[at].1)).collect()).collect();
        let good: Vec<&Vec<usize>> = differing(&lines, &sets).iter().zip(&sets).filter(|(how, set)| how.is_some() && !set.is_empty()).map(|d| d.1).collect();
        // As many of them at once as go together.
        let together: Vec<Vec<usize>> = (1..=good.len()).map(|n| good[..n].iter().flat_map(|s| s.iter().copied()).collect()).collect();
        match differing(&lines, &together).iter().rposition(Option::is_some) {
            Some(n) => lines = lines.into_iter().enumerate().filter(|(at, _)| !together[n].contains(at)).map(|l| l.1).collect(),
            None => size /= 2,
        }
    }
    let how = differing(&lines, &[Vec::new()]).remove(0).unwrap_or_default();
    println!("{}\n{how}", lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join("\n"));
}

/// What Direct3D's validator has against a case's shaders.
fn why(c: &Case) -> String {
    let Some(program) = judge() else { return String::new() };
    let words = [&c.vertex, &c.pixel].into_iter().flatten().map(|w| format!("case s\nwords{}\n", w.iter().map(|w| format!(" {w:x}")).collect::<String>())).collect();
    call(&program, &["valid"], words).lines().filter(|l| l.starts_with("error")).collect()
}

fn compared(group: &str, cases: &[(Case, Bound)], answers: Vec<Answer>) {
    let mut all = Vec::new();
    for ((c, bound), a) in cases.iter().zip(answers) {
        let bad = wrong(c, *bound, &a);
        if bad.is_some() && std::env::var("SM3_REDUCE").is_ok_and(|n| n == c.name) {
            reduce(c, *bound);
        }
        all.extend(bad.map(|b| format!("{}: {b}", c.name)));
    }
    assert!(all.is_empty(), "{group}: {} of {} cases differ\n{}", all.len(), cases.len(), all.join("\n"));
}
