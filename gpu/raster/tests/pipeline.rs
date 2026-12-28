//! One feature at a time: what makes a primitive, what a shader is told, what
//! happens to what it puts out.

mod common;
use common::*;
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_raster::{Counts, Drawing};
use opos_shader::run::Program;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::Mutex;

const CUT: u32 = u32::MAX;
const F: Format = Format::Rgba32Float;

/// A pixel shader that reads all the vertex shader puts out.
fn reads(vertex: &Shader, outputs: usize) -> Shader {
    shader(Stage::Pixel, vertex.outputs.iter().map(|o| io(o.kind)).collect(), vec![io(Interpolate::Flat); outputs])
}

fn one(r: &mut Run, l: usize, v: f32) {
    r.set4(0, l, [v; 4]);
}

/// A primitive as the pixel shader met it: its first vertex, all its
/// vertices, its face.
type Met = BTreeMap<(u32, u32), (u32, BTreeSet<usize>, bool)>;

/// Draws vertices on a circle by their number alone.
fn meet(topology: Topology, indices: Option<&[u32]>, wide: bool, count: u32, change: impl Fn(&mut Drawing)) -> (Met, Counts) {
    let kinds = [Interpolate::Flat, Interpolate::Linear, Interpolate::Linear];
    let mut outputs = vec![sys(Sys::Position)];
    outputs.extend(kinds.map(io));
    let (vs, v) = native(shader(Stage::Vertex, vec![], outputs), |r| {
        for l in r.lanes() {
            let (id, instance) = (r.system(SysValue::VertexId, l), r.system(SysValue::InstanceId, l));
            let a = id as f32 * std::f32::consts::TAU / 8.0;
            r.set4(0, l, [a.cos() * 0.9, a.sin() * 0.9, 0.5, 1.0]);
            r.set(1, 0, l, id);
            r.set(1, 1, l, instance);
            r.set(2 + id as usize / 4, id as usize % 4, l, 1.0f32.to_bits());
        }
    });
    let met = Mutex::new(Met::new());
    let (ps, p) = native(asking(reads(&vs, 1), &[SysValue::PrimitiveId, SysValue::FrontFace]), |r| {
        for l in r.lanes().filter(|&l| !r.helper(l)) {
            let key = (r.word(1, 1, l), r.system(SysValue::PrimitiveId, l));
            let of: Vec<usize> = (0..8).filter(|v| r.f(2 + v / 4, v % 4, l) > 1e-4).collect();
            let mut met = met.lock().unwrap();
            let it = met.entry(key).or_insert((r.word(1, 0, l), BTreeSet::new(), r.system(SysValue::FrontFace, l) != 0));
            it.1.extend(of);
        }
    });
    let mut state = desc(&vs, Some(&ps), vec![], F, 1);
    state.topology = topology;
    state.strip_cut = true;
    let image = Image::new(64, 64, 1, 1, F, 16);
    let views = [full(64, 64)];
    let mut d = drawing(&state, &v, Some(&p), Some(&image), &views, stream::<u8>(&[], 0), count);
    d.streams[0] = None;
    let narrow: Vec<u16> = indices.unwrap_or(&[]).iter().map(|&i| i as u16).collect();
    if let Some(i) = indices {
        d.indices = Some(if wide { (stream(i, 4), true) } else { (stream(&narrow, 2), false) });
    }
    change(&mut d);
    let counts = draw(&d, 1);
    drop(p);
    (met.into_inner().unwrap(), counts)
}

/// A drawing's topology counts, not that of its state.
#[test]
fn the_drawing_says_the_topology() {
    use Topology::*;
    for topology in [Points, Lines, LineStrip, Triangles, TriangleStrip, TriangleFan] {
        let own = meet(topology, None, true, 6, |_| ());
        for state in [Points, LineStrip, Triangles] {
            let (met, counts) = meet(state, None, true, 6, |d| d.topology = topology);
            assert!(met == own.0 && counts == own.1, "{topology:?} in place of {state:?}");
        }
    }
}

#[test]
fn vertices_make_primitives() {
    use Topology::*;
    let first = |m: &Met| m.iter().filter(|(k, _)| k.0 == 0).map(|(k, v)| (k.1, v.0, v.1.iter().copied().collect::<Vec<_>>())).collect::<Vec<_>>();
    let is = |t, i: Option<&[u32]>, n, want: &[(u32, u32, &[usize])]| {
        for wide in [false, true] {
            let (m, _) = meet(t, i, wide, n, |_| ());
            assert_eq!(first(&m), want.iter().map(|w| (w.0, w.1, w.2.to_vec())).collect::<Vec<_>>(), "{t:?} {i:?}");
        }
    };
    is(Triangles, None, 8, &[(0, 0, &[0, 1, 2]), (1, 3, &[3, 4, 5])]);
    is(TriangleStrip, None, 5, &[(0, 0, &[0, 1, 2]), (1, 1, &[1, 2, 3]), (2, 2, &[2, 3, 4])]);
    is(TriangleFan, None, 5, &[(0, 1, &[0, 1, 2]), (1, 2, &[0, 2, 3]), (2, 3, &[0, 3, 4])]);
    is(Lines, None, 5, &[(0, 0, &[0, 1]), (1, 2, &[2, 3])]);
    is(LineStrip, None, 3, &[(0, 0, &[0, 1]), (1, 1, &[1, 2])]);
    is(Points, None, 2, &[(0, 0, &[0]), (1, 1, &[1])]);
    // A cut starts anew; the primitives are counted on.
    is(TriangleStrip, Some(&[0, 1, 2, CUT, CUT, 3, 4, CUT, 7, 6, 5, 4]), 12, &[(0, 0, &[0, 1, 2]), (1, 7, &[5, 6, 7]), (2, 6, &[4, 5, 6])]);
    is(TriangleFan, Some(&[1, 2, 3, CUT, 4, 5, 6, 7]), 8, &[(0, 2, &[1, 2, 3]), (1, 5, &[4, 5, 6]), (2, 6, &[4, 6, 7])]);
    is(Triangles, Some(&[0, 1, CUT, 2, 3, 4]), 6, &[(0, 2, &[2, 3, 4])]);
    is(LineStrip, Some(&[0, 1, CUT, 5, 6, 7]), 6, &[(0, 0, &[0, 1]), (1, 5, &[5, 6]), (2, 6, &[6, 7])]);

    // Every second triangle of a strip is turned back.
    let (m, _) = meet(TriangleStrip, None, false, 6, |_| ());
    let faces: Vec<bool> = m.values().map(|v| v.2).collect();
    assert_eq!(faces, [false, true, false, true], "the circle runs against the clock");
    // Instances count their primitives anew.
    let (m, c) = meet(Triangles, None, false, 6, |d| {
        d.instances = 3;
        d.first_instance = 5;
    });
    assert_eq!(m.keys().copied().collect::<Vec<_>>(), [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]);
    assert_eq!(c.statistics[..7], [18, 6, 18, 0, 0, 6, 6]);
}

#[test]
fn elements_are_fetched() {
    type Rows = BTreeMap<(u32, u32), [[f32; 4]; 2]>;
    let rows: Vec<[f32; 4]> = (0..10).map(|i| [i as f32 + 1.0; 4]).collect();
    let short: Vec<u8> = (0..40).collect();
    let run = |change: &dyn Fn(&mut Drawing)| {
        let seen = Mutex::new(Rows::new());
        let (vs, v) = native(shader(Stage::Vertex, vec![io(Interpolate::Flat); 2], vec![sys(Sys::Position)]), |r| {
            for l in r.lanes() {
                let of = [0, 1].map(|s| std::array::from_fn(|c| r.f(s, c, l)));
                seen.lock().unwrap().insert((r.system(SysValue::VertexId, l), r.system(SysValue::InstanceId, l)), of);
            }
        });
        let of = |slot, format, offset, instances, input| Element { slot, format, offset, instances, input };
        let mut state = desc(&vs, None, vec![of(0, F, 0, 0, 0), of(1, Format::Rgba8Unorm, 4, 2, 1)], F, 1);
        state.topology = Topology::Points;
        let views = [full(8, 8)];
        let mut d = drawing(&state, &v, None, None, &views, stream(&rows, 16), 3);
        d.streams[1] = Some(stream(&short, 8));
        change(&mut d);
        draw(&d, 1);
        drop(v);
        seen.into_inner().unwrap()
    };
    let byte = |b: u32| std::array::from_fn(|c| (b + c as u32) as f32 / 255.0);
    let m = run(&|d| (d.first, d.first_instance, d.instances) = (4, 1, 3));
    assert_eq!(m.len(), 9);
    assert_eq!(m[&(0, 0)], [[5.0; 4], byte(12)]);
    assert_eq!(m[&(2, 1)], [[7.0; 4], byte(12)]);
    assert_eq!(m[&(1, 2)], [[6.0; 4], byte(20)]);
    // Beyond the end of a buffer everything is 0, also a row half inside.
    let m = run(&|d| {
        d.first = 9;
        d.streams[1].as_mut().unwrap().size = 7;
    });
    assert_eq!(m[&(0, 0)], [[10.0; 4], [0.0; 4]]);
    assert_eq!(m[&(1, 0)], [[0.0; 4], [0.0; 4]]);
    // The base moves the row, not the vertex's number.
    let indices = [7u32, 3, 5, 0];
    let m = run(&|d| {
        d.indices = Some((stream(&indices, 4), true));
        (d.first, d.base) = (1, -2);
    });
    assert_eq!(m.iter().map(|(k, v)| (k.0, v[0][0])).collect::<Vec<_>>(), [(0, 0.0), (3, 2.0), (5, 4.0)]);
    let m = run(&|d| d.streams[0] = None);
    assert_eq!(m[&(2, 0)][0], [0.0; 4]);
}

/// A drawing of screen-sized geometry with one shader of its own.
struct Scene {
    vertices: Vec<[[f32; 4]; 2]>,
    size: u32,
    kind: Interpolate,
}
impl Scene {
    /// A rectangle in pixels whose slot 1 holds x, y, 0, 1.
    fn rect(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Scene {
        let v = |x, y| [at(x, y, 8.0, 8.0, z), [x, y, 0.0, 1.0]];
        Scene { vertices: vec![v(x0, y0), v(x1, y0), v(x0, y1), v(x0, y1), v(x1, y0), v(x1, y1)], size: 8, kind: Interpolate::Linear }
    }

    fn state(&self, vs: &Arc<Shader>, ps: &Arc<Shader>, samples: u32) -> GraphicsDesc {
        desc(vs, Some(ps), elements(2), F, samples)
    }

    /// Draws into a new target and maybe a depth plane.
    fn draw(&self, pixel: Shader, f: impl Fn(&mut Run) + Send + Sync, samples: u32, depth: Option<&Image>, change: impl Fn(&mut GraphicsDesc)) -> (Image, Counts) {
        let (vs, v) = pass(&[self.kind]);
        let (ps, p) = native(pixel, f);
        let mut state = self.state(&vs, &ps, samples);
        change(&mut state);
        let image = Image::new(self.size, self.size, 1, samples, F, 16);
        let views = [full(self.size, self.size)];
        let mut d = drawing(&state, &v, Some(&p), Some(&image), &views, stream(&self.vertices, 32), self.vertices.len() as u32);
        d.depth = depth.map(|d| d.plane);
        let counts = draw(&d, 1);
        (image, counts)
    }

    fn pixel(&self) -> Shader {
        shader(Stage::Pixel, vec![io(Interpolate::Linear), io(self.kind)], vec![io(Interpolate::Flat)])
    }
}

/// A depth plane of 8x8 pixels full of one depth.
fn deep(z: f32, samples: u32) -> Image {
    let mut i = Image::new(8, 8, 1, samples, Format::D32Float, 4);
    i.all().chunks_mut(4).for_each(|c| c.copy_from_slice(&z.to_le_bytes()));
    i
}
fn depth(test: Compare) -> impl Fn(&mut GraphicsDesc) {
    move |s| {
        s.depth_format = Format::D32Float;
        s.depth = Depth { test: Some(test), write: true, ..s.depth };
    }
}

#[test]
fn inputs_are_taken_where_they_should() {
    // The right border goes through the middle of pixel 4: samples 0 and 2 of
    // four lie left of it.
    let mut scene = Scene::rect(0.0, 0.0, 4.5, 8.0, 0.5);
    let first = [4.0 + 6.0 / 16.0, 4.0 + 2.0 / 16.0];
    for (kind, inner, border) in [
        (Interpolate::Linear, 1.5, [4.5, 4.5]),
        (Interpolate::Smooth, 1.5, [4.5, 4.5]),
        (Interpolate::Centroid, 1.5, [first[0]; 2]),
        (Interpolate::LinearCentroid, 1.5, [first[0]; 2]),
        (Interpolate::Sample, 1.375, first),
        (Interpolate::LinearSample, 1.375, first),
    ] {
        scene.kind = kind;
        let (image, counts) = scene.draw(asking(scene.pixel(), &[SysValue::Coverage, SysValue::SampleIndex]), |r| r.lanes().for_each(|l| r.set4(0, l, [r.f(1, 0, l), r.system(SysValue::Coverage, l) as f32, r.system(SysValue::SampleIndex, l) as f32, 1.0])), 4, None, |_| ());
        let each = matches!(kind, Interpolate::Sample | Interpolate::LinearSample);
        assert_eq!(counts.samples, 8 * (4 * 4 + 2));
        for (s, x) in [(0, border[0]), (2, border[1])] {
            let got = image.f(4, 3, s);
            assert!((got[0] - x).abs() < 1e-5, "{kind:?} sample {s}: {got:?}, not {x}");
            assert_eq!(got[1..3], [5.0, if each { s as f32 } else { 0.0 }], "{kind:?}");
        }
        assert_eq!(image.f(4, 3, 1), [0.0; 4]);
        assert!((image.f(1, 3, 0)[0] - inner).abs() < 1e-5, "{kind:?}");
        assert_eq!(image.f(1, 3, 0)[1], 15.0);
    }
    // The state's mask takes samples away before the shader sees them.
    scene.kind = Interpolate::Centroid;
    let (image, _) = scene.draw(asking(scene.pixel(), &[SysValue::Coverage, SysValue::SampleIndex]), |r| r.lanes().for_each(|l| r.set4(0, l, [r.f(1, 0, l), r.system(SysValue::Coverage, l) as f32, 0.0, 1.0])), 4, None, |s| s.sample_mask = 0b1100);
    assert!((image.f(4, 3, 2)[0] - first[1]).abs() < 1e-5);
    assert_eq!((image.f(4, 3, 2)[1], image.f(4, 3, 0)[1]), (4.0, 0.0));
}

#[test]
fn coverage_comes_out() {
    let scene = Scene::rect(0.0, 0.0, 8.0, 8.0, 0.5);
    let written = |i: &Image, n: u32| (0..n).filter(|&s| i.f(3, 3, s)[3] != 0.0).fold(0, |m, s| m | 1 << s);
    for (alpha, want) in [(0.0, 0), (0.1, 0), (0.2, 1), (0.5, 3), (0.8, 7), (1.0, 15), (f32::NAN, 0), (7.0, 15)] {
        let (_, counts) = scene.draw(scene.pixel(), |r| r.lanes().for_each(|l| r.set4(0, l, [1.0, 1.0, 1.0, alpha])), 4, None, |s| s.alpha_to_coverage = true);
        assert_eq!(counts.samples, 64 * (want as u32).count_ones() as u64, "alpha {alpha}");
    }
    let mut out = scene.pixel();
    out.outputs = vec![Io { mask: 0, kind: Interpolate::Flat, system: None }; 10];
    (out.outputs[0].mask, out.outputs[9].mask) = (15, 1);
    let (image, counts) = scene.draw(
        out,
        |r| {
            for l in r.lanes() {
                one(r, l, 1.0);
                r.set(9, 0, l, 0xfffa);
            }
        },
        8,
        None,
        |_| (),
    );
    assert_eq!((written(&image, 8), counts.samples), (0xfa, 64 * 6));
}

#[test]
fn discarding_and_depth() {
    // Runs of the shader for pixels that count.
    let runs = Mutex::new(0);
    let kill = |s: &mut Shader| s.blocks[0].push(Inst { first: Value(0), count: 0, op: Op::Discard(Value(0)) });
    let left_half = |r: &mut Run| {
        for l in r.lanes() {
            *runs.lock().unwrap() += !r.helper(l) as u32;
            one(r, l, 1.0);
            if r.f(1, 0, l) < 4.0 {
                r.call.killed |= 1 << l;
            }
        }
    };
    let z = |i: &Image, x| i.f(x, 2, 0)[0];
    let scene = Scene::rect(0.0, 0.0, 8.0, 8.0, 0.5);
    let mut s = scene.pixel();
    kill(&mut s);
    let far = deep(1.0, 1);
    let (image, counts) = scene.draw(s.clone(), left_half, 1, Some(&far), depth(Compare::Less));
    assert_eq!((image.f(1, 2, 0)[0], image.f(6, 2, 0)[0], z(&far, 1), z(&far, 6), counts.samples), (0.0, 1.0, 1.0, 0.5, 32));
    // Hidden pixels never reach the shader, even if it discards.
    let near = deep(0.25, 1);
    *runs.lock().unwrap() = 0;
    let (_, counts) = scene.draw(s.clone(), left_half, 1, Some(&near), depth(Compare::Less));
    assert_eq!((*runs.lock().unwrap(), counts.samples, counts.statistics[7]), (0, 0, 0));
    // Tests asked for early write their depth before the discard.
    let far = deep(1.0, 1);
    s.early = true;
    let (image, counts) = scene.draw(s, left_half, 1, Some(&far), depth(Compare::Less));
    assert_eq!((image.f(1, 2, 0)[0], z(&far, 1), counts.samples), (0.0, 0.5, 64));

    // The shader's own depth is tested and kept inside the viewport's range.
    let mut out = scene.pixel();
    out.outputs = vec![Io { mask: 0, kind: Interpolate::Flat, system: None }; 9];
    (out.outputs[0].mask, out.outputs[8].mask) = (15, 1);
    let far = deep(0.75, 1);
    let (_, counts) = scene.draw(
        out,
        |r| {
            for l in r.lanes() {
                one(r, l, 1.0);
                let x = r.f(1, 0, l);
                r.set(8, 0, l, (if x < 1.0 { -3.0 } else { x / 8.0 }).to_bits());
            }
        },
        1,
        Some(&far),
        depth(Compare::Less),
    );
    assert_eq!((z(&far, 0), z(&far, 3), z(&far, 7), counts.samples), (0.0, 3.5 / 8.0, 0.75, 48));
}

#[test]
fn depth_is_biased() {
    let mut scene = Scene::rect(0.0, 0.0, 8.0, 8.0, 0.5);
    let white = |r: &mut Run| r.lanes().for_each(|l| one(r, l, 1.0));
    let mut biased = |slope: bool, bias, by, clamp| {
        for v in &mut scene.vertices {
            v[0][2] = if slope { v[1][0] / 16.0 + 0.25 } else { 0.5 };
        }
        let d = deep(0.0, 1);
        scene.draw(scene.pixel(), white, 1, Some(&d), |s| {
            depth(Compare::Always)(s);
            (s.raster.bias, s.raster.bias_slope, s.raster.bias_clamp) = (bias, by, clamp);
        });
        d.f(3, 5, 0)[0]
    };
    let step = 2f32.powi(-24); // a unit in the last place of 0.5
    assert_eq!(biased(false, 0, 0.0, 0.0), 0.5);
    assert_eq!(biased(false, 6, 5.0, 0.0), 0.5 + 6.0 * step);
    assert_eq!(biased(false, -2, 0.0, 0.0), 0.5 - 2.0 * step);
    let plain = 3.5 / 16.0 + 0.25;
    assert_eq!(biased(true, 0, 2.0, 0.0), plain + 0.125);
    assert_eq!(biased(true, 0, 2.0, 0.0625), plain + 0.0625);
    assert_eq!(biased(true, 0, -2.0, -0.0625), plain - 0.0625);
}

/// Two triangles over an 8x8 target, with an output of the vertex shader that
/// depends on the vertex.
fn with(system: Sys, mask: u8, topology: Topology, set: impl Fn(&mut Run, usize, f32) + Send + Sync, layers: u32, views: &[Viewport]) -> (Image, Counts) {
    let mut out = sys(system);
    out.mask = mask;
    let (vs, v) = native(shader(Stage::Vertex, vec![io(Interpolate::Flat); 2], vec![sys(Sys::Position), out]), move |r| {
        for l in r.lanes() {
            let (p, x) = (std::array::from_fn(|c| r.f(0, c, l)), r.f(1, 0, l));
            r.set4(0, l, p);
            set(r, l, x);
        }
    });
    let (ps, p) = native(shader(Stage::Pixel, vec![], vec![io(Interpolate::Flat)]), |r| r.lanes().for_each(|l| one(r, l, 1.0)));
    let mut state = desc(&vs, Some(&ps), elements(2), F, 1);
    state.topology = topology;
    let image = Image::new(8, 8, layers, 1, F, 16);
    let vertices = Scene::rect(0.0, 0.0, 8.0, 8.0, 0.5).vertices;
    let count = if topology == Topology::Points { 1 } else { 6 };
    let mut middle = vertices.clone();
    if topology == Topology::Points {
        middle[0][0] = at(4.0, 4.0, 8.0, 8.0, 0.5);
    }
    let counts = draw(&drawing(&state, &v, Some(&p), Some(&image), views, stream(&middle, 32), count), 1);
    (image, counts)
}

#[test]
fn outputs_of_the_system() {
    let views = [full(8, 8), Viewport { x: 2.0, y: 1.0, width: 4.0, height: 2.0, near: 0.0, far: 1.0 }];
    let triangles = |s, mask, set: fn(&mut Run, usize, f32)| with(s, mask, Topology::Triangles, set, 3, &views);
    // Distances cut the triangles, or take them away when all are outside.
    let (i, c) = triangles(Sys::ClipDistance, 3, |r, l, x| {
        r.set(1, 0, l, (x - 3.0).to_bits());
        r.set(1, 1, l, (6.0 - x).to_bits());
    });
    assert_eq!(c.samples, 8 * 3);
    assert_eq!([2, 3, 5, 6].map(|x| i.f(x, 4, 0)[0]), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(triangles(Sys::CullDistance, 1, |r, l, x| r.set(1, 0, l, (x - 3.0).to_bits())).1.samples, 64);
    assert_eq!(triangles(Sys::CullDistance, 1, |r, l, x| r.set(1, 0, l, (x - 9.0).to_bits())).1.samples, 0);
    let (_, c) = triangles(Sys::ClipDistance, 1, |r, l, _| r.set(1, 0, l, f32::NAN.to_bits()));
    assert_eq!(c.samples, 0);

    // One that does not exist is the first.
    let lit = |i: &Image| [0, 1, 2].map(|layer| i.at(layer, 4, 4, 0)[3] != 0);
    assert_eq!(lit(&triangles(Sys::Layer, 1, |r, l, _| r.set(1, 0, l, 2)).0), [false, false, true]);
    assert_eq!(lit(&triangles(Sys::Layer, 1, |r, l, _| r.set(1, 0, l, 3)).0), [true, false, false]);
    assert_eq!(triangles(Sys::ViewportIndex, 1, |r, l, _| r.set(1, 0, l, 1)).1.samples, 8);
    assert_eq!(triangles(Sys::ViewportIndex, 1, |r, l, _| r.set(1, 0, l, 2)).1.samples, 64);

    // Points are squares.
    let points = |set: fn(&mut Run, usize, f32)| with(Sys::PointSize, 1, Topology::Points, set, 1, &views).1.samples;
    assert_eq!(points(|r, l, _| r.set(1, 0, l, 4f32.to_bits())), 16);
    assert_eq!(points(|r, l, _| r.set(1, 0, l, 100f32.to_bits())), 64);
    assert_eq!(points(|r, l, _| r.set(1, 0, l, f32::NAN.to_bits())), 0);
}

#[test]
fn draws_that_do_nothing() {
    let (vs, v) = pass(&[Interpolate::Smooth]);
    let scene = Scene::rect(0.0, 0.0, 8.0, 8.0, 0.5);
    let state = desc(&vs, None, elements(2), F, 1);
    let views = [full(8, 8)];
    let mut image = Image::new(8, 8, 1, 1, F, 16);
    let run = |views: &[Viewport], change: &dyn Fn(&mut Drawing)| {
        let mut d = drawing(&state, &v, None::<&dyn Program>, Some(&image), views, stream(&scene.vertices, 32), 6);
        change(&mut d);
        draw(&d, 1)
    };
    // Without a shader nothing is coloured, but the samples count.
    assert_eq!(run(&views, &|_| ()).samples, 64);
    assert_eq!(run(&views, &|d| d.count = 2).samples, 0);
    assert_eq!(run(&views, &|d| d.instances = 0), Counts::default());
    assert_eq!(run(&[], &|_| ()).samples, 0);
    assert_eq!(run(&views, &|d| d.scissors = &[[3, 3, 5, 6]]).samples, 6);
    assert_eq!(run(&views, &|d| d.scissors = &[[5, 3, 3, 6]]).samples, 0);
    assert_eq!(run(&views, &|d| d.scissors = &[]).samples, 0);
    assert_eq!(run(&[Viewport { width: -8.0, ..full(8, 8) }], &|_| ()).samples, 0);
    assert!(image.all().iter().all(|&b| b == 0));
}

#[test]
fn early_and_late_tests_agree() {
    // The same triangles through one another: tested in rows before the
    // shader, sample by sample after it, or looked at before and tested after.
    let mut r = Random(5);
    // Each with a depth of a half.
    let formats = [(Format::D32Float, 4, 0x3f00_0000u64), (Format::D24UnormS8, 4, 0x1280_0000), (Format::D16Unorm, 2, 0x8000), (Format::D32FloatS8, 8, 0x12_3f00_0000)];
    let tests = [Compare::Less, Compare::LessEqual, Compare::Greater, Compare::GreaterEqual, Compare::Equal, Compare::NotEqual, Compare::Always, Compare::Never];
    let kill = Op::Discard(Value(0));
    let store = Op::Store { to: Place::Shared, at: Value(0), values: [Value(0); 4], count: 1 };
    for (format, bytes, half) in formats {
        for samples in [1, 2, 4, 8] {
            for test in tests {
                // A side that is no multiple of 8.
                let mut scene = Scene { vertices: vec![], size: r.between(9, 60) as u32, kind: Interpolate::Linear };
                scene.vertices = (0..90).map(|_| [[r.unit() * 2.4 - 1.2, r.unit() * 2.4 - 1.2, r.unit(), 1.0], [r.unit(); 4]]).collect();
                let pictures = [None, Some(&kill), Some(&store)].map(|op| {
                    let mut s = scene.pixel();
                    s.blocks[0].extend(op.map(|op| Inst { first: Value(0), count: 0, op: op.clone() }));
                    let mut depth = Image::new(scene.size, scene.size, 1, samples, format, bytes);
                    depth.all().chunks_mut(bytes).for_each(|c| c.copy_from_slice(&half.to_le_bytes()[..bytes]));
                    let (mut image, counts) = scene.draw(s, |r| r.lanes().for_each(|l| r.set4(0, l, [r.f(1, 0, l); 4])), samples, Some(&depth), |s| {
                        s.depth_format = format;
                        s.depth = Depth { test: Some(test), write: true, ..s.depth };
                    });
                    (image.all().to_vec(), depth.all().to_vec(), counts.samples)
                });
                assert!(test == Compare::Equal || (pictures[0].2 == 0) == (test == Compare::Never), "{format:?} {test:?}: {}", pictures[0].2);
                assert!(pictures[0] == pictures[1] && pictures[0] == pictures[2], "{format:?}, {samples} samples, {test:?}");
            }
        }
    }
}

#[test]
fn viewports_far_out() {
    // What WARP shows of a triangle over all of the viewport, in a target 32
    // wide: the pixels between the borders, however far out these are. From
    // 2^23 on it refuses the viewport; here that one shows nothing.
    let (vs, v) = pass(&[]);
    let vertices = [[-1.0, 1.0, 0.5, 1.0], [3.0, 1.0, 0.5, 1.0], [-1.0, -3.0, 0.5, 1.0f32]];
    let state = desc(&vs, None, elements(1), F, 1);
    let image = Image::new(32, 32, 1, 1, F, 16);
    for (from, to, shown) in [
        (-32768.0, 16.0, 16),
        (-32768.5, 16.0, 16),
        (-40000.0, 16.0, 16),
        (-1e6, 16.0, 16),
        (0.0, 40000.0, 32),
        (0.0, 1e6, 32),
        (-40000.0, 40000.0, 32),
        (-1e6, 1e6, 32),
        (8.25, 32767.0, 24),
        (8.25, 40000.0, 24),
        (-1e20, 16.0, 0),
        (0.0, 1e20, 0),
        (8.5, 1e20, 0),
        (8388608.0, 8388616.0, 0),
        (0.0, f32::INFINITY, 0),
        (f32::NEG_INFINITY, 16.0, 0),
        (f32::NAN, 16.0, 0),
    ] {
        let size: f32 = to - from;
        for view in [Viewport { x: from, width: size, ..full(32, 32) }, Viewport { y: from, height: size, ..full(32, 32) }] {
            let views = [view];
            let d = drawing(&state, &v, None, Some(&image), &views, stream(&vertices, 16), 3);
            assert_eq!(draw(&d, 1).samples, shown * 32, "{from} to {to}");
        }
    }
}
