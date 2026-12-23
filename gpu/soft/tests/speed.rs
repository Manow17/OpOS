//! Figures, without a mark to reach: samples and triangles a second through
//! the layer, with real shaders on every thread of the crew.

mod common;

use common::*;
use opos_gputypes::*;

const SIZE: [u32; 2] = [1280, 720];
const COLOR: [f32; 4] = [0.2, 0.4, 0.6, 1.0];

/// How often a second the list runs: the best of a few short tries, since
/// the PC has other things to do. Built for debugging it only has to run.
fn often(rig: &Rig, corners: &Buffer, count: u32) -> f64 {
    let target = rig.texture(flat(Format::Bgra8Unorm, SIZE[0], SIZE[1], usage::TARGET));
    let pipeline = rig.device.graphics(&graphics(Format::Bgra8Unorm)).unwrap();
    let (tries, least) = if cfg!(debug_assertions) { (1, 1) } else { (8, 40) };
    let try_it = |_| {
        let (start, mut n) = (std::time::Instant::now(), 0);
        while n == 0 || start.elapsed().as_millis() < least {
            rig.run(|list| {
                list.targets(&[&target], None);
                list.push(Command::Pipeline(pipeline.clone()));
                list.push(vertices(corners));
                list.push(Command::Draw { vertices: count, instances: 1, first: 0, first_instance: 0 });
            });
            n += 1;
        }
        f64::from(n) / start.elapsed().as_secs_f64()
    };
    (0..tries).map(try_it).fold(0.0, f64::max)
}

#[test]
fn figures() {
    const SMALL: u32 = 10; // a side, in pixels
    let rig = Rig::new();
    let screen = rig.floats(&rectangle(SIZE, [0, 0, SIZE[0], SIZE[1]], 0.0, COLOR));
    let fill = often(&rig, &screen, 6) * f64::from(SIZE[0] * SIZE[1]);
    let mut r = Random(5);
    let mut at = |side: u32| r.below(SIZE[side as usize] - SMALL);
    let squares: Vec<f32> = (0..5000).flat_map(|_| [at(0), at(1)]).collect::<Vec<_>>().chunks(2).flat_map(|p| rectangle(SIZE, [p[0], p[1], p[0] + SMALL, p[1] + SMALL], 0.0, COLOR)).collect();
    let triangles = often(&rig, &rig.floats(&squares), 30000) * 10000.0;
    println!("OPOS-METRIC soft_fill msamples_per_s={:.0}", fill / 1e6);
    println!("OPOS-METRIC soft_triangles size={SMALL} mtriangles_per_s={:.2}", triangles / 1e6);
}
