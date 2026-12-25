//! Figures, without a mark to reach: how long a patch takes.

mod common;
use common::*;
use opos_tess::Cut;
use std::time::Instant;

/// Nanoseconds of one run of `f`: the best of ten short tries, since the PC
/// has other things to do.
fn time(mut f: impl FnMut()) -> f64 {
    let mut try_it = || {
        let (start, mut runs) = (Instant::now(), 0);
        while runs == 0 || start.elapsed().as_millis() < 5 {
            f();
            runs += 1;
        }
        start.elapsed().as_nanos() as f64 / f64::from(runs)
    };
    // Built for debugging it only has to run.
    let tries = if cfg!(debug_assertions) { 1 } else { 10 };
    (0..tries).map(|_| try_it()).fold(f64::MAX, f64::min)
}

#[test]
fn figures() {
    let mut cut = Cut::default();
    for (domain, output, name, order) in SHAPES {
        for (partition, kind) in PARTITIONS {
            let times = [1.0, 8.0, 64.0].map(|factor| time(|| common::cut(domain, partition, output, std::hint::black_box([factor; 6]), &mut cut)));
            println!("OPOS-METRIC tess_cut {name} {kind} {order}: {:.0} ns at factor 1, {:.0} ns at 8, {:.0} ns at 64", times[0], times[1], times[2]);
        }
    }
}
