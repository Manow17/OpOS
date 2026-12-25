//! Shaders of our own, compiled by Microsoft's compiler, do through the
//! translator and the interpreter what they do on WARP.

mod common;

use common::compare::differences;
use common::record::{Case, cases, world};
use common::run::{WAITS, Way, run};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Shaders that the interpreter cannot run yet; every other one must run.
const WAITING: [&str; 6] = ["cs mapped-sample", "cs size-more", "ps evaluate", "ps sample-clamp", "ps target-sample", "ps target-samples"];

fn waiting(case: &Case) -> bool {
    let mut words = case.name.split(' ');
    let shader = [words.next(), words.next()].map(Option::unwrap_or_default).join(" ");
    WAITING.contains(&&shader[..])
}

/// Runs `f` for every case on eight threads and gives what it found wrong.
fn all(cases: &[Case], f: impl Fn(&Case) -> Option<String> + Sync) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let mut wrong: Vec<String> = std::thread::scope(|s| {
        let work = || std::iter::from_fn(|| cases.get(next.fetch_add(1, Ordering::Relaxed))).filter_map(&f).collect::<Vec<_>>();
        let threads: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    wrong.sort();
    wrong
}

fn check(way: Way, all_of_them: bool) {
    let (start, cases) = (world(), cases());
    let wrong = all(&cases, |case| match run(case, &start, way) {
        Err(e) if e == WAITS && waiting(case) && !all_of_them => None,
        Err(e) => Some(format!("{}: {e}", case.name)),
        Ok(ours) => {
            let d = differences(case, &ours, &start);
            let first = d.iter().take(4).map(|&(kind, n, k, a, b)| format!(" {kind}{n}[{k}] {a:#x} not {b:#x} ({} {})", f32::from_bits(a), f32::from_bits(b)));
            (!d.is_empty()).then(|| format!("{}: {} words differ:{}", case.name, d.len(), first.collect::<String>()))
        }
    });
    assert!(wrong.is_empty(), "{} of {} cases with {way:?}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn same_as_warp() {
    check(Way { tables: false, data: true, fused: false }, false);
}

#[test]
fn same_with_other_places() {
    check(Way { tables: true, data: false, fused: false }, false);
}

/// The others pass over `WAITING`.
#[test]
#[ignore = "waits: 108"]
fn nothing_waits() {
    check(Way { tables: false, data: true, fused: false }, true);
}
