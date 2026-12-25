//! What a pixel shader asks for beyond its plain inputs, and what it says
//! beyond colour and depth: inputs taken elsewhere, corners, barycentrics, the
//! count of samples, the stencil's reference. The shaders are Rust functions
//! that call `Call::help` as compiled code does; one is interpreted.

mod common;
use common::*;
use opos_gputypes::front::slot::{BARYCENTRIC, BARYCENTRIC_LINEAR};
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_raster::{Counts, Drawing, SAMPLES};
use opos_shader::Builder;
use opos_shader::run::{Call, Help, LANES, Lanes, Program, interpret};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

const SIDE: u32 = 64;
const F: Format = Format::Rgba32Float;
/// With and without perspective by turns: centre, centroid, sample.
const KINDS: [Interpolate; 6] = [Interpolate::Smooth, Interpolate::Linear, Interpolate::Centroid, Interpolate::LinearCentroid, Interpolate::Sample, Interpolate::LinearSample];
const UNUSED: Io = Io { mask: 0, kind: Interpolate::Flat, system: None };

/// `how` of `Help::at`.
const CENTROID: u32 = 0;
const SAMPLE: u32 = 1;
const OFFSET: u32 = 2;
const CORNER: u32 = 3;

/// A position and four numbers.
type Vertex = [[f32; 4]; 2];

/// Draws over `SIDE` x `SIDE` pixels. The vertex shader puts a vertex's four
/// numbers into each of `slots` slots, from 1 on.
fn paint(vertices: &[Vertex], slots: usize, ps: &Arc<Shader>, p: &dyn Program, state: &dyn Fn(&mut GraphicsDesc), change: &dyn Fn(&mut Drawing)) -> (Image, Counts) {
    let mut outputs = vec![io(Interpolate::Smooth); slots + 1];
    outputs[0].system = Some(Sys::Position);
    let (vs, v) = native(shader(Stage::Vertex, vec![io(Interpolate::Flat); 2], outputs), move |r| {
        for l in r.lanes() {
            for c in 0..4 {
                let (position, number) = (r.word(0, c, l), r.word(1, c, l));
                r.set(0, c, l, position);
                (1..=slots).for_each(|s| r.set(s, c, l, number));
            }
        }
    });
    let mut desc = desc(&vs, Some(ps), elements(2), F, 1);
    state(&mut desc);
    let image = Image::new(SIDE, SIDE, 1, desc.samples, F, 16);
    let views = [full(SIDE, SIDE)];
    let mut d = drawing(&desc, &v, Some(p), Some(&image), &views, stream(vertices, 32), vertices.len() as u32);
    change(&mut d);
    let counts = draw(&d, 1);
    (image, counts)
}

/// A pixel shader that has an `Op::InputAt` and reads what the tests need.
fn asks(inputs: Vec<Io>) -> Shader {
    use SysValue::*;
    let mut s = asking(shader(Stage::Pixel, inputs, vec![io(Interpolate::Flat)]), &[PositionX, PositionY, FrontFace, SampleIndex, PrimitiveId]);
    s.blocks[0].push(Inst { first: Value(0), count: 1, op: Op::InputAt { slot: 0, component: 0, at: At::Centroid } });
    s
}

/// `Op::InputAt` of the lanes that live; the others stay as they are.
fn ask(r: &Run, slot: usize, c: usize, how: u32, x: [u32; LANES], y: [u32; LANES]) -> Lanes {
    const UNTOUCHED: u32 = 0x5555_5555;
    let call: &Call = &*r.call;
    let mut out = [UNTOUCHED; LANES];
    // SAFETY: the shader has the operation and declares the component.
    unsafe { ((*call.help).at)(call, slot as u32, c as u32, how, &x, &y, call.live, &mut out) };
    assert!((0..LANES).all(|l| call.live >> l & 1 != 0 || out[l] == UNTOUCHED));
    out
}

/// Vertices all over the picture and beyond it, near and far, with w from
/// `low` on: below 0 they lie behind the eye.
fn wild(r: &mut Random, count: u32, low: f32) -> Vec<Vertex> {
    (0..count)
        .map(|_| {
            let w = low + r.unit() * (2.5 - low);
            let size = w.abs();
            [[(r.unit() * 2.6 - 1.3) * size, (r.unit() * 2.6 - 1.3) * size, (r.unit() * 1.4 - 0.2) * size, w], std::array::from_fn(|_| r.unit())]
        })
        .collect()
}

/// The vertices of a primitive in the program's order.
fn corners(t: Topology, p: u32) -> [usize; 3] {
    match t {
        Topology::Points => [p; 3],
        Topology::Lines => [p * 2, p * 2 + 1, p * 2],
        Topology::LineStrip => [p, p + 1, p],
        Topology::Triangles => [p * 3, p * 3 + 1, p * 3 + 2],
        Topology::TriangleStrip if p.is_multiple_of(2) => [p, p + 1, p + 2],
        Topology::TriangleStrip => [p, p + 2, p + 1],
        Topology::TriangleFan => [p + 1, p + 2, 0],
        _ => unreachable!("no test draws them"),
    }
    .map(|v| v as usize)
}

/// Every way to draw: what, and whether only its lines.
const WAYS: [(Topology, bool); 7] = [
    (Topology::Triangles, false),
    (Topology::TriangleStrip, false),
    (Topology::TriangleFan, false),
    (Topology::Triangles, true),
    (Topology::Lines, false),
    (Topology::LineStrip, false),
    (Topology::Points, false),
];

fn way(topology: Topology, wire: bool, samples: u32) -> impl Fn(&mut GraphicsDesc) {
    move |s| (s.topology, s.raster.wire, s.samples) = (topology, wire, samples)
}

/// How much of each corner of a triangle is at a place on the screen, by the
/// book, in f64: with perspective, and without. Wherever its corners are.
fn shares(t: [&Vertex; 3], x: f64, y: f64) -> [[f64; 3]; 2] {
    let half = SIDE as f64 / 2.0;
    let at = [x / half - 1.0, 1.0 - y / half, 1.0];
    let p = t.map(|v| [v[0][0] as f64, v[0][1] as f64, v[0][3] as f64]);
    let e: [f64; 3] = std::array::from_fn(|k| {
        let (a, b) = (p[(k + 1) % 3], p[(k + 2) % 3]);
        (0..3).map(|i| at[i] * (a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])).sum()
    });
    let whole = |e: [f64; 3]| e.map(|v| v / e.iter().sum::<f64>());
    [whole(e), whole(std::array::from_fn(|k| e[k] * p[k][2]))]
}

fn position(r: &Run, l: usize) -> [f64; 2] {
    [SysValue::PositionX, SysValue::PositionY].map(|v| f32::from_bits(r.system(v, l)) as f64)
}

#[test]
fn elsewhere_is_where_the_kinds_are() {
    let mut random = Random(41);
    for samples in [1, 2, 4, 8u32] {
        let places = SAMPLES[samples.trailing_zeros() as usize];
        for (topology, wire) in WAYS {
            // Only two kinds of the six make the shader run for each sample.
            for kinds in [&KINDS[..4], &KINDS[..]] {
                let vertices = wild(&mut random, 60, -0.5);
                let (lanes, cut) = (AtomicU32::new(0), AtomicU32::new(0));
                let mut inputs = vec![UNUSED];
                inputs.extend(kinds.iter().map(|&k| io(k)));
                let (ps, p) = native(asks(inputs), |r| {
                    let zero = [0; LANES];
                    let own: Lanes = std::array::from_fn(|l| r.system(SysValue::SampleIndex, l));
                    let same = |got: Lanes, slot: usize, c: usize, what: &str| {
                        for l in r.lanes() {
                            assert_eq!(got[l], r.word(slot, c, l), "{what}, {samples} samples, {topology:?}, slot {slot}, component {c}");
                        }
                    };
                    for c in 0..4 {
                        for i in 0..2 {
                            // Where a slot is taken otherwise does not matter.
                            for slot in (1 + i..=kinds.len()).step_by(2) {
                                same(ask(r, slot, c, OFFSET, zero, zero), 1 + i, c, "centre");
                                same(ask(r, slot, c, CENTROID, zero, zero), 3 + i, c, "centroid");
                                if kinds.len() == 6 {
                                    same(ask(r, slot, c, SAMPLE, own, zero), 5 + i, c, "sample");
                                }
                            }
                            for (n, place) in places.iter().enumerate() {
                                let [x, y] = place.map(|v| [v as u32; LANES]);
                                assert_eq!(ask(r, 1 + i, c, SAMPLE, [n as u32; LANES], zero), ask(r, 1 + i, c, OFFSET, x, y), "sample {n} of {samples}");
                            }
                        }
                    }
                    for l in r.lanes() {
                        lanes.fetch_add(1, Ordering::Relaxed);
                        let behind = corners(topology, r.system(SysValue::PrimitiveId, l)).iter().any(|&v| vertices[v][0][3] < 0.0);
                        cut.fetch_add(behind as u32, Ordering::Relaxed);
                    }
                });
                paint(&vertices, 6, &ps, &p, &way(topology, wire, samples), &|_| ());
                drop(p);
                assert!(lanes.into_inner() > if topology == Topology::Points { 20 } else { 100 }, "{topology:?}");
                assert!(topology != Topology::Triangles || wire || cut.into_inner() > 0, "nothing was cut");
            }
        }
    }
}

#[test]
fn offsets_are_right() {
    // Corners on the grid of 1/256 pixel, so that nothing is rounded.
    let mut r = Random(42);
    let mut vertices: Vec<Vertex> = Vec::new();
    while vertices.len() < 120 {
        let places: [[f32; 2]; 3] = std::array::from_fn(|_| [0; 2].map(|_| r.between(0, 256 * SIDE as i32) as f32 / 256.0));
        let [a, b, c] = places;
        if ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() > 400.0 {
            vertices.extend(places.map(|[x, y]| {
                let w = 1.0 + r.unit() * 2.0;
                [at(x, y, SIDE as f32, SIDE as f32, 0.5).map(|v| v * w), std::array::from_fn(|_| r.unit())]
            }));
        }
    }
    for samples in [1, 4] {
        let seen = AtomicU32::new(0);
        let (ps, p) = native(asks(vec![UNUSED, io(Interpolate::Smooth), io(Interpolate::Linear)]), |r| {
            // Numbers full of garbage: the low four bits count.
            let odd = |k: u32| -> Lanes { std::array::from_fn(|l| ((r.system(SysValue::PositionX, l) >> 11) * 31 + (r.system(SysValue::PositionY, l) >> 13) * 7 + l as u32 + k).wrapping_mul(0x9e37_79b1).rotate_left(9)) };
            let (x, y) = (odd(0), odd(100));
            let far = |v: u32| [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0, -1.0][v as usize % 16] / 16.0;
            for c in 0..4 {
                let got = [1, 2].map(|slot| ask(r, slot, c, OFFSET, x, y));
                for l in r.lanes().filter(|&l| !r.helper(l)) {
                    let [px, py] = position(r, l);
                    let of = corners(Topology::Triangles, r.system(SysValue::PrimitiveId, l)).map(|v| &vertices[v]);
                    let shares = shares(of, px + far(x[l]), py + far(y[l]));
                    for (got, share) in got.iter().zip(shares) {
                        let want: f64 = (0..3).map(|k| share[k] * of[k][1][c] as f64).sum();
                        let got = f32::from_bits(got[l]) as f64;
                        assert!((got - want).abs() < 1e-4, "{got}, not {want}, at {px} {py} by {} {}", far(x[l]), far(y[l]));
                    }
                    seen.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        paint(&vertices, 2, &ps, &p, &way(Topology::Triangles, false, samples), &|_| ());
        drop(p);
        assert!(seen.into_inner() > 10000);
    }
}

#[test]
fn corners_are_the_programs() {
    let mut random = Random(43);
    for samples in [1, 4] {
        for (topology, wire) in WAYS {
            let vertices = wild(&mut random, 90, -0.5);
            // Faces seen, primitives with a corner behind the eye.
            let [front, back, cut] = [0; 3].map(AtomicU32::new);
            let (ps, p) = native(asks(vec![UNUSED, io(Interpolate::Smooth), io(Interpolate::Linear), io(Interpolate::Flat)]), |r| {
                let zero = [0; LANES];
                for c in 0..4 {
                    let of = |l: usize, k: usize| vertices[corners(topology, r.system(SysValue::PrimitiveId, l))[k]][1][c].to_bits();
                    for k in 0..3 {
                        for slot in 1..4 {
                            let got = ask(r, slot, c, CORNER, [k as u32; LANES], zero);
                            r.lanes().for_each(|l| assert_eq!(got[l], of(l, k), "corner {k}, {topology:?}, wire: {wire}"));
                        }
                    }
                    // Each lane its own.
                    let got = ask(r, 1, c, CORNER, std::array::from_fn(|l| l as u32 % 3), zero);
                    r.lanes().for_each(|l| assert_eq!(got[l], of(l, l % 3)));
                    // A flat input is what the first has, wherever it is taken.
                    for how in [CENTROID, SAMPLE, OFFSET] {
                        let got = ask(r, 3, c, how, [3; LANES], [5; LANES]);
                        r.lanes().for_each(|l| assert_eq!([got[l], r.word(3, c, l)], [of(l, 0); 2]));
                    }
                }
                for l in r.lanes() {
                    let face = if r.system(SysValue::FrontFace, l) != 0 { &front } else { &back };
                    face.fetch_add(1, Ordering::Relaxed);
                    let behind = corners(topology, r.system(SysValue::PrimitiveId, l)).iter().any(|&v| vertices[v][0][3] < 0.0);
                    cut.fetch_add(behind as u32, Ordering::Relaxed);
                }
            });
            paint(&vertices, 3, &ps, &p, &way(topology, wire, samples), &|_| ());
            drop(p);
            let seen = [front, back, cut].map(|n| n.into_inner() > 0);
            assert_eq!(seen, if sides(topology) == 3 { [true; 3] } else { [true, false, seen[2]] }, "{topology:?}");
        }
    }
}

fn sides(t: Topology) -> u32 {
    match t {
        Topology::Points => 1,
        Topology::Lines | Topology::LineStrip => 2,
        _ => 3,
    }
}

#[test]
fn a_bundle_of_two_primitives() {
    // Triangles over one pixel each: every quad has another one. The first has
    // no area, so that the last of the first chunk (of 1024) shares its bundle
    // with the first of the next.
    let count = 1500u32;
    let vertices: Vec<Vertex> = (0..count)
        .flat_map(|i| {
            let (x, y) = ((i % 61) as f32, (i / 61 * 2 % 64) as f32);
            let size = if i == 0 { 0.0 } else { 1.2 };
            [[0.0, 0.0], [size, 0.0], [0.0, size]].map(|[dx, dy]| [x + 0.1 + dx, y + 0.1 + dy])
        })
        .enumerate()
        .map(|(i, [x, y])| [at(x, y, SIDE as f32, SIDE as f32, 0.5), [i as f32, x, y, 1.0]])
        .collect();
    let (seen, across) = (AtomicU32::new(0), AtomicU32::new(0));
    let weights = Io { mask: 7, kind: Interpolate::Smooth, system: Some(Sys::Barycentric) };
    for inputs in [vec![UNUSED, io(Interpolate::Smooth)], vec![UNUSED, io(Interpolate::Smooth), weights]] {
        let (ps, p) = native(asks(inputs), |r| {
            let id = |l: usize| r.system(SysValue::PrimitiveId, l);
            let zero = [0; LANES];
            for k in 0..3 {
                let got = ask(r, 1, 0, CORNER, [k; LANES], zero);
                r.lanes().for_each(|l| assert_eq!(f32::from_bits(got[l]), (id(l) * 3 + k) as f32));
            }
            for c in 0..4 {
                let got = ask(r, 1, c, OFFSET, zero, zero);
                r.lanes().for_each(|l| assert_eq!(got[l], r.word(1, c, l)));
            }
            seen.fetch_add(r.lanes().filter(|&l| !r.helper(l)).count() as u32, Ordering::Relaxed);
            across.fetch_add((r.call.live == 0xff && (id(0), id(4)) == (1023, 1024)) as u32, Ordering::Relaxed);
        });
        paint(&vertices, 1, &ps, &p, &|_| (), &|_| ());
    }
    assert_eq!((seen.into_inner(), across.into_inner()), (2 * (count - 1), 2));
}

#[test]
fn samples_that_do_not_exist() {
    // Which one is meant instead: measured on WARP.
    for (samples, instead) in [(1, 0), (2, 1), (4, 0), (8, 7u32)] {
        let (ps, p) = native(asks(vec![UNUSED, io(Interpolate::Smooth), io(Interpolate::Linear)]), |r| {
            for slot in 1..3 {
                let want = ask(r, slot, 0, SAMPLE, [instead; LANES], [0; LANES]);
                for n in [samples, samples + 1, 8, 9, 100, 1 << 31, u32::MAX] {
                    assert_eq!(ask(r, slot, 0, SAMPLE, [n; LANES], [0; LANES]), want, "sample {n} of {samples}");
                }
            }
        });
        let counts = paint(&wild(&mut Random(44), 30, 0.5), 2, &ps, &p, &way(Topology::Triangles, false, samples), &|_| ()).1;
        assert!(counts.samples > 1000);
    }
}

/// The samples of a view that says them itself.
unsafe extern "C" fn of_a_view(_: *const Call, view: *const Lanes, live: u32, out: *mut Lanes) {
    for l in (0..LANES).filter(|l| live >> l & 1 != 0) {
        // SAFETY: two times eight lanes, from `samples_are_counted`.
        unsafe { (*out)[l] = (*view)[l] + 70 };
    }
}
static VIEWS: Help = Help { samples: of_a_view, ..opos_shader::run::REFUSED };

#[test]
fn samples_are_counted() {
    for (samples, bound) in [1, 2, 4, 8u32].into_iter().flat_map(|n| [(n, true), (n, false)]) {
        // Without a target only a side effect lets the shader run.
        let want = if bound { samples } else { 1 };
        let runs = AtomicU32::new(0);
        let mut s = shader(Stage::Pixel, vec![], vec![io(Interpolate::Flat)]);
        s.blocks[0].push(Inst { first: Value(0), count: 0, op: Op::Store { to: Place::Shared, at: Value(0), values: [Value(0); 4], count: 1 } });
        let (ps, p) = native(s, |r| {
            runs.fetch_add(1, Ordering::Relaxed);
            let call: &Call = &*r.call;
            let view: Lanes = std::array::from_fn(|l| l as u32);
            let (mut targets, mut texture) = ([9; LANES], [9; LANES]);
            // SAFETY: lanes, or null where that is allowed.
            unsafe {
                ((*call.help).samples)(call, std::ptr::null(), call.live, &mut targets);
                ((*call.help).samples)(call, &view, call.live, &mut texture);
            }
            for l in 0..LANES {
                let live = call.live >> l & 1 != 0;
                assert_eq!([targets[l], texture[l]], if live { [want, l as u32 + 70] } else { [9; 2] });
            }
        });
        paint(&wild(&mut Random(45), 30, 0.5), 0, &ps, &p, &way(Topology::Triangles, false, samples), &|d| {
            d.help = &VIEWS;
            if !bound {
                d.color[0] = None;
            }
        });
        drop(p);
        assert!(runs.into_inner() > 100);
    }
}

#[test]
fn barycentrics_make_the_other_inputs() {
    let mut random = Random(46);
    for (i, kind) in KINDS.into_iter().enumerate() {
        for samples in [1, 4] {
            for (topology, wire) in WAYS {
                // What is behind the eye goes without end where there is no
                // perspective.
                let vertices = wild(&mut random, 60, if i % 2 == 0 { -0.5 } else { 0.4 });
                let mut inputs = vec![UNUSED; BARYCENTRIC_LINEAR as usize + 1];
                let weights = Io { mask: 7, kind, system: Some(Sys::Barycentric) };
                // The vertex shader's slot 2 holds something else.
                (inputs[1], inputs[2], inputs[BARYCENTRIC as usize]) = (io(kind), weights, weights);
                inputs[BARYCENTRIC_LINEAR as usize] = Io { kind: Interpolate::Flat, ..weights };
                let seen = AtomicU32::new(0);
                let (ps, p) = native(asks(inputs), |r| {
                    let zero = [0; LANES];
                    let own: Lanes = std::array::from_fn(|l| r.system(SysValue::SampleIndex, l));
                    let how = [OFFSET, CENTROID, SAMPLE][i / 2];
                    for c in 0..3 {
                        let place = ask(r, 2, c, how, if how == SAMPLE { own } else { zero }, zero);
                        for l in r.lanes() {
                            let of = [r.word(2, c, l), r.word(BARYCENTRIC as usize, c, l)];
                            assert_eq!(of, [place[l]; 2], "{kind:?}");
                            assert_eq!(r.f(BARYCENTRIC_LINEAR as usize, c, l), [1.0, 0.0, 0.0][c], "flat");
                        }
                        for k in 0..sides(topology) as usize {
                            let corner = ask(r, 2, c, CORNER, [k as u32; LANES], zero);
                            r.lanes().for_each(|l| assert_eq!(f32::from_bits(corner[l]), (c == k) as u32 as f32, "{topology:?}"));
                        }
                    }
                    for l in r.lanes().filter(|&l| !r.helper(l)) {
                        let b: [f64; 3] = std::array::from_fn(|c| r.f(2, c, l) as f64);
                        match sides(topology) {
                            1 => assert_eq!(b, [1.0, 0.0, 0.0]),
                            2 => assert_eq!(b[2], 0.0),
                            _ => {}
                        }
                        // With more samples the centre may lie outside of what
                        // is drawn, far away in terms of a thin triangle.
                        let most = if samples == 1 { 1e-5 } else { 1e-3 } * (1.0 + b.iter().map(|v| v.abs()).sum::<f64>());
                        assert!((b.iter().sum::<f64>() - 1.0).abs() < most, "{b:?}");
                        let of = corners(topology, r.system(SysValue::PrimitiveId, l)).map(|v| &vertices[v]);
                        for c in 0..4 {
                            let want: f64 = (0..3).map(|k| b[k] * of[k][1][c] as f64).sum();
                            let got = r.f(1, c, l) as f64;
                            assert!((got - want).abs() < most, "{kind:?}, {topology:?}, {samples} samples: {got}, {b:?} make {want}");
                        }
                        seen.fetch_add(1, Ordering::Relaxed);
                    }
                });
                paint(&vertices, 2, &ps, &p, &way(topology, wire, samples), &|_| ());
                drop(p);
                assert!(seen.into_inner() > if topology == Topology::Points { 5 } else { 100 }, "{topology:?}");
            }
        }
    }
}

#[test]
fn barycentrics_are_right() {
    // Against the book, in the program's order, also for what was cut.
    let mut random = Random(47);
    for low in [0.4, -0.5] {
        for topology in [Topology::Triangles, Topology::TriangleStrip, Topology::TriangleFan] {
            let vertices = wild(&mut random, 90, low);
            let (seen, close) = (AtomicU32::new(0), AtomicU32::new(0));
            let of = |kind| Io { mask: 7, kind, system: Some(Sys::Barycentric) };
            let mut s = asks(vec![of(Interpolate::Smooth), of(Interpolate::Linear)]);
            s.blocks[0].pop();
            let (ps, p) = native(s, |r| {
                for l in r.lanes().filter(|&l| !r.helper(l)) {
                    let [x, y] = position(r, l);
                    let of = corners(topology, r.system(SysValue::PrimitiveId, l)).map(|v| &vertices[v]);
                    let [here, right, down] = [[x, y], [x + 1.0, y], [x, y + 1.0]].map(|[x, y]| shares(of, x, y));
                    // Behind the eye there is nothing without perspective.
                    for kind in 0..if low > 0.0 { 2 } else { 1 } {
                        for c in 0..3 {
                            let (got, want) = (r.f(kind, c, l) as f64, here[kind][c]);
                            // Cut corners are rounded to 1/256 pixel.
                            let slope = (right[kind][c] - want).abs() + (down[kind][c] - want).abs();
                            assert!((got - want).abs() < 2e-3 + slope * 0.02, "{topology:?}, corner {c}, kind {kind}: {got}, not {want}, at {x} {y}");
                            seen.fetch_add(1, Ordering::Relaxed);
                            close.fetch_add((slope < 0.2) as u32, Ordering::Relaxed);
                        }
                    }
                }
            });
            paint(&vertices, 0, &ps, &p, &way(topology, false, 1), &|_| ());
            drop(p);
            let (seen, close) = (seen.into_inner(), close.into_inner());
            assert!(seen > 5000 && close > seen / 2, "{topology:?}: {close} of {seen}");
        }
    }
}

#[test]
fn barycentrics_of_lines() {
    let end = |x: f32, w: f32| [at(x, 10.5, SIDE as f32, SIDE as f32, 0.5).map(|v| v * w), [0.0; 4]];
    // Both ways along the row.
    let vertices = [end(4.5, 1.0), end(44.5, 3.0), end(44.5, 3.0), end(4.5, 1.0)];
    for samples in [1, 4] {
        let seen = AtomicU32::new(0);
        let of = |kind| Io { mask: 7, kind, system: Some(Sys::Barycentric) };
        let (ps, p) = native(asks(vec![of(Interpolate::Smooth), of(Interpolate::Linear)]), |r| {
            for l in r.lanes().filter(|&l| !r.helper(l)) {
                let t = (position(r, l)[0] - 4.5) / 40.0;
                let space = t / 3.0 / (1.0 - t + t / 3.0);
                for (slot, far) in [space, t].into_iter().enumerate() {
                    let second = if r.system(SysValue::PrimitiveId, l) == 0 { far } else { 1.0 - far };
                    for (c, want) in [1.0 - second, second, 0.0].into_iter().enumerate() {
                        assert!((r.f(slot, c, l) as f64 - want).abs() < 1e-3, "{samples} samples, slot {slot}, corner {c}, at {t}: {}", r.f(slot, c, l));
                    }
                }
                seen.fetch_add(1, Ordering::Relaxed);
            }
        });
        paint(&vertices, 0, &ps, &p, &way(Topology::Lines, false, samples), &|_| ());
        drop(p);
        assert!(seen.into_inner() >= 78);
    }
}

const STENCIL: StencilFace = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Replace, test: Compare::Always };
/// The drawing's own reference.
const PLAIN: u8 = 0x5a;

/// What a pixel says as its reference: only the low eight bits count.
fn number(x: u32, y: u32) -> u32 {
    0xab12_cd00 | (x * 5 + y * 3) & 0xff
}

/// Draws over the whole picture at depth 0.5, over depths of 0.25 in the upper
/// half and 0.75 in the lower, with a shader that says [`number`] and has no
/// colour. `change` may ask it for more: its depth is 0.875.
fn refer(format: Format, samples: u32, face: StencilFace, test: Option<Compare>, change: &dyn Fn(&mut Shader), before: &dyn Fn(u32, u32) -> u8, kills: bool) -> (Image, Counts) {
    let (bytes, at) = if format == Format::D24UnormS8 { (4, 3) } else { (8, 4) };
    let mut plane = Image::new(SIDE, SIDE, 1, samples, format, bytes);
    let row = plane.plane.row as usize;
    for (i, texel) in plane.all().chunks_mut(bytes).enumerate() {
        let (x, y) = ((i * bytes % row / bytes) as u32 / samples, (i * bytes / row) as u32);
        let z = if y < SIDE / 2 { 0.25f32 } else { 0.75 };
        match format {
            Format::D24UnormS8 => texel.copy_from_slice(&((z * 16777215.0) as u32).to_le_bytes()),
            _ => texel[..4].copy_from_slice(&z.to_le_bytes()),
        }
        texel[at] = before(x, y);
    }
    let mut s = asking(shader(Stage::Pixel, vec![], vec![UNUSED; 11]), &[SysValue::PositionX, SysValue::PositionY]);
    s.outputs[10].mask = 1;
    if kills {
        s.blocks[0].push(Inst { first: Value(0), count: 0, op: Op::Discard(Value(0)) });
    }
    change(&mut s);
    let (ps, p) = native(s, |r| {
        for l in r.lanes() {
            let [x, y] = position(r, l).map(|v| v as u32);
            r.set(10, 0, l, number(x, y));
            r.set(8, 0, l, 0.875f32.to_bits());
            if kills && x % 2 == 1 {
                r.call.killed |= 1 << l;
            }
        }
    });
    let all = [[-1.0, 1.0, 0.5, 1.0], [3.0, 1.0, 0.5, 1.0], [-1.0, -3.0, 0.5, 1.0]].map(|v| [v, [0.0; 4]]);
    let to = plane.plane;
    let state = |d: &mut GraphicsDesc| {
        d.samples = samples;
        d.depth_format = format;
        d.depth = Depth { test, write: false, stencil: true, read_mask: 0x0f, write_mask: 0xff, front: face, back: face };
    };
    let counts = paint(&all, 0, &ps, &p, &state, &|d| (d.depth, d.stencil) = (Some(to), PLAIN)).1;
    (plane, counts)
}

/// Checks every sample of the stencil.
fn stencils(image: &Image, want: impl Fn(u32, u32) -> u8) {
    let at = if image.plane.format == Format::D24UnormS8 { 3 } else { 4 };
    for (y, x) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (y, x))) {
        for s in 0..image.plane.samples {
            assert_eq!(image.at(0, x, y, s)[at], want(x, y), "{:?}, sample {s} of pixel {x} {y}", image.plane.format);
        }
    }
}

#[test]
fn the_stencils_reference() {
    let same: &dyn Fn(&mut Shader) = &|_| ();
    let low = |x, y| number(x, y) as u8;
    let all = (SIDE * SIDE) as u64;
    for format in [Format::D24UnormS8, Format::D32FloatS8] {
        for samples in [1, 4u32] {
            let n = samples as u64;
            // It is what replaces, though the shader does nothing else.
            let (image, counts) = refer(format, samples, STENCIL, None, same, &|_, _| 7, false);
            stencils(&image, low);
            assert_eq!(counts.samples, all * n);

            // It is what is compared, under the mask of what is read.
            let holds = |x: u32, y: u32| number(x, y) & 15 == x & 15;
            let face = StencilFace { test: Compare::Equal, fail: StencilOp::Invert, pass: StencilOp::Zero, ..STENCIL };
            let (image, counts) = refer(format, samples, face, None, same, &|x, _| x as u8, false);
            stencils(&image, |x, y| if holds(x, y) { 0 } else { !(x as u8) });
            let passed = (0..SIDE * SIDE).filter(|i| holds(i % SIDE, i / SIDE)).count() as u64;
            assert_eq!(counts.samples, passed * n);

            // With a depth test, on the rasterizer's depth and on the shader's.
            let face = StencilFace { depth_fail: StencilOp::Replace, pass: StencilOp::Keep, ..STENCIL };
            let (image, counts) = refer(format, samples, face, Some(Compare::Less), same, &|_, _| 7, false);
            stencils(&image, |x, y| if y < SIDE / 2 { low(x, y) } else { 7 });
            assert_eq!(counts.samples, all / 2 * n);
            let (image, counts) = refer(format, samples, face, Some(Compare::Less), &|s| s.outputs[8].mask = 1, &|_, _| 7, false);
            stencils(&image, low);
            assert_eq!(counts.samples, 0);

            // Discarded pixels leave everything alone.
            let (image, counts) = refer(format, samples, STENCIL, None, same, &|_, _| 7, true);
            stencils(&image, |x, y| if x % 2 == 1 { 7 } else { low(x, y) });
            assert_eq!(counts.samples, all / 2 * n);

            // Tests before the shader know only the drawing's.
            for kills in [false, true] {
                let (image, counts) = refer(format, samples, STENCIL, None, &|s| s.early = true, &|_, _| 7, kills);
                stencils(&image, |_, _| PLAIN);
                assert_eq!(counts.samples, all * n);
            }
        }
    }
    // Without a stencil nobody asks for it.
    let mut plane = Image::new(SIDE, SIDE, 1, 1, Format::D32Float, 4);
    plane.all().chunks_mut(4).for_each(|t| t.copy_from_slice(&0.75f32.to_le_bytes()));
    let mut outputs = vec![UNUSED; 11];
    (outputs[0].mask, outputs[10].mask) = (15, 1);
    let (ps, p) = native(shader(Stage::Pixel, vec![], outputs), |r| {
        for l in r.lanes() {
            r.set4(0, l, [1.0; 4]);
            r.set(10, 0, l, 3);
        }
    });
    let corner = |x, y| [[x, y, 0.5, 1.0], [0.0; 4]];
    let to = plane.plane;
    let state = |d: &mut GraphicsDesc| {
        d.depth_format = Format::D32Float;
        d.depth = Depth { test: Some(Compare::Less), write: true, stencil: true, ..d.depth };
    };
    let (image, counts) = paint(&[corner(-1.0, 1.0), corner(3.0, 1.0), corner(-1.0, -3.0)], 0, &ps, &p, &state, &|d| d.depth = Some(to));
    assert_eq!((counts.samples, image.f(9, 9, 0), plane.f(9, 9, 0)), (all, vec![1.0; 4], vec![0.5]));
}

#[test]
fn interpreted_shaders_ask_the_same() {
    let mut b = Builder::new(Stage::Pixel);
    let plain = b.input(1, 0, Interpolate::Centroid);
    let share = b.input_of(BARYCENTRIC, 1, Interpolate::Smooth, Some(Sys::Barycentric));
    let (x, y) = (b.i32(5), b.i32(-3));
    let elsewhere = b.one(Op::InputAt { slot: 1, component: 0, at: At::Offset(x, y) });
    let corner = b.one(Op::InputAt { slot: 1, component: 0, at: At::Vertex(2) });
    let count = b.one(Op::Samples { view: None });
    let count = b.convert(Conv::UintToFloat, Type::F32, count);
    let sum = b.bin(Bin::Add, plain, corner);
    for (c, v) in [sum, elsewhere, count, share].into_iter().enumerate() {
        b.output(0, c as u32, None, v);
    }
    let real = Arc::new(b.finish().unwrap());

    let (ours, p) = native(asks(real.inputs.clone()), |r| {
        let (elsewhere, corner) = (ask(r, 1, 0, OFFSET, [5; LANES], [-3i32 as u32; LANES]), ask(r, 1, 0, CORNER, [2; LANES], [0; LANES]));
        for l in r.lanes() {
            r.set4(0, l, [r.f(1, 0, l) + f32::from_bits(corner[l]), f32::from_bits(elsewhere[l]), 4.0, r.f(BARYCENTRIC as usize, 1, l)]);
        }
    });
    let vertices = wild(&mut Random(48), 60, -0.5);
    let [real, ours] = [(&real, &*interpret(&real)), (&ours, &p as &dyn Program)].map(|(s, p)| {
        let (mut image, counts) = paint(&vertices, 1, s, p, &way(Topology::Triangles, false, 4), &|_| ());
        (image.all().to_vec(), counts)
    });
    assert!(real == ours && real.1.samples > 1000);
}
