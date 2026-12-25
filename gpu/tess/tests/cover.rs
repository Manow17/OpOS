//! What must hold whoever judges: patches side by side fit, triangles cover the
//! domain once, and no factor makes a panic or more than factor 64 does.
//!
//! One fault is WARP's own and ours on purpose: with fractional even partitioning
//! and a factor just above 6 or 30 the places beside the middle have
//! passed it, by 1 and by up to 7 of 65536, since rounded pieces add up (3 times
//! 10923 is 32769). WARP has 6.0000267 at 21846, 32769, 32768, 32767, 43690.
//! Triangles there are turned over by as little. The frames inside a triangle are
//! rounded to 65536ths too, so where two nearly touch, a sliver between them can be
//! turned over by 1 of 65536: WARP's too, with inside factors just above a whole
//! number, such as 23.00003 of fractional odd.

mod common;
use common::*;
use opos_gputypes::shader::*;
use opos_tess::Cut;

const SETS: usize = if cfg!(debug_assertions) { 1_000 } else { 10_000 };

/// Whether a factor is one of those whose middle places have passed each other.
fn passes(partition: Partition, factor: f32) -> bool {
    partition == Partition::Even && ((factor > 6.0 && factor < 6.0001) || (factor > 30.0 && factor < 30.0064))
}

/// The points on each edge, as places along it, in rising order.
fn on_edges(domain: Domain, cut: &Cut, pieces: impl Fn(usize) -> usize) -> Vec<Vec<f32>> {
    let edges = if domain == Domain::Quad { 4 } else { 3 };
    let mut next = 0;
    (0..edges)
        .map(|edge| {
            // The border comes first, edge after edge.
            let end = next + pieces(edge);
            let mut row = cut.points[next..end].to_vec();
            row.push(if edge == edges - 1 { cut.points[0] } else { cut.points[end] });
            next = end;
            let along = |[u, v]: [f32; 2]| match (domain, edge) {
                (Domain::Quad, 0 | 2) | (_, 0) => v,
                _ => u,
            };
            let across = |[u, v]: [f32; 2]| match (domain, edge) {
                (_, 0) => u == 0.0,
                (_, 1) => v == 0.0,
                (Domain::Quad, 2) => u == 1.0,
                (Domain::Quad, _) => v == 1.0,
                _ => u + v == 1.0,
            };
            assert!(row.iter().all(|&point| across(point)));
            let mut row: Vec<f32> = row.into_iter().map(along).collect();
            if row[0] > row[1] || row[0] == 1.0 {
                row.reverse();
            }
            assert!(row[0] == 0.0 && row.last() == Some(&1.0));
            row
        })
        .collect()
}

/// An edge's points come from its factor alone, on every side of every domain,
/// and look the same from both ends: so two patches always meet.
#[test]
fn edges_fit() {
    let mut random = Random(5);
    let (mut cut, mut line) = (Cut::default(), Cut::default());
    for (partition, _) in PARTITIONS {
        for _ in 0..SETS {
            let mut factors = random.factors();
            // All of 1 is a case of its own, with corners in another order.
            factors[4] = factors[4].max(2.0);
            let rows: Vec<Vec<f32>> = factors[..4]
                .iter()
                .map(|&factor| {
                    common::cut(Domain::Line, partition, TessOutput::Point, [1.0, factor, 0.0, 0.0, 0.0, 0.0], &mut line);
                    line.points.iter().map(|p| p[0]).collect()
                })
                .collect();
            for (row, factor) in rows.iter().zip(factors) {
                let least = if passes(partition, factor) { -7.0 / 65536.0 } else { 0.0 };
                assert!(row.windows(2).all(|two| two[1] - two[0] >= least), "{partition:?} {factor}");
                assert!(row.iter().zip(row.iter().rev()).all(|(a, b)| a + b == 1.0), "{partition:?} {factors:?}");
            }
            for domain in AREAS {
                common::cut(domain, partition, TessOutput::Clockwise, factors, &mut cut);
                if !cut.points.is_empty() {
                    for (edge, row) in on_edges(domain, &cut, |edge| rows[edge].len() - 1).iter().enumerate() {
                        assert_eq!(row, &rows[edge], "{domain:?} {partition:?} {factors:?} edge {edge}");
                    }
                }
            }
        }
    }
}

/// Every triangle lies the right way round or has no area, all areas make the
/// whole domain, and each side inside belongs to two triangles, once each way:
/// no gap, no overlap, no point left out.
#[test]
fn covered_once() {
    let mut random = Random(6);
    let sets: Vec<Factors> = (0..SETS).map(|_| random.factors()).collect();
    std::thread::scope(|scope| {
        for domain in AREAS {
            for (partition, _) in PARTITIONS {
                let sets = &sets;
                scope.spawn(move || {
                    let (mut cut, mut sides) = (Cut::default(), Vec::new());
                    for &factors in sets {
                        for (output, sign) in [(TessOutput::Clockwise, 1), (TessOutput::CounterClockwise, -1)] {
                            common::cut(domain, partition, output, factors, &mut cut);
                            if !cut.points.is_empty() {
                                covers(domain, partition, factors, sign, &cut, &mut sides);
                            }
                        }
                    }
                });
            }
        }
    });
}

/// `sign` is 1 where the triangles run clockwise, -1 where they do not; `sides`
/// is only memory.
fn covers(domain: Domain, partition: Partition, factors: Factors, sign: i64, cut: &Cut, sides: &mut Vec<[u32; 2]>) {
    let what = || format!("{domain:?} {partition:?} {sign} {factors:?}");
    let at = |index: u32| cut.points[index as usize].map(|x| (x * 65536.0) as i64);
    let folds = factors.iter().any(|&f| passes(partition, f));
    // How many 65536ths a corner may be on the wrong side.
    let most = if folds { 7 } else { 0 } + i64::from(domain == Domain::Triangle);
    let mut whole = 0;
    let mut used = vec![false; cut.points.len()];
    sides.clear();
    for t in cut.indices.chunks(3) {
        let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
        // u to the right, v down: clockwise is positive.
        let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) * sign;
        if area < 0 {
            let [u, v, w] = [|[u, _]: [i64; 2]| u, |[_, v]: [i64; 2]| v, |[u, v]: [i64; 2]| u + v]
                .map(|along: fn([i64; 2]) -> i64| [a, b, c].map(along))
                .map(|[a, b, c]| a.max(b).max(c) - a.min(b).min(c));
            let long = u.max(v).max(w);
            assert!(area >= -most * long, "{}: {t:?} turned over by {area}, {long} long", what());
        }
        whole += area;
        sides.extend([[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]);
        t.iter().for_each(|&index| used[index as usize] = true);
    }
    assert_eq!(whole, if domain == Domain::Quad { 2 << 32 } else { 1 << 32 }, "{}", what());
    assert!(used.iter().all(|&used| used), "{}: a point left out", what());

    sides.sort_unstable();
    assert!(sides.windows(2).all(|two| two[0] != two[1]), "{}: a side twice", what());
    for &[a, b] in &*sides {
        let border = || {
            let ([a, b], [c, d]) = (at(a), at(b));
            let slope = domain == Domain::Triangle && a + b == 65536 && c + d == 65536;
            slope || (a == c && a % 65536 == 0) || (b == d && b % 65536 == 0)
        };
        assert!(border() || sides.binary_search(&[b, a]).is_ok(), "{}: a gap at {a}, {b}", what());
    }
}

/// Any 32 bits may stand where a factor should: `into` never grows beyond
/// what factors of 64 need.
#[test]
fn any_bits() {
    let mut random = Random(7);
    for (domain, output, ..) in SHAPES {
        let mut cut = Cut::default();
        let (mut points, mut indices) = (0, 0);
        for (partition, _) in PARTITIONS {
            common::cut(domain, partition, output, [64.0; 6], &mut cut);
            (points, indices) = (points.max(cut.points.len()), indices.max(cut.indices.len()));
        }
        assert!(points <= 65 * 65 && indices <= 6 * 64 * 64, "{domain:?} {output:?}: {points}, {indices}");
        let room = (cut.points.as_ptr(), cut.points.capacity(), cut.indices.as_ptr(), cut.indices.capacity());
        for (partition, _) in PARTITIONS {
            for _ in 0..SETS {
                let factors = [0; 6].map(|_| {
                    let bits = random.next() << 1 | random.below(2);
                    f32::from_bits(if random.below(2) == 0 { bits } else { 0x3f80_0000 + bits % 0x0400_0000 })
                });
                common::cut(domain, partition, output, factors, &mut cut);
                assert!(cut.points.len() <= points && cut.indices.len() <= indices, "{domain:?} {partition:?} {factors:?}");
            }
        }
        assert_eq!(room, (cut.points.as_ptr(), cut.points.capacity(), cut.indices.as_ptr(), cut.indices.capacity()), "{domain:?} {output:?}: moved");
    }
}

/// What Direct3D refuses gives points, and no primitive that is none.
#[test]
fn shapes_that_do_not_fit() {
    let mut cut = Cut::default();
    for (domain, output) in [(Domain::Line, TessOutput::Clockwise), (Domain::Triangle, TessOutput::Line), (Domain::Quad, TessOutput::Line)] {
        for factor in [1.0, 5.0] {
            common::cut(domain, Partition::Whole, output, [factor; 6], &mut cut);
            assert!(!cut.points.is_empty() && cut.indices.is_empty());
        }
    }
}
