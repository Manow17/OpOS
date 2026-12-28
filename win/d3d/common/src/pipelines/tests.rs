//! One pipeline for equal descriptions, another for whatever differs.

use super::*;
use crate::tests::Spy;
use opos_gputypes::shader::{Interpolate, Io, Stage, Sys};
use opos_gputypes::*;
use opos_shader::Builder;
use std::boxed::Box;
use std::vec;

fn shader(stage: Stage) -> Arc<Shader> {
    let mut b = Builder::new(stage);
    let one = b.f32(1.0);
    for c in 0..4 {
        match stage {
            Stage::Vertex => b.output(0, c, Some(Sys::Position), one),
            _ => (0..2).for_each(|slot| b.output(slot, c, None, one)),
        }
    }
    let mut s = b.finish().unwrap();
    if stage == Stage::Vertex {
        s.inputs = vec![Io { mask: 0, kind: Interpolate::Flat, system: None }; 2];
    }
    Arc::new(s)
}

fn desc() -> GraphicsDesc {
    let face = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
    GraphicsDesc {
        vertex: shader(Stage::Vertex),
        middle: None,
        pixel: Some(shader(Stage::Pixel)),
        elements: vec![Element { slot: 0, format: Format::Rgba32Float, offset: 0, instances: 0, input: 0 }],
        topology: Topology::Triangles,
        strip_cut: false,
        raster: Raster { wire: false, cull: Cull::Back, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
        depth: Depth { test: Some(Compare::Less), write: true, stencil: true, read_mask: 255, write_mask: 255, front: face, back: face },
        depth_format: Format::D24UnormS8,
        targets: vec![Target { format: Format::Rgba8Unorm, blend: None, logic: None, mask: 15 }],
        alpha_to_coverage: false,
        samples: 1,
        sample_mask: u32::MAX,
    }
}

type Change = Box<dyn Fn(&mut GraphicsDesc)>;

#[test]
fn whatever_differs_is_another_pipeline() {
    let (device, spy) = Spy::device();
    let all = Pipelines::default();
    let base = desc();
    let blend = Blend { src: Factor::SrcAlpha, dst: Factor::InvSrcAlpha, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::Zero, op_alpha: BlendOp::Add };
    let blended = |change: fn(&mut Blend)| {
        move |d: &mut GraphicsDesc| {
            let mut b = blend;
            change(&mut b);
            d.targets[0].blend = Some(b);
        }
    };
    let changes: Vec<Change> = vec![
        Box::new(|_| ()),
        Box::new(|d| d.vertex = shader(Stage::Vertex)),
        Box::new(|d| d.pixel = Some(shader(Stage::Pixel))),
        Box::new(|d| d.pixel = None),
        Box::new(|d| d.elements.clear()),
        Box::new(|d| d.elements[0].slot = 1),
        Box::new(|d| d.elements[0].format = Format::Rg32Float),
        Box::new(|d| d.elements[0].offset = 4),
        Box::new(|d| d.elements[0].instances = 1),
        Box::new(|d| d.elements[0].input = 1),
        Box::new(|d| d.elements.push(Element { slot: 0, format: Format::Rgba32Float, offset: 0, instances: 0, input: 1 })),
        Box::new(|d| d.topology = Topology::TriangleStrip),
        Box::new(|d| d.topology = Topology::Points),
        Box::new(|d| d.strip_cut = true),
        Box::new(|d| d.raster.wire = true),
        Box::new(|d| d.raster.cull = Cull::None),
        Box::new(|d| d.raster.front_ccw = true),
        Box::new(|d| d.raster.clip_depth = false),
        Box::new(|d| d.raster.bias = -1),
        Box::new(|d| d.raster.bias_clamp = 1.0),
        Box::new(|d| d.raster.bias_slope = -0.0),
        Box::new(|d| d.depth.test = Some(Compare::Never)),
        Box::new(|d| (d.depth.test, d.depth.write) = (None, false)),
        Box::new(|d| d.depth.write = false),
        Box::new(|d| d.depth.stencil = false),
        Box::new(|d| d.depth.read_mask = 1),
        Box::new(|d| d.depth.write_mask = 1),
        Box::new(|d| d.depth.front.fail = StencilOp::Zero),
        Box::new(|d| d.depth.front.depth_fail = StencilOp::Zero),
        Box::new(|d| d.depth.front.pass = StencilOp::Zero),
        Box::new(|d| d.depth.front.test = Compare::Never),
        Box::new(|d| d.depth.back.pass = StencilOp::Zero),
        Box::new(|d| d.depth_format = Format::D32FloatS8),
        Box::new(|d| d.targets[0].format = Format::Bgra8Unorm),
        Box::new(|d| d.targets[0].mask = 7),
        Box::new(|d| (d.targets[0].format, d.targets[0].logic) = (Format::Rgba8Uint, Some(0))),
        Box::new(|d| (d.targets[0].format, d.targets[0].logic) = (Format::Rgba8Uint, Some(1))),
        Box::new(|d| d.targets[0].format = Format::Rgba8Uint),
        Box::new(|d| d.targets.push(d.targets[0])),
        Box::new(blended(|_| ())),
        Box::new(blended(|b| b.src = Factor::Src1)),
        Box::new(blended(|b| b.dst = Factor::Zero)),
        Box::new(blended(|b| b.op = BlendOp::Max)),
        Box::new(blended(|b| b.src_alpha = Factor::Zero)),
        Box::new(blended(|b| b.dst_alpha = Factor::One)),
        Box::new(blended(|b| b.op_alpha = BlendOp::Max)),
        Box::new(|d| d.alpha_to_coverage = true),
        Box::new(|d| d.samples = 4),
        Box::new(|d| d.sample_mask = 1),
    ];
    let descs: Vec<GraphicsDesc> = changes
        .iter()
        .map(|change| {
            let mut d = base.clone();
            change(&mut d);
            d
        })
        .collect();
    let made: Vec<_> = descs.iter().map(|d| all.get(&device, d).unwrap()).collect();
    for (i, a) in made.iter().enumerate() {
        assert!(made[..i].iter().all(|b| !Arc::ptr_eq(a, b)), "change {i} counts for nothing");
        assert!(Arc::ptr_eq(a, &all.get(&device, &descs[i].clone()).unwrap()), "change {i} is not found again");
    }
    assert_eq!(spy.pipelines(), descs.len());
    // A mistake is one again, and is not asked for twice.
    let wrong = GraphicsDesc { samples: 3, ..base.clone() };
    assert!((0..2).all(|_| matches!(all.get(&device, &wrong), Err(Error::Invalid(_)))));
}

/// What `Checks` refuse today is part of the key as well.
#[test]
fn stages_between_are_in_the_key() {
    let base = desc();
    let (a, b) = (shader(Stage::Vertex), shader(Stage::Vertex));
    let entry = OutEntry { stream: 0, from: Some(1), first: 0, count: 4, buffer: 0 };
    let out = StreamOut { entries: vec![entry], strides: [16, 0, 0, 0], drawn: Some(0) };
    let with = |change: &dyn Fn(&mut StreamOut)| {
        let mut o = out.clone();
        change(&mut o);
        Middle { out: Some(o), ..Middle::default() }
    };
    let middles = [
        Middle::default(),
        Middle { hull: Some([a.clone(), b.clone()]), ..Middle::default() },
        Middle { hull: Some([b.clone(), a.clone()]), ..Middle::default() },
        Middle { domain: Some(a.clone()), ..Middle::default() },
        Middle { geometry: Some(a), ..Middle::default() },
        with(&|_| ()),
        with(&|o| o.strides[1] = 4),
        with(&|o| o.drawn = None),
        with(&|o| o.drawn = Some(1)),
        with(&|o| o.entries[0].from = None),
        with(&|o| o.entries[0].from = Some(0)),
        with(&|o| o.entries[0].stream = 1),
        with(&|o| o.entries[0].first = 1),
        with(&|o| o.entries[0].count = 1),
        with(&|o| o.entries[0].buffer = 1),
        with(&|o| o.entries.push(entry)),
    ];
    let mut keys: Vec<Vec<u32>> = middles.iter().map(|m| graphics(&GraphicsDesc { middle: Some(m.clone()), ..base.clone() }).0).collect();
    keys.extend([Topology::Patches(3), Topology::Patches(4)].map(|topology| graphics(&GraphicsDesc { topology, ..base.clone() }).0));
    assert_eq!(keys[0], graphics(&base).0);
    assert!(keys.iter().enumerate().all(|(i, k)| !keys[..i].contains(k)));
}

#[test]
fn threads_make_one_pipeline_together() {
    let (device, spy) = Spy::device();
    let all = Pipelines::default();
    let base = desc();
    let made: Vec<_> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8).map(|_| s.spawn(|| all.get(&device, &base).unwrap())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(made.iter().all(|p| Arc::ptr_eq(p, &made[0])));
    assert_eq!(spy.pipelines(), 1);
}
