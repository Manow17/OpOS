//! Figures, without a mark to reach: samples and triangles a second on one
//! thread. A shader that is a Rust function costs next to nothing here.

mod common;
use common::*;
use opos_gputypes::shader::*;
use opos_gputypes::*;

const W: u32 = 1280;
const H: u32 = 720;

/// How often a second `f` runs: the best of ten short tries, since the PC
/// has other things to do.
fn often(mut f: impl FnMut()) -> f64 {
    let mut try_it = || {
        let (start, mut n) = (std::time::Instant::now(), 0);
        while n == 0 || start.elapsed().as_millis() < 25 {
            f();
            n += 1;
        }
        n as f64 / start.elapsed().as_secs_f64()
    };
    // Built for debugging it only has to run.
    let tries = if cfg!(debug_assertions) { 1 } else { 10 };
    (0..tries).map(|_| try_it()).fold(0.0, f64::max)
}

#[test]
fn figures() {
    let (vs, v) = pass(&[Interpolate::Smooth]);
    let (ps, p) = native(shader(Stage::Pixel, vec![io(Interpolate::Smooth); 2], vec![io(Interpolate::Flat)]), |r| {
        // SAFETY: the slots the shader declares.
        unsafe { std::ptr::copy_nonoverlapping(r.call.inputs.add(4), r.call.outputs, 4) };
    });
    let corner = |x, y, z, w: f32| [at(x, y, W as f32, H as f32, z).map(|v| v * w), [x / W as f32, y / H as f32, 0.3, 0.5]];
    let (w, h) = (W as f32, H as f32);
    let screen = |z| [corner(0.0, 0.0, z, 1.0), corner(w, 0.0, z, 2.0), corner(0.0, h, z, 1.0), corner(0.0, h, z, 1.0), corner(w, 0.0, z, 2.0), corner(w, h, z, 2.0)];
    let mut r = Random(77);
    let mut small = |size: f32| -> Vec<[[f32; 4]; 2]> {
        (0..20000)
            .flat_map(|_| {
                let (x, y, z) = (r.unit() * w, r.unit() * h, r.unit());
                [corner(x, y, z, 1.0), corner(x + size, y, z, 1.0), corner(x, y + size, z, 1.0)]
            })
            .collect()
    };
    let over = Blend { src: Factor::SrcAlpha, dst: Factor::InvSrcAlpha, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::InvSrcAlpha, op_alpha: BlendOp::Add };
    let deep = Depth { test: Some(Compare::LessEqual), write: true, stencil: false, read_mask: 255, write_mask: 255, front: KEEP, back: KEEP };
    let view = [full(W, H)];
    let run = |vertices: &[[[f32; 4]; 2]], samples, blend, depth: Option<f32>, name: &str| {
        let mut state = desc(&vs, Some(&ps), elements(2), Format::Bgra8Unorm, samples);
        state.targets[0].blend = blend;
        let image = Image::new(W, H, 1, samples, Format::Bgra8Unorm, 4);
        let mut z = Image::new(W, H, 1, samples, Format::D32Float, 4);
        if depth.is_some() {
            state.depth = deep;
        }
        let mut d = drawing(&state, &v, Some(&p), Some(&image), &view, stream(vertices, 32), vertices.len() as u32);
        d.depth = depth.map(|_| z.plane);
        let mut covered = 0;
        let mut wipe = || z.all().chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&depth.unwrap_or(1.0).to_le_bytes()));
        wipe();
        let n = often(|| covered = draw(&d, 1).samples);
        let samples_a_second = n * covered as f64;
        println!("{name}: {:.0} million samples, {:.2} million triangles a second", samples_a_second / 1e6, n * vertices.len() as f64 / 3e6);
        samples_a_second
    };
    let fill = run(&screen(0.5), 1, None, None, "screen");
    run(&screen(0.5), 1, Some(over), None, "screen, blended");
    run(&screen(0.5), 1, None, Some(1.0), "screen, depth");
    run(&screen(0.5), 1, None, Some(0.1), "screen, hidden");
    run(&screen(0.5), 4, None, Some(1.0), "screen, 4 samples, depth");
    for size in [4.0, 10.0, 40.0] {
        run(&small(size), 1, None, Some(1.0), &format!("triangles of {size}"));
    }
    run(&small(10.0)[..3], 1, None, Some(1.0), "one triangle a draw");
    println!("OPOS-METRIC raster_fill_msamples {:.0}", fill / 1e6);
}
