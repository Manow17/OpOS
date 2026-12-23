//! Which samples are covered: against an exact reference in whole numbers,
//! and against what WARP covered (`warp/cover.cpp` recorded it).

mod common;
use common::*;
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_raster::SAMPLES;

const SIDE: u32 = 32;
const TILES: u32 = 16;
const FULL: i32 = SIDE as i32 * 256;

/// `shape` of `warp/cover.cpp`.
fn shape(r: &mut Random, set: usize) -> [[i32; 2]; 3] {
    let mut c = [[0; 2]; 3];
    c.iter_mut().flatten().for_each(|v| *v = r.between(0, FULL));
    match set {
        1 => {
            for k in 0..2 {
                let m = r.between(1024, FULL - 1024);
                c.iter_mut().for_each(|c| c[k] = m + r.between(-600, 600));
            }
        }
        8 => {
            for k in 0..2 {
                let m = r.between(1024, FULL - 1024);
                c.iter_mut().for_each(|c| c[k] = (m + r.between(-600, 600)) / 16 * 16);
            }
        }
        2 | 5 => c.iter_mut().flatten().for_each(|v| *v = *v / 64 * 64),
        3 => c.iter_mut().flatten().for_each(|v| *v = r.between(-FULL, 2 * FULL)),
        _ => {}
    }
    c
}

/// Draws each shape into a tile of its own and returns each pixel's mask,
/// tile after tile.
fn tiles(set: usize, samples: u32) -> Vec<u8> {
    let mut r = Random(0x9e3779b97f4a7c15u64.wrapping_add(set as u64 * 8 + samples as u64));
    let (vs, v) = pass(&[]);
    let (ps, p) = native(shader(Stage::Pixel, vec![], vec![io(Interpolate::Flat)]), |r| {
        for l in r.lanes() {
            r.set4(0, l, [1.0; 4]);
        }
    });
    let mut state = desc(&vs, Some(&ps), elements(1), Format::Rgba8Unorm, samples);
    state.raster.wire = set == 7;
    let (topology, count) = match set {
        4 | 5 | 8 => (Topology::Lines, 2),
        6 => (Topology::Points, 1),
        _ => (Topology::Triangles, 3),
    };
    state.topology = topology;
    let image = Image::new(SIDE * TILES, SIDE * TILES, 1, samples, Format::Rgba8Unorm, 4);
    for i in 0..TILES * TILES {
        let corners = shape(&mut r, set).map(|[x, y]| at(x as f32 / 256.0, y as f32 / 256.0, SIDE as f32, SIDE as f32, 0.5));
        let (x, y) = (i % TILES * SIDE, i / TILES * SIDE);
        let view = [Viewport { x: x as f32, y: y as f32, ..full(SIDE, SIDE) }];
        draw(&drawing(&state, &v, Some(&p), Some(&image), &view, stream(&corners, 16), count), 1);
    }
    let mut masks = Vec::new();
    for i in 0..TILES * TILES {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let (px, py) = (i % TILES * SIDE + x, i / TILES * SIDE + y);
                masks.push((0..samples).fold(0, |m, s| m | ((image.at(0, px, py, s)[3] != 0) as u8) << s));
            }
        }
    }
    masks
}

#[test]
fn warp_covers_the_same() {
    // With a file of WARP's masks (`cover coverage.txt masks.bin`) the
    // differences are shown pixel by pixel.
    let recorded = std::env::var("OPOS_WARP_MASKS").ok().map(|f| std::fs::read(f).unwrap());
    let tile = (SIDE * SIDE) as usize;
    let mut wrong = 0;
    for (i, line) in include_str!("warp/coverage.txt").lines().enumerate() {
        let mut words = line.split(' ');
        let (set, samples) = (words.next().unwrap().parse().unwrap(), words.next().unwrap().parse().unwrap());
        let masks = tiles(set, samples);
        let hash = |m: &[u8]| format!("{:08x}", m.iter().fold(2166136261u32, |h, &m| (h ^ m as u32).wrapping_mul(16777619)));
        let bad = masks.chunks(tile * 8).zip(words).filter(|(m, h)| hash(m) != *h).count();
        // WARP cuts triangles at the viewport's border and rounds the new
        // corners; it rounds the corners of thick lines a little differently;
        // and it draws one or the other pixel where a thin line passes exactly
        // between two (ends on quarters: often).
        let allowed = match (set, samples) {
            (3, _) => 32,
            (5, 1) => 13,
            (8, 1) | (4 | 5 | 7, 2..) => 3,
            _ => 0,
        };
        if bad > 0 {
            println!("set {set}, {samples} samples: {bad} of 32 groups differ, {allowed} may");
            wrong += (bad > allowed) as u32;
        }
        if let Some(r) = &recorded {
            let r = &r[i * masks.len()..][..masks.len()];
            let tiles: Vec<usize> = (0..masks.len() / tile).filter(|t| r[t * tile..][..tile] != masks[t * tile..][..tile]).collect();
            println!("set {set}, {samples} samples: tiles {tiles:?}");
            for &t in tiles.iter().take(4) {
                let mut random = Random(0x9e3779b97f4a7c15u64.wrapping_add(set as u64 * 8 + samples as u64));
                let mut c = shape(&mut random, set);
                (0..t).for_each(|_| c = shape(&mut random, set));
                println!("  tile {t}: {:?}", c.map(|c| c.map(|v| v as f32 / 256.0)));
                for k in (0..tile).filter(|k| r[t * tile + k] != masks[t * tile + k]).take(6) {
                    println!("    ({}, {}): WARP {:02x}, here {:02x}", k % SIDE as usize, k / SIDE as usize, r[t * tile + k], masks[t * tile + k]);
                }
            }
        }
    }
    assert_eq!(wrong, 0);
}

/// Whether a triangle covers a point, by the definition: inside, or on a top
/// or left side. Nothing is rounded.
fn covers(c: &[[i64; 2]; 3], x: i64, y: i64) -> bool {
    let side = |a: [i64; 2], b: [i64; 2]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let area = (c[1][0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[1][1] - c[0][1]) * (c[2][0] - c[0][0]);
    if area == 0 {
        return false;
    }
    let c = if area > 0 { *c } else { [c[0], c[2], c[1]] };
    (0..3).all(|i| {
        let (a, b) = (c[i], c[(i + 1) % 3]);
        let e = side(a, b);
        let top = a[1] == b[1] && b[0] > a[0];
        let left = b[1] < a[1];
        e > 0 || e == 0 && (top || left)
    })
}

#[test]
fn a_million_triangles_are_exact() {
    // Each triangle has a layer of its own; a target of 72 pixels has four
    // bins, one of 24 has one.
    const EACH: usize = 1000;
    let jobs: Vec<u64> = (0..1000).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        loop {
            let Some(&job) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { return };
            let samples = [1, 2, 4, 8][job as usize % 4];
            let side = if job % 25 == 0 { 72 } else { 20 };
            let mut r = Random(0x1234_5678_9abc_def1 ^ job << 32 | 1);
            let full_side = side * 256;
            let corners: Vec<[[i64; 2]; 3]> = (0..EACH)
                .map(|_| {
                    let kind = r.next() % 7;
                    let mid = [r.between(0, full_side), r.between(0, full_side)];
                    // A side through the target, from one end of what vertices are
                    // cut to towards the other: the largest numbers there are.
                    let least = -16384 * 256;
                    let far = [r.between(least, -least), if r.next() % 2 == 0 { least } else { -least }];
                    core::array::from_fn(|corner| {
                        core::array::from_fn(|k| {
                            let v = match kind {
                                6 if corner == 0 => far[k],
                                6 if corner == 1 => 2 * mid[k] - far[k],
                                6 => [least, 32767 * 256, r.between(least, 32767 * 256)][r.next() as usize % 3],
                                0 => r.between(0, full_side),
                                1 => mid[k] + r.between(-300, 300),
                                2 => r.between(0, full_side) / 128 * 128,
                                3 => r.between(0, full_side) / 16 * 16,
                                4 => r.between(-4 * full_side, 5 * full_side),
                                _ => mid[k] + r.between(-40, 40) * if k == 0 { 64 } else { 3 },
                            };
                            v as i64
                        })
                    })
                })
                .collect();
            // Two to the seventh as the viewport: every corner is exact.
            let data: Vec<[f32; 4]> = corners.iter().enumerate().flat_map(|(i, c)| c.map(|[x, y]| [x as f32 / 256.0 / 64.0 - 1.0, 1.0 - y as f32 / 256.0 / 64.0, i as f32, 0.0])).collect();
            let (vs, v) = native(shader(Stage::Vertex, vec![io(Interpolate::Flat)], vec![sys(Sys::Position), sys(Sys::Layer)]), |r| {
                for l in r.lanes() {
                    r.set4(0, l, [r.f(0, 0, l), r.f(0, 1, l), 0.5, 1.0]);
                    r.set(1, 0, l, r.f(0, 2, l) as u32);
                }
            });
            let (ps, p) = native(shader(Stage::Pixel, vec![], vec![io(Interpolate::Flat)]), |r| {
                for l in r.lanes() {
                    r.set(0, 0, l, 1);
                }
            });
            let mut state = desc(&vs, Some(&ps), elements(1), Format::R8Uint, samples);
            state.targets[0].format = Format::Rgba8Uint;
            let image = Image::new(side as u32, side as u32, EACH as u32, samples, Format::Rgba8Uint, 4);
            let view = [full(128, 128)];
            let counts = draw(&drawing(&state, &v, Some(&p), Some(&image), &view, stream(&data, 16), data.len() as u32), 1);
            let mut total = 0;
            for (i, c) in corners.iter().enumerate() {
                for y in 0..side {
                    for x in 0..side {
                        for (s, o) in SAMPLES[samples.trailing_zeros() as usize].iter().enumerate() {
                            let want = covers(c, (x * 256 + 128 + o[0] * 16) as i64, (y * 256 + 128 + o[1] * 16) as i64);
                            let got = image.at(i as u32, x as u32, y as u32, s as u32)[0] != 0;
                            assert_eq!(got, want, "job {job}, triangle {i} {c:?}, pixel {x}, {y}, sample {s} of {samples}");
                            total += want as u64;
                        }
                    }
                }
            }
            assert_eq!(counts.samples, total);
        }
    };
    std::thread::scope(|s| (0..8).for_each(|_| drop(s.spawn(work))));
}
