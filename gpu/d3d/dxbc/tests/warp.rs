//! Shaders of our own, compiled by Microsoft's compiler, do through the
//! translator and the interpreter what they do on WARP.

mod common;

use common::compare::differences;
use common::record::{Case, cases, world};
use common::run::{Way, run};
use std::sync::atomic::{AtomicUsize, Ordering};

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

fn check(way: Way) {
    let (start, cases) = (world(), cases());
    let wrong = all(&cases, |case| match run(case, &start, way) {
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
    check(Way { tables: false, data: true, fused: false });
}

#[test]
fn same_with_other_places() {
    check(Way { tables: true, data: false, fused: false });
}
