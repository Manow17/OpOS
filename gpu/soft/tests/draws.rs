//! Draws, queries, predicates and indirect commands, against plain pictures.

mod common;

use common::*;
use opos_gpu::List;
use opos_gputypes::*;
use opos_shader::{Bound, Builder, Conv, Interpolate, Lod, Op, Stage, SysValue, Type};
use std::sync::Arc;

const SIZE: [u32; 2] = [64, 48];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

/// The pixels of a flat texture as whole numbers.
fn picture(t: &Texture) -> Vec<u32> {
    (0..t.desc.height).flat_map(|y| (0..t.desc.width).map(move |x| u32::from_le_bytes(texel(t, x, y).try_into().unwrap()))).collect()
}

/// What rectangles of one colour each leave behind.
fn painted(back: u32, rectangles: &[([u32; 4], u32)]) -> Vec<u32> {
    let mut out = vec![back; (SIZE[0] * SIZE[1]) as usize];
    for &([x0, y0, x1, y1], color) in rectangles {
        for y in y0..y1 {
            out[(y * SIZE[0] + x0) as usize..(y * SIZE[0] + x1) as usize].fill(color);
        }
    }
    out
}

#[test]
fn a_rectangle() {
    let rig = Rig::new();
    let target = rig.texture(flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET));
    let corners = rig.floats(&rectangle(SIZE, [5, 7, 41, 33], 0.0, RED));
    let pipeline = rig.device.graphics(&graphics(Format::Rgba8Unorm)).unwrap();
    rig.run(|list| {
        list.push(Command::ClearColor { target: attach(&target), color: [0.0, 0.0, 1.0, 1.0], areas: vec![] });
        list.targets(&[&target], None);
        list.push(Command::Pipeline(pipeline));
        list.push(vertices(&corners));
        list.push(Command::Draw { vertices: 6, instances: 1, first: 0, first_instance: 0 });
    });
    assert_eq!(picture(&target), painted(0xFFFF_0000, &[([5, 7, 41, 33], 0xFF00_00FF)]));
}

const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const RED_BYTES: u32 = 0xFF00_00FF;
const GREEN_BYTES: u32 = 0xFF00_FF00;
const BLUE_BYTES: u32 = 0xFFFF_0000;
const LEFT: [u32; 4] = [2, 3, 20, 30];
const RIGHT: [u32; 4] = [30, 10, 55, 44];

/// A target, cleared to black, and rectangles left (red) and right (green).
struct Scene {
    rig: Rig,
    target: Texture,
    corners: Buffer,
    pipeline: Arc<dyn Pipeline>,
}

impl Scene {
    fn new() -> Scene {
        let rig = Rig::new();
        let target = rig.texture(flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET));
        let corners = rig.floats(&[rectangle(SIZE, LEFT, 0.0, RED), rectangle(SIZE, RIGHT, 0.0, GREEN)].concat());
        let pipeline = rig.device.graphics(&graphics(Format::Rgba8Unorm)).unwrap();
        Scene { rig, target, corners, pipeline }
    }

    /// Everything set for draws.
    fn draw(&self, record: impl FnOnce(&mut List)) -> Vec<u32> {
        self.rig.run(|list| {
            list.push(Command::ClearColor { target: attach(&self.target), color: [0.0; 4], areas: vec![] });
            list.targets(&[&self.target], None);
            list.push(Command::Pipeline(self.pipeline.clone()));
            list.push(vertices(&self.corners));
            record(list);
        });
        picture(&self.target)
    }
}

fn draw(first: u32) -> Command {
    Command::Draw { vertices: 6, instances: 1, first, first_instance: 0 }
}

fn shifted([x0, y0, x1, y1]: [u32; 4], by: u32) -> [u32; 4] {
    [(x0 + by).min(SIZE[0]), y0, (x1 + by).min(SIZE[0]), y1]
}

#[test]
fn indices_and_instances() {
    let s = Scene::new();
    // Corners of the right rectangle by `base`, of the left one without.
    let narrow = s.rig.buffer(&[9_u16, 9, 9, 0, 1, 2, 3, 4, 5].iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>());
    let got = s.draw(|list| {
        list.push(Command::Indices { address: address(&narrow), size: narrow.size as u32, wide: false });
        list.push(Command::DrawIndexed { indices: 6, instances: 2, first: 3, base: 0, first_instance: 0 });
        list.push(Command::DrawIndexed { indices: 6, instances: 1, first: 3, base: 6, first_instance: 0 });
    });
    assert_eq!(got, painted(0, &[(LEFT, RED_BYTES), (shifted(LEFT, 16), RED_BYTES), (RIGHT, GREEN_BYTES)]));
}

#[test]
fn root_words_reach_the_pixels() {
    let s = Scene::new();
    let got = s.draw(|list| {
        list.root(false, 2, &[1.0_f32.to_bits()]);
        list.push(draw(0));
        list.root(false, 2, &[0]);
        list.push(draw(6));
    });
    assert_eq!(got, painted(0, &[(LEFT, 0xFFFF_00FF), (RIGHT, GREEN_BYTES)]));
}

#[test]
fn predicates() {
    let s = Scene::new();
    let values = s.rig.words(&[0, 0, 0, 1]); // 0, and a number above 32 bits
    let at = |offset| Some(Buffer { offset, size: 8, ..values.clone() });
    for (from, equal_zero, drawn) in [(at(0), true, false), (at(0), false, true), (at(8), true, true), (at(8), false, false), (None, true, true)] {
        let got = s.draw(|list| {
            list.push(Command::Predicate { from: from.clone(), equal_zero });
            list.push(draw(0));
            list.push(Command::Predicate { from: None, equal_zero: false });
            list.push(draw(6));
        });
        let right = (RIGHT, GREEN_BYTES);
        assert_eq!(got, if drawn { painted(0, &[(LEFT, RED_BYTES), right]) } else { painted(0, &[right]) }, "zero {equal_zero}");
    }
}

/// What is written between the predicate and the draw does not count, whether
/// a fill writes it or, where fills are skipped, a query.
#[test]
fn a_predicate_is_asked_once() {
    let s = Scene::new();
    for equal_zero in [true, false] {
        let word = s.rig.words(&[0; 2]);
        let moves = |before, after| Command::Barrier { buffer: Some(word.clone()), texture: None, before, after };
        let got = s.draw(|list| {
            list.push(Command::Predicate { from: Some(word.clone()), equal_zero });
            list.push(moves(Use::Indirect, Use::CopyTo));
            list.push(if equal_zero { Command::QueryEnd { kind: QueryKind::Time, to: word.clone() } } else { Command::FillBuffer { to: word.clone(), value: 1 } });
            list.push(moves(Use::CopyTo, Use::Indirect));
            list.push(draw(0));
            list.push(Command::Predicate { from: Some(word.clone()), equal_zero });
            list.push(draw(6));
        });
        assert_ne!(read_longs(&word), [0]);
        assert_eq!(got, painted(0, &[if equal_zero { (RIGHT, GREEN_BYTES) } else { (LEFT, RED_BYTES) }]), "zero {equal_zero}");
    }
}

/// States set and queries taken while draws are skipped are there after.
#[test]
fn a_predicate_leaves_states_and_queries() {
    let s = Scene::new();
    let zero = s.rig.words(&[0; 2]);
    let count = s.rig.words(&[7; 2]);
    let other = s.rig.texture(flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET));
    let indices = s.rig.words(&[6, 7, 8, 9, 10, 11]);
    s.rig.run(|list| {
        list.push(Command::ClearColor { target: attach(&other), color: [0.0; 4], areas: vec![] });
        list.push(Command::Predicate { from: Some(zero), equal_zero: true });
        list.targets(&[&other], None);
        list.push(Command::Pipeline(s.pipeline.clone()));
        list.push(vertices(&s.corners));
        list.push(Command::Indices { address: address(&indices), size: 24, wide: true });
        list.root(false, 2, &[1.0_f32.to_bits()]);
        list.push(Command::QueryBegin { kind: QueryKind::Samples, to: count.clone() });
        list.push(draw(0));
        list.push(Command::QueryEnd { kind: QueryKind::Samples, to: count.clone() });
        list.push(Command::Predicate { from: None, equal_zero: true });
        list.push(Command::DrawIndexed { indices: 6, instances: 1, first: 0, base: 0, first_instance: 0 });
    });
    assert_eq!(read_longs(&count), [0]);
    assert_eq!(picture(&other), painted(0, &[(RIGHT, 0xFFFF_FF00)]));
}

#[test]
fn queries() {
    let s = Scene::new();
    let results = s.rig.words(&[7; 64]);
    let at = |n: u64, size| Buffer { offset: n * 8, size, ..results.clone() };
    let (samples, any, none, all) = (at(0, 8), at(1, 8), at(2, 8), at(3, 88));
    let times = [at(14, 8), at(15, 8)];
    let area = |[x0, y0, x1, y1]: [u32; 4]| u64::from((x1 - x0) * (y1 - y0));
    s.draw(|list| {
        let begin = |kind, to: &Buffer| Command::QueryBegin { kind, to: to.clone() };
        let end = |kind, to: &Buffer| Command::QueryEnd { kind, to: to.clone() };
        list.push(end(QueryKind::Time, &times[0]));
        list.push(begin(QueryKind::Statistics, &all));
        list.push(draw(0));
        // One inside the other.
        list.push(begin(QueryKind::Samples, &samples));
        list.push(begin(QueryKind::AnySample, &any));
        list.push(draw(6));
        list.push(end(QueryKind::Samples, &samples));
        list.push(end(QueryKind::AnySample, &any));
        list.push(begin(QueryKind::AnySample, &none));
        list.push(end(QueryKind::AnySample, &none));
        list.push(end(QueryKind::Statistics, &all));
        list.push(end(QueryKind::Time, &times[1]));
    });
    let got = read_longs(&results);
    assert_eq!(got[..3], [area(RIGHT), 1, 0]);
    // Vertices, primitives, vertex shader, -, -, primitives in and out of clipping.
    assert_eq!(got[3..10], [12, 4, 12, 0, 0, 4, 4]);
    assert!(got[10] >= area(LEFT) + area(RIGHT), "pixel shaders: {}", got[10]);
    assert_eq!(got[11..14], [0; 3]);
    let (second, passed) = (s.rig.device.info().timer, got[15] - got[14]);
    assert!(passed > 0 && passed < 10 * second, "{passed} ticks of {second} a second");
}

#[test]
fn indirect_draws() {
    let s = Scene::new();
    let index = s.rig.words(&[0, 1, 2, 3, 4, 5]);
    let [low, high] = halves(&s.corners);
    let half = u64::from(STRIDE) * 6;
    let [right, right_high] = halves(&Buffer { offset: half, ..s.corners.clone() });
    let [index_low, index_high] = halves(&index);
    // Blue to add, vertices, indices (DXGI's number for 32 bits), the draw, and a word between.
    let command = |blue: f32, [low, high]: [u32; 2], instances: u32| {
        vec![blue.to_bits(), low, high, half as u32, STRIDE, index_low, index_high, 24, 42, 6, instances, 0, 0, 0, 0xDEAD]
    };
    let args = s.rig.words(&[command(0.0, [low, high], 1), command(1.0, [right, right_high], 1), command(0.0, [low, high], 2)].concat());
    let layout: Arc<[IndirectArg]> = [IndirectArg::Root { compute: false, first: 2, count: 1 }, IndirectArg::Vertices { slot: 0 }, IndirectArg::Indices, IndirectArg::DrawIndexed].into();
    let full = [(LEFT, RED_BYTES), (RIGHT, 0xFFFF_FF00), (shifted(LEFT, 16), RED_BYTES)];
    for (counter, drawn) in [(None, 3), (Some(0), 0), (Some(1), 1), (Some(2), 2), (Some(9), 3)] {
        let counter = counter.map(|n| s.rig.words(&[n]));
        let got = s.draw(|list| {
            list.push(Command::Indirect { layout: layout.clone(), args: args.clone(), stride: 60, most: 3, counter });
        });
        assert_eq!(got, painted(0, &full[..drawn]), "{drawn} commands");
    }
    // Without indices, and left out by a predicate.
    let args = s.rig.words(&[6, 1, 6, 0]);
    let zero = s.rig.words(&[0, 0]);
    let got = s.draw(|list| {
        let plain = Command::Indirect { layout: [IndirectArg::Draw].into(), args, stride: 16, most: 1, counter: None };
        list.push(plain.clone());
        list.push(Command::Predicate { from: Some(zero), equal_zero: true });
        list.push(Command::Indirect { layout, args: s.rig.words(&command(0.0, [low, high], 1)), stride: 60, most: 1, counter: None });
    });
    assert_eq!(got, painted(0, &[(RIGHT, GREEN_BYTES)]));
}

/// Depth, samples and a resolve: what lies in front stays, whatever comes last.
#[test]
fn depth_samples_and_a_resolve() {
    let rig = Rig::new();
    let (front, back) = ([10, 10, 40, 30], [20, 5, 60, 40]);
    let corners = rig.floats(&[rectangle(SIZE, front, 0.25, RED), rectangle(SIZE, back, 0.5, BLUE)].concat());
    for (format, samples) in [(Format::D32Float, 1), (Format::D24UnormS8, 4), (Format::D16Unorm, 8), (Format::D32FloatS8, 2)] {
        let many = rig.texture(TextureDesc { samples, ..flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET) });
        let depth = rig.texture(TextureDesc { samples, ..flat(format, SIZE[0], SIZE[1], usage::DEPTH) });
        let one = rig.texture(flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET));
        let count = rig.words(&[0; 2]);
        let mut desc = GraphicsDesc { depth_format: format, samples, ..graphics(Format::Rgba8Unorm) };
        (desc.depth.test, desc.depth.write) = (Some(Compare::Less), true);
        let pipeline = rig.device.graphics(&desc).unwrap();
        rig.run(|list| {
            list.push(Command::ClearColor { target: attach(&many), color: GREEN, areas: vec![] });
            list.push(Command::ClearDepth { target: attach(&depth), depth: Some(1.0), stencil: None, areas: vec![] });
            list.targets(&[&many], Some(&depth));
            list.push(Command::Pipeline(pipeline));
            list.push(vertices(&corners));
            list.push(draw(0));
            list.push(Command::QueryBegin { kind: QueryKind::Samples, to: count.clone() });
            list.push(draw(6));
            list.push(Command::QueryEnd { kind: QueryKind::Samples, to: count.clone() });
            if samples > 1 {
                list.push(Command::Barrier { buffer: None, texture: Some(many.clone()), before: Use::Target, after: Use::CopyFrom });
                list.push(Command::Resolve { from: part(&many, 0, 0, 0), to: part(&one, 0, 0, 0), format: Format::Rgba8Unorm });
            }
        });
        let want = painted(GREEN_BYTES, &[(back, BLUE_BYTES), (front, RED_BYTES)]);
        assert_eq!(picture(if samples > 1 { &one } else { &many }), want, "{format:?}, {samples} samples");
        let seen = want.iter().filter(|&&p| p == BLUE_BYTES).count() as u32;
        assert_eq!(read_words(&count), [seen * samples, 0]);
    }
}

/// A draw into each format leaves what a clear with the same colour does.
#[test]
fn every_format_drawn_into() {
    let rig = Rig::new();
    let mut formats = 0;
    for format in every_format() {
        if rig.device.texture(&flat(format, 9, 9, usage::TARGET)).is_err() {
            continue;
        }
        formats += 1;
        // Shaders of whole numbers give them as they are, a clear cuts floats off.
        let whole = opos_texture::kind(format) != opos_texture::Kind::Float;
        let color = [3.0, 2.0, 1.0, 1.0].map(|c| if whole { c } else { c / 4.0 });
        let bits = if whole { color.map(|c| f32::from_bits(c as u32)) } else { color };
        let corners = rig.floats(&rectangle([9, 9], [0, 0, 9, 9], 0.0, bits));
        let [drawn, cleared] = [0; 2].map(|_| rig.texture(flat(format, 9, 9, usage::TARGET)));
        let mut desc = graphics(format);
        if whole {
            // Its additions would take such small numbers for zero.
            desc.pixel = Some(whole_pixel());
        }
        let pipeline = rig.device.graphics(&desc).unwrap();
        rig.run(|list| {
            list.targets(&[&drawn], None);
            list.push(Command::Pipeline(pipeline));
            list.push(vertices(&corners));
            list.push(draw(0));
            list.push(Command::ClearColor { target: attach(&cleared), color, areas: vec![] });
        });
        for (x, y) in (0..9).flat_map(|y| (0..9).map(move |x| (x, y))) {
            assert_eq!(texel(&drawn, x, y), texel(&cleared, x, y), "{format:?} at {x}, {y}");
        }
    }
    assert!(formats >= 40, "only {formats} formats can be drawn into");
}

fn whole_pixel() -> Arc<opos_shader::Shader> {
    let mut b = Builder::new(Stage::Pixel);
    for component in 0..4 {
        let v = b.input(1, component, Interpolate::Flat);
        let v = b.convert(Conv::Bits, Type::I32, v);
        b.output(0, component, None, v);
    }
    Arc::new(b.finish().unwrap())
}

/// Views and samplers through their heaps: a texture turned to the target's
/// pixels one by one, its channels in another order.
#[test]
fn a_texture_through_the_heaps() {
    let s = Scene::new();
    let source = s.rig.texture(TextureDesc { mips: 2, ..flat(Format::Rgba8Unorm, 128, 96, usage::SAMPLED) });
    Random(8).fill(bytes_mut(&source.memory));
    let views = s.rig.device.views(5).unwrap();
    let samplers = s.rig.device.samplers(3).unwrap();
    let view = ViewDesc::Texture { texture: source.clone(), format: Format::Rgba8Unorm, dimension: Dimension::D2, mip: 1, mips: 1, layer: 0, layers: 1, plane: 0, swizzle: [2, 1, 0, 5], write: false };
    views.set(4, &view).unwrap();
    samplers.set(2, &SamplerDesc { min: Filter::Point, mag: Filter::Point, mip: Filter::Point, anisotropy: 1, wrap: [Wrap::Clamp; 3], bias: 0.0, min_lod: 0.0, max_lod: 9.0, compare: None, border: [0.0; 4] }).unwrap();
    let mut b = Builder::new(Stage::Pixel);
    let at = [(SysValue::PositionX, 1.0 / 64.0), (SysValue::PositionY, 1.0 / 48.0)].map(|(value, scale)| {
        let (v, scale) = (b.one(Op::System(value)), b.f32(scale));
        b.bin(opos_shader::Bin::Mul, v, scale)
    });
    let (zero, one, two) = (b.f32(0.0), b.i32(1), b.i32(2));
    let (view, sampler) = (Bound { table: 7, index: one, varies: false }, Bound { table: 8, index: two, varies: false });
    let color = b.op(4, Op::Sample { view, sampler, at: [at[0], at[1], zero, zero], lod: Lod::Exact(zero), least: None, offset: [0; 3], compare: None });
    (0..4).for_each(|c| b.output(0, c, None, color[c as usize]));
    let desc = GraphicsDesc { pixel: Some(Arc::new(b.finish().unwrap())), ..graphics(Format::Rgba8Unorm) };
    let pipeline = s.rig.device.graphics(&desc).unwrap();
    let got = s.draw(|list| {
        list.push(Command::Heaps { views: views.address(), samplers: samplers.address() });
        list.root(false, 7, &[3, 0]);
        list.push(Command::Pipeline(pipeline));
        list.push(draw(6));
    });
    let mip = &source.layout.mips[1];
    let mut want = painted(0, &[]);
    for (x, y) in (RIGHT[1]..RIGHT[3]).flat_map(|y| (RIGHT[0]..RIGHT[2]).map(move |x| (x, y))) {
        let at = mip.offset as usize + (y * mip.row + x * 4) as usize;
        let t = &bytes(&source.memory)[at..at + 4];
        want[(y * SIZE[0] + x) as usize] = u32::from_le_bytes([t[2], t[1], t[0], 255]);
    }
    assert_eq!(got, want);
}

/// A topology that a list sets draws as a pipeline of its own does, until the
/// next pipeline.
#[test]
fn topologies_as_a_command() {
    use Topology::*;
    let rig = Rig::new();
    let mut r = Random(12);
    let corners: Vec<f32> = (0..12).flat_map(|_| [r.below(2000) as f32 / 1000.0 - 1.0, r.below(2000) as f32 / 1000.0 - 1.0, 0.0, r.below(2) as f32, r.below(2) as f32, 1.0, 1.0]).collect();
    let corners = rig.floats(&corners);
    let index = rig.words(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    let target = rig.texture(flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET));
    let with = |topology| rig.device.graphics(&GraphicsDesc { topology, ..graphics(Format::Rgba8Unorm) }).unwrap();
    let draws = [
        Command::Draw { vertices: 12, instances: 1, first: 0, first_instance: 0 },
        Command::DrawIndexed { indices: 12, instances: 1, first: 0, base: 0, first_instance: 0 },
        Command::Indirect { layout: [IndirectArg::Draw].into(), args: rig.words(&[12, 1, 0, 0]), stride: 16, most: 1, counter: None },
    ];
    for (i, draw) in draws.iter().enumerate() {
        let drawn = |set: &[Command]| {
            rig.run(|list| {
                list.push(Command::ClearColor { target: attach(&target), color: [0.0; 4], areas: vec![] });
                list.targets(&[&target], None);
                list.push(vertices(&corners));
                list.push(Command::Indices { address: address(&index), size: 48, wide: true });
                set.iter().for_each(|c| list.push(c.clone()));
                list.push(draw.clone());
            });
            picture(&target)
        };
        for kind in [&[Lines, LineStrip][..], &[Triangles, TriangleStrip, TriangleFan]] {
            let plain: Vec<_> = kind.iter().map(|&t| drawn(&[Command::Pipeline(with(t))])).collect();
            assert!(plain.windows(2).all(|p| p[0] != p[1]), "two topologies draw the same");
            for (&own, before) in kind.iter().zip(&plain) {
                for (&set, want) in kind.iter().zip(&plain) {
                    let (pipeline, topology) = (Command::Pipeline(with(own)), Command::Topology(set));
                    assert!(drawn(&[pipeline.clone(), topology.clone()]) == *want, "draw {i}: {set:?} in place of {own:?}");
                    assert!(drawn(&[pipeline.clone(), topology, pipeline]) == *before, "draw {i}: {set:?} outlives its pipeline");
                }
            }
        }
    }
}

/// Without targets the viewport and the scissor say how large a draw is.
#[test]
fn draws_without_targets() {
    use opos_shader::{AtomicOp, Place};
    let rig = Rig::new();
    let mut b = Builder::new(Stage::Pixel);
    let (zero, one) = (b.i32(0), b.i32(1));
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
    let desc = GraphicsDesc { pixel: Some(Arc::new(b.finish().unwrap())), targets: vec![], ..graphics(Format::Rgba8Unorm) };
    let pipeline = rig.device.graphics(&desc).unwrap();
    let corners = rig.floats(&rectangle([1, 1], [0, 0, 1, 1], 0.0, RED));
    let whole = [-32768, -32768, 32767, 32767];
    for (view, scissor, pixels) in [
        ([10.0, 5.0, 40.0, 20.0], whole, 800),
        ([0.0, 0.0, 3000.0, 2.0], whole, 6000),
        ([3000.0, 2000.0, 100.0, 100.0], [3050, 0, 4000, 2010], 500),
        ([-10.0, -10.0, 20.0, 20.0], whole, 100),
        ([0.0, 0.0, 64.0, 64.0], [5, 5, 5, 60], 0),
    ] {
        let count = rig.words(&[0]);
        let seen = rig.words(&[0; 2]);
        rig.run(|list| {
            list.push(Command::Pipeline(pipeline.clone()));
            list.push(vertices(&corners));
            list.root(false, 0, &halves(&count));
            list.push(Command::Viewports(vec![Viewport { x: view[0], y: view[1], width: view[2], height: view[3], near: 0.0, far: 1.0 }]));
            list.push(Command::Scissors(vec![scissor]));
            list.push(Command::QueryBegin { kind: QueryKind::Samples, to: seen.clone() });
            list.push(draw(0));
            list.push(Command::QueryEnd { kind: QueryKind::Samples, to: seen.clone() });
        });
        assert_eq!((read_words(&count)[0], read_words(&seen)[0]), (pixels, pixels), "{view:?} {scissor:?}");
    }
}
