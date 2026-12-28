//! What is wrong with a shader is said with the number, line and column
//! that Microsoft's compiler says it with.
//!
//! `mistakes.txt` is the output of `win/d3d/hlsl/windows/facts.cpp -m`.

mod common;

use common::{Asked, all, folder, read_or};

/// Files of which something else is said, and why.
const OTHERWISE: [&str; 4] = [
    // fxc works out that threads write the same place: X3694 and X3695. Ours lets them.
    "compute-race",
    "compute-race-shared",
    // The total is too large as well; fxc finds the variable without a value first.
    "compute-shared-large",
    // A loop that ends when a pixel says so, with a gradient in it: fxc has to unroll it
    // and cannot (X3511). Ours keeps the loop.
    "loop-gradient-while",
];

/// The place and the number of each error, once: `(1,2-3): X3000`. Whether it
/// compiles is told by there being none. (Warnings are the matter of `facts.rs`.)
fn errors(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some((place, rest)) = line.split_once("error X") else { continue };
        let place = place.find('(').map_or("", |at| &place[at..]);
        let one = format!("{place}X{}", rest.split(':').next().unwrap_or(""));
        if !all.contains(&one) {
            all.push(one);
        }
    }
    all
}

#[test]
fn same_mistakes_as_fxc() {
    let said = String::from_utf8(read_or("mistakes.txt", "OPOS_HLSL_MISTAKES")).unwrap().replace('\r', "");
    let parts: Vec<(Asked, &str)> = said.split("== ").skip(1).map(|part| {
        let (head, rest) = part.split_once('\n').unwrap();
        let (file, profile) = head.split_once(' ').unwrap();
        (Asked::of(&folder().join("mistakes").join(file), profile), rest)
    }).collect();
    let wrong = all(&parts, |(asked, theirs)| {
        let ours = asked.read().map_or_else(|text| text, |made| made.1);
        let same = errors(&ours) == errors(theirs) || OTHERWISE.contains(&asked.name().trim_end_matches(".hlsl"));
        (!same).then(|| format!("{asked}:\nours:\n{ours}fxc:\n{theirs}"))
    });
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), parts.len(), wrong.join("\n"));
}
