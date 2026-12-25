//! Figures: samples, triangles, draws and turns of loops a second through the
//! layer, with real shaders on every thread of the crew.
//! Only `limits` has marks to reach.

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

/// The least time of many tries, in microseconds.
fn least(tries: u32, work: impl Fn()) -> f64 {
    let one = |_| {
        let start = std::time::Instant::now();
        work();
        start.elapsed().as_secs_f64() * 1e6
    };
    (0..tries).map(one).fold(f64::MAX, f64::min)
}

/// What Direct3D's runtimes do thousands of times a frame. A limit holds for
/// the least time, which other work on the PC does not change.
#[test]
fn limits() {
    let rig = Rig::new();
    // A pipeline whose shaders were prepared.
    let descs: Vec<GraphicsDesc> = (0..4).map(|mask| GraphicsDesc { targets: vec![Target { format: Format::Rgba8Unorm, blend: None, logic: None, mask }], ..graphics(Format::Rgba8Unorm) }).collect();
    for d in &descs {
        rig.device.prepare(&d.vertex).unwrap();
        rig.device.prepare(d.pixel.as_ref().unwrap()).unwrap();
    }
    let pipeline = least(200, || descs.iter().for_each(|d| _ = rig.device.graphics(d).unwrap())) / descs.len() as f64;

    // Entries of plain heaps, each copied from anywhere by itself.
    const COUNT: usize = 100_000;
    let heap = || rig.device.plain_heap(opos_gputypes::backend::Purpose::Views, (COUNT * VIEW_BYTES) as u64).unwrap();
    let (from, to) = (heap(), heap());
    let view = |i: usize| ViewDesc::Buffer { buffer: Buffer { offset: i as u64 % 1000 * 4, size: 4, ..rig.words(&[0; 1000]) }, stride: 0, format: Format::R32Uint, write: false, counter: None };
    let some: Vec<_> = (0..64).map(|i| rig.device.pack_view(&view(i)).unwrap()).collect();
    bytes_mut(&from).chunks_exact_mut(VIEW_BYTES).zip(some.iter().cycle()).for_each(|(slot, view)| slot.copy_from_slice(view));
    let mut r = Random(3);
    let order: Vec<usize> = (0..COUNT).map(|_| r.below(COUNT as u32) as usize).collect();
    let copies = least(20, || {
        for (i, &from_slot) in order.iter().enumerate() {
            // SAFETY: slots inside two heaps, which nobody else uses.
            unsafe { from.cpu.add(from_slot * VIEW_BYTES).copy_to_nonoverlapping(to.cpu.add(i * VIEW_BYTES), VIEW_BYTES) };
        }
    });
    assert!(order.iter().enumerate().all(|(i, f)| bytes(&to)[i * VIEW_BYTES..][..VIEW_BYTES] == some[f % 64]));
    println!("OPOS-METRIC layer_pipeline us={pipeline:.2}");
    println!("OPOS-METRIC layer_descriptors ms_per_100k={:.2}", copies / 1e3);
    if !cfg!(debug_assertions) {
        assert!(pipeline < 20.0, "a pipeline from ready code takes {pipeline:.1} us");
        assert!(copies < 5000.0, "{COUNT} descriptors take {copies:.0} us");
    }
}
