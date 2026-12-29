//! Whether a shader of ours did what one of Microsoft's compiler did on WARP.

use crate::recorded::compare::differences;
use crate::recorded::record::{Case, Chunks};

/// Where fxc's ways to compile a shader differ from each other: a word is right
/// if one of them has it. 90 words in all.
const EITHER: [&str; 4] = [
    "cs float-compare", // optimized, `!(a < b)` is `a >= b`, of a NaN too
    "cs float-dot",     // the sign of a 0
    "cs half",          // the sign of a 0
    "cs int-compare",   // optimized, `a < b || !(u < v)` is always true, as if both had signs
];

/// Stage, name and model of a case, whatever way it was compiled.
pub fn shader(case: &Case) -> [&str; 3] {
    let mut words = case.name.split(' ');
    [(); 3].map(|_| words.next().unwrap_or_default())
}

/// The words that differ from what `case`, one of `all`, wrote.
pub fn compare(all: &[Case], case: &Case, ours: Chunks, start: &Chunks) -> Option<String> {
    let [stage, name, _] = shader(case);
    let mut d = differences(case, &ours, start);
    let either = EITHER.contains(&&format!("{stage} {name}")[..]);
    for other in all.iter().filter(|c| either && shader(c)[..2] == shader(case)[..2] && c.samples == case.samples) {
        if d.is_empty() {
            break;
        }
        let wrong = differences(other, &ours, start);
        d.retain(|x| wrong.iter().any(|y| (x.0, x.1, x.2) == (y.0, y.1, y.2)));
    }
    let first = d.iter().take(4).map(|&(kind, n, k, a, b)| format!(" {kind}{n}[{k}] {a:#x} not {b:#x} ({} {})", f32::from_bits(a), f32::from_bits(b)));
    (!d.is_empty()).then(|| format!("{}: {} words differ:{}", case.name, d.len(), first.collect::<String>()))
}
