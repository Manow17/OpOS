//! WARP as judge: each corner of each primitive, to the bit, in its order.
//!
//! `tests/data/warp.bin` holds what WARP made of the first `KEPT` sets of
//! factors, a hash for each. The ignored tests ask WARP itself and need Windows:
//! build `windows/judge.cpp` as its head says and name it in `OPOS_TESS_JUDGE`.
//!
//!   cargo test --release -p opos-tess --test warp -- --ignored --skip record
//!   cargo test --release -p opos-tess --test warp -- --ignored record

mod common;
use common::*;
use opos_tess::Cut;
use std::process::Command;

const KEPT: usize = 400;
const DATA: &[u8] = include_bytes!("data/warp.bin");

/// The judge's: FNV-1a over the words of all corners.
fn hash(cut: &Cut) -> u64 {
    let corners = cut.indices.iter().flat_map(|&at| cut.points[at as usize]);
    corners.fold(0xcbf29ce484222325, |hash, x| (hash ^ u64::from(x.to_bits())).wrapping_mul(0x100000001b3))
}

/// What WARP makes of `sets`: how many corners, and their hash.
fn judge(domain: &str, partition: &str, output: &str, sets: &[Factors]) -> Vec<(u32, u64)> {
    let exe = std::env::var("OPOS_TESS_JUDGE").expect("OPOS_TESS_JUDGE names the judge");
    let name = std::env::temp_dir().join(format!("opos-tess-{}-{domain}-{partition}-{output}", std::process::id()));
    let (asked, said) = (name.with_extension("in"), name.with_extension("out"));
    std::fs::write(&asked, sets.iter().flatten().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>()).unwrap();
    let ran = Command::new(exe).args([domain, partition, output]).args([&asked, &said]).status().unwrap();
    let bytes = std::fs::read(&said);
    let _ = (std::fs::remove_file(&asked), std::fs::remove_file(&said));
    assert!(ran.success(), "the judge failed");
    let answers: Vec<_> = bytes.unwrap().chunks(16).map(|c| (u32::from_le_bytes(c[..4].try_into().unwrap()), u64::from_le_bytes(c[8..].try_into().unwrap()))).collect();
    assert_eq!(answers.len(), sets.len());
    answers
}

/// Every partition of a shape, each on its own thread.
fn compare(domain: &str, output: &str) {
    let (kind, order, ..) = *SHAPES.iter().find(|s| (s.2, s.3) == (domain, output)).unwrap();
    let mut sets = factors(10_000);
    // Every count of pieces outside against every one inside.
    sets.extend((0..64 * 64).map(|n| [n % 64, n * 7 % 64, n * 13 % 64, n * 29 % 64, n / 64, (n / 64 + n) % 64].map(|f| f as f32 + 1.0)));
    std::thread::scope(|scope| {
        for (partition, name) in PARTITIONS {
            let sets = &sets;
            scope.spawn(move || {
                let mut cut = Cut::default();
                let (mut wrong, mut corners) = (Vec::new(), 0);
                for (set, (count, theirs)) in sets.iter().zip(judge(domain, name, output, sets)) {
                    common::cut(kind, partition, order, *set, &mut cut);
                    corners += u64::from(count);
                    if (cut.indices.len() as u32, hash(&cut)) != (count, theirs) {
                        wrong.push((*set, cut.indices.len(), count));
                    }
                }
                println!("{domain} {name} {output}: {} sets, {corners} corners, {} wrong", sets.len(), wrong.len());
                assert!(wrong.is_empty(), "{domain} {name} {output}: {:?}", &wrong[..wrong.len().min(5)]);
            });
        }
    });
}

macro_rules! live {
    ($($name:ident: $domain:literal, $output:literal;)*) => {$(
        #[test]
        #[ignore = "asks WARP: Windows only"]
        fn $name() {
            compare($domain, $output);
        }
    )*};
}
live! {
    lines_as_points: "line", "point";
    lines: "line", "line";
    triangle_points: "triangle", "point";
    triangles_clockwise: "triangle", "cw";
    triangles_counter: "triangle", "ccw";
    quad_points: "quad", "point";
    quads_clockwise: "quad", "cw";
    quads_counter: "quad", "ccw";
}

#[test]
#[ignore = "asks WARP and writes tests/data/warp.bin"]
fn record() {
    let sets = factors(KEPT);
    let all = SHAPES.iter().flat_map(|&(_, _, domain, output)| PARTITIONS.map(|(_, partition)| judge(domain, partition, output, &sets)));
    let bytes: Vec<u8> = all.flatten().flat_map(|(_, hash)| hash.to_le_bytes()).collect();
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/warp.bin"), bytes).unwrap();
}

#[test]
fn as_warp_did() {
    let (sets, mut cut) = (factors(KEPT), Cut::default());
    let mut hashes = DATA.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap()));
    for (domain, output, ..) in SHAPES {
        for (partition, _) in PARTITIONS {
            for &set in &sets {
                common::cut(domain, partition, output, set, &mut cut);
                assert_eq!(Some(hash(&cut)), hashes.next(), "{domain:?} {partition:?} {output:?} {set:?}");
            }
        }
    }
    assert_eq!(hashes.next(), None);
}
