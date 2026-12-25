//! Figures, without a mark to reach: samples, triangles, draws and turns of
//! loops a second through the layer, with real shaders on every thread of the crew.

mod common;

use common::*;
use opos_gpu::List;
use opos_gputypes::*;
use opos_shader::{Bin, Cmp, Op, Type};

const SIZE: [u32; 2] = [1280, 720];
const COLOR: [f32; 4] = [0.2, 0.4, 0.6, 1.0];

/// How often a second a list runs: the best of a few short tries, since the
/// PC has other things to do. Built for debugging it only has to run.
fn often(rig: &Rig, record: impl Fn(&mut List)) -> f64 {
    let (tries, least) = if cfg!(debug_assertions) { (1, 1) } else { (8, 40) };
    let try_it = |_| {
        let (start, mut n) = (std::time::Instant::now(), 0);
        while n == 0 || start.elapsed().as_millis() < least {
            rig.run(&record);
            n += 1;
        }
        f64::from(n) / start.elapsed().as_secs_f64()
    };
    (0..tries).map(try_it).fold(0.0, f64::max)
}

/// The same of `draws` draws, which share `count` vertices.
fn draws(rig: &Rig, corners: &Buffer, count: u32, draws: u32) -> f64 {
    let target = rig.texture(flat(Format::Bgra8Unorm, SIZE[0], SIZE[1], usage::TARGET));
    let pipeline = rig.device.graphics(&graphics(Format::Bgra8Unorm)).unwrap();
    let each = count / draws;
    often(rig, |list| {
        list.targets(&[&target], None);
        list.push(Command::Pipeline(pipeline.clone()));
        list.push(vertices(corners));
        (0..draws).for_each(|i| list.push(Command::Draw { vertices: each, instances: 1, first: i * each, first_instance: 0 }));
    })
}

/// Turns of a loop that does next to nothing, by all lanes in a second.
fn loops(rig: &Rig) -> f64 {
    const TURNS: i32 = 10_000;
    const GROUPS: u32 = 1024;
    let mut b = compute([8, 1, 1], 0);
    let (zero, one, turns) = (b.i32(0), b.i32(1), b.i32(TURNS));
    let count = b.var(Type::I32);
    b.repeat(&mut |b| {
        let v = b.get(count);
        let v = b.bin(Bin::Add, v, one);
        b.set(count, v);
        let done = b.cmp(Cmp::Eq, v, turns);
        b.when(done, &mut |b| _ = b.op(0, Op::Break), None);
    });
    let v = b.get(count);
    b.op(1, Op::Atomic { op: opos_shader::AtomicOp::Add, on: opos_shader::Place::Root(0), at: zero, value: v, compare: None });
    let pipeline = rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap();
    let word = rig.words(&[0]);
    let times = often(rig, |list| {
        list.push(Command::Pipeline(pipeline.clone()));
        list.root(true, 0, &halves(&word));
        list.push(Command::Dispatch { groups: [GROUPS, 1, 1] });
    });
    times * f64::from(TURNS) * f64::from(GROUPS * 8)
}

#[test]
fn figures() {
    const SMALL: u32 = 10; // a side, in pixels
    let rig = Rig::new();
    let screen = rig.floats(&rectangle(SIZE, [0, 0, SIZE[0], SIZE[1]], 0.0, COLOR));
    let fill = draws(&rig, &screen, 6, 1) * f64::from(SIZE[0] * SIZE[1]);
    let mut r = Random(5);
    let mut at = |side: u32| r.below(SIZE[side as usize] - SMALL);
    let squares: Vec<f32> = (0..5000).flat_map(|_| [at(0), at(1)]).collect::<Vec<_>>().chunks(2).flat_map(|p| rectangle(SIZE, [p[0], p[1], p[0] + SMALL, p[1] + SMALL], 0.0, COLOR)).collect();
    let squares = rig.floats(&squares);
    let triangles = draws(&rig, &squares, 30000, 1) * 10000.0;
    let small = draws(&rig, &squares, 30000, 5000) * 5000.0;
    println!("OPOS-METRIC soft_fill msamples_per_s={:.0}", fill / 1e6);
    println!("OPOS-METRIC soft_triangles size={SMALL} mtriangles_per_s={:.2}", triangles / 1e6);
    println!("OPOS-METRIC soft_draws size={SMALL} kdraws_per_s={:.1}", small / 1e3);
    println!("OPOS-METRIC soft_loops gturns_per_s={:.2}", loops(&rig) / 1e9);
}
