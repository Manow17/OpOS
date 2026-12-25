//! The test scenes' shaders: the same results, and how much faster.

use opos_jit::compile;
use opos_shader::run::{Call, Help, Lanes, Program, SampleHow, SoftView, interpret};
use opos_shader::{Op, Place as Heap, Shader, write};
use std::sync::Arc;
use std::time::Instant;

/// Textures that cost next to nothing: what is measured is the shader.
mod flat {
    use super::*;
    type L = *const Lanes;
    unsafe fn fill(out: *mut Lanes, v: u32) {
        // SAFETY: four Lanes, all of a live quad's or nobody's.
        unsafe { (0..4).for_each(|k| *out.add(k) = [v; 8]) };
    }
    unsafe extern "C" fn sample(_: *const Call, _: L, _: L, _: *const SampleHow, _: L, _: L, _: L, _: u32, out: *mut Lanes) {
        unsafe { fill(out, 0.75f32.to_bits()) };
    }
    unsafe extern "C" fn fetch(_: *const Call, _: L, _: L, _: L, _: L, _: u32, out: *mut Lanes) {
        unsafe { fill(out, 0.75f32.to_bits()) };
    }
    unsafe extern "C" fn write(_: *const Call, _: L, _: L, _: L, _: u32) {}
    unsafe extern "C" fn atomic(_: *const Call, _: L, _: u32, _: L, _: L, _: L, _: u32, out: *mut Lanes) {
        unsafe { *out = [0; 8] };
    }
    unsafe extern "C" fn size(_: *const Call, _: L, _: L, _: u32, out: *mut Lanes) {
        unsafe { fill(out, 64) };
    }
    unsafe extern "C" fn barrier(_: *const Call) {}
    pub static HELP: Help = Help { sample, fetch, write, atomic, size, barrier, ..opos_shader::run::REFUSED };
}

const VIEWS: usize = 128; // 64: the second table
const WORDS: usize = 4096; // of a buffer, of which there are three

/// What a scene's shader finds: views at root 0 and 3, samplers at root 1, and
/// addresses wherever it looks for them.
struct Place {
    inputs: Vec<Lanes>,
    system: Vec<Lanes>,
    root: [u32; opos_gputypes::ROOT_WORDS],
    views: Vec<SoftView>,
    memory: Vec<u32>,
    shared: Vec<u32>,
    scratch: Vec<u32>,
    outputs: Vec<Lanes>,
}

impl Place {
    fn new(s: &Shader) -> Place {
        let mut memory = vec![0u32; 3 * WORDS];
        memory.iter_mut().enumerate().for_each(|(i, x)| *x = i as u32 % 7);
        let start = memory.as_mut_ptr().expose_provenance() as u64;
        let of = |k: usize| start + (k * WORDS * 4) as u64;
        let mut root = [3; opos_gputypes::ROOT_WORDS];
        (root[0], root[1], root[3]) = (0, 0, 64);
        for op in s.blocks.iter().flatten().map(|i| &i.op) {
            if let Op::Load { from: Heap::Root(n), .. } | Op::Store { to: Heap::Root(n), .. } | Op::Atomic { on: Heap::Root(n), .. } = op {
                let at = of(1 + *n as usize / 2 % 2);
                (root[*n as usize], root[*n as usize + 1]) = (at as u32, (at >> 32) as u32);
            }
        }
        let view = SoftView { base: start, layer: 0, width: 4 * WORDS as u32, height: 0, depth: 0, format: 0, dimension: 1, samples: 0, first_mip: 0, mips: 0, swizzle: 0, first_layer: 0, layers: 0, stride: 16, write: 1, texture_mips: 0, counter: of(3) - 4 };
        let number = |k: usize, i: usize| ((k * 3 + i) as f32 / 40.0).to_bits();
        let system = (0..opos_shader::SYSTEM_VALUES).map(|k| core::array::from_fn(|i| match k {
            2 => ((i & 1 | i >> 1 & 2) as f32 + 0.5).to_bits(),
            3 => ((i >> 1 & 1) as f32 + 0.5).to_bits(),
            4 | 5 => 1f32.to_bits(),
            6 => 0u32.wrapping_sub(i as u32 & 1),
            8 => 0xf,
            10..13 => 1,
            _ => i as u32,
        })).collect();
        Place { inputs: (0..4 * s.inputs.len()).map(|k| core::array::from_fn(|i| number(k, i))).collect(), system, root, views: vec![view; VIEWS], memory, shared: vec![0; s.shared as usize / 4 + 1], scratch: vec![0; 2 * s.scratch as usize + 8], outputs: vec![[0; 8]; 4 * s.outputs.len() + 1] }
    }

    fn call(&mut self) -> Call {
        Call { live: 0xff, helpers: 0, killed: 0, reserved: 0, inputs: self.inputs.as_ptr(), outputs: self.outputs.as_mut_ptr(), system: self.system.as_ptr(), root: self.root.as_ptr(), views: self.views.as_ptr().cast(), samplers: core::ptr::null(), shared: self.shared.as_mut_ptr().cast(), scratch: self.scratch.as_mut_ptr().cast(), ..Call::new(&flat::HELP) }
    }
}


#[test]
#[ignore = "waits: 11"]
fn the_scenes_shaders_give_the_same() {
    let all = opos_scene_shaders::all();
    assert!(!all.is_empty());
    for (name, s) in all {
        let run = |program: &dyn Program| {
            let mut place = Place::new(&s);
            let mut call = place.call();
            // SAFETY: everything the shader looks at is there.
            unsafe { program.run(&mut call) };
            // What a discarded lane gives is nobody's promise.
            let killed = call.killed;
            for o in &mut place.outputs {
                (0..8).filter(|i| killed >> i & 1 == 1).for_each(|i| o[i] = 0);
            }
            [place.outputs.concat(), place.memory, place.shared].concat()
        };
        let (ours, right) = (run(&*compile(&s).unwrap()), run(&*interpret(&Arc::new(s.clone()))));
        let near = |a: u32, b: u32| {
            let (x, y) = (f32::from_bits(a), f32::from_bits(b));
            a == b || x.is_nan() && y.is_nan() || (x - y).abs() <= 0.002 * y.abs().max(1.0) && y.abs() > 1e-6
        };
        for (i, (&a, &b)) in ours.iter().zip(&right).enumerate() {
            assert!(near(a, b), "{name}, word {i}: {a:#x}, not {b:#x}\n{}", write(&s));
        }
    }
}

/// Seconds that one run takes, the best of some.
fn time(program: &dyn Program, place: &mut Place, runs: u32) -> f64 {
    let mut call = place.call();
    let start = Instant::now();
    // SAFETY: everything the shader looks at is there.
    (0..runs).for_each(|_| unsafe { program.run(&mut call) });
    start.elapsed().as_secs_f64() / f64::from(runs)
}

/// Both in turn on one thread. Means something in release only.
#[test]
#[ignore = "waits: 11"]
fn speed() {
    let mut times = Vec::new();
    let mut compiling = 0.0;
    let all = opos_scene_shaders::all();
    for (name, s) in &all {
        let ours = compile(s).unwrap();
        compiling += (0..8).map(|_| {
            let start = Instant::now();
            drop(compile(s).unwrap());
            start.elapsed().as_secs_f64()
        }).fold(f64::MAX, f64::min);
        let right = interpret(&Arc::new(s.clone()));
        let mut place = Place::new(s);
        let mut best = [f64::MAX; 2];
        for _ in 0..8 {
            for (k, (program, runs)) in [(&ours, 5_000), (&right, 100)].into_iter().enumerate() {
                best[k] = best[k].min(time(&**program, &mut place, runs));
            }
        }
        times.push((best[1] / best[0], best, name));
    }
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (ratio, [ours, right], name) in &times {
        println!("{name:20} {:8.1} ns, interpreter {:9.1} ns: {ratio:6.1} times", ours * 1e9, right * 1e9);
    }
    let mean = (times.iter().map(|t| t.0.ln()).sum::<f64>() / times.len() as f64).exp();
    let [ours, right] = [0, 1].map(|k| times.iter().map(|t| t.1[k]).sum::<f64>());
    println!("OPOS-METRIC jit_times_interpreter {:.1} (all together; mean of ratios {mean:.1}, least {:.1})", right / ours, times[0].0);
    println!("OPOS-METRIC jit_compile_us {:.1} (each of {})", compiling * 1e6 / all.len() as f64, all.len());
}
