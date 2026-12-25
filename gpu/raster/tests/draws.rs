//! Whole draws: random ones on one thread and on many, memory that ends at a
//! page nobody may touch, and what single states do.

mod common;
use common::*;
use opos_gputypes::backend::Crew;
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_raster::{Counts, Drawing, Plane, Stream};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
}
const PAGE: usize = 4096;

/// Memory between two pages that nobody may touch, against either of them.
struct Guarded {
    base: *mut u8,
    start: usize,
    size: usize,
}
impl Guarded {
    fn new(size: usize, at_end: bool) -> Guarded {
        let whole = size.next_multiple_of(PAGE);
        // SAFETY: plain reservations.
        unsafe {
            let base = VirtualAlloc(std::ptr::null_mut(), whole + 2 * PAGE, 0x2000, 1).cast::<u8>();
            assert!(!base.is_null());
            if whole > 0 {
                assert!(!VirtualAlloc(base.add(PAGE).cast(), whole, 0x1000, 4).is_null());
            }
            Guarded { base, start: PAGE + if at_end { whole - size } else { 0 }, size }
        }
    }
    fn of<T: Copy>(v: &[T]) -> Guarded {
        let g = Guarded::new(std::mem::size_of_val(v), true);
        // SAFETY: as many bytes.
        unsafe { std::ptr::copy_nonoverlapping(v.as_ptr().cast(), g.ptr(), g.size) };
        g
    }
    fn ptr(&self) -> *mut u8 {
        // SAFETY: inside the reservation.
        unsafe { self.base.add(self.start) }
    }
    fn all(&mut self) -> &mut [u8] {
        // SAFETY: committed, ours.
        unsafe { std::slice::from_raw_parts_mut(self.ptr(), self.size) }
    }
}
impl Drop for Guarded {
    fn drop(&mut self) {
        // SAFETY: from VirtualAlloc.
        unsafe { VirtualFree(self.base.cast(), 0, 0x8000) };
    }
}

/// Twenty-eight threads of which at most eight work at a time, so that the
/// tests leave the PC to others; `OPOS_THREADS=all` lets all work.
struct Crowd {
    running: Mutex<usize>,
    free: Condvar,
    most: usize,
}
impl Crowd {
    fn new() -> Crowd {
        Crowd { running: Mutex::new(0), free: Condvar::new(), most: if std::env::var("OPOS_THREADS").is_ok_and(|v| v == "all") { 28 } else { 8 } }
    }
}
impl Crew for Crowd {
    fn threads(&self) -> usize {
        28
    }
    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..28 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= jobs {
                            return;
                        }
                        let mut n = self.free.wait_while(self.running.lock().unwrap(), |n| *n >= self.most).unwrap();
                        *n += 1;
                        drop(n);
                        work(i);
                        *self.running.lock().unwrap() -= 1;
                        self.free.notify_one();
                    }
                });
            }
        });
    }
}

/// Runs the jobs one after another, the last first: an order that no crew
/// promises to avoid.
struct Backwards;
impl Crew for Backwards {
    fn threads(&self) -> usize {
        1
    }
    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        (0..jobs).rev().for_each(work);
    }
}

fn odd(r: &mut Random) -> f32 {
    r.pick(&[1e6, -1e6, 40000.5, -40000.5, -32769.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -f32::MAX, 1e-40, 0.0, -0.0, 1e20, -1e20, 32768.0, -1.0])
}

/// A random draw: whatever the seed says, over the same memory for any crew.
/// Gives the targets' bytes and the counts. `many` is the most vertices.
fn random_draw(seed: u64, many: u32, crew: &dyn Crew) -> (Vec<Vec<u8>>, Counts) {
    let mut r = Random(seed.wrapping_mul(0x9e3779b97f4a7c15) | 1);
    let samples = r.pick(&[1, 1, 2, 4, 8]);
    let (w, h) = (r.between(1, 200) as u32, r.between(1, 200) as u32);
    let layers = r.pick(&[1, 1, 3]);
    let wild = r.next() % 4 == 0;
    let slots = 3;
    let (mut vs, v) = {
        let kinds = [Interpolate::Smooth, r.pick(&[Interpolate::Linear, Interpolate::Centroid, Interpolate::Flat, Interpolate::Sample])];
        pass(&kinds)
    };
    let kinds: Vec<Interpolate> = vs.outputs.iter().map(|o| o.kind).collect();
    if layers > 1 {
        std::sync::Arc::make_mut(&mut vs).outputs[2].system = Some(Sys::Layer);
    }
    let mut s = shader(Stage::Pixel, kinds.iter().map(|&k| io(k)).collect(), vec![io(Interpolate::Flat); 2]);
    let kill = r.next() % 3 == 0;
    if kill {
        s.blocks[0].push(Inst { first: Value(0), count: 0, op: Op::Discard(Value(0)) });
    }
    if r.next() % 4 == 0 {
        s.outputs.resize(9, Io { mask: 0, kind: Interpolate::Flat, system: None });
        s.outputs[8].mask = 1;
    }
    let deep = s.outputs.len() > 8;
    let (ps, p) = native(s, move |r| {
        let mut killed = 0;
        for l in r.lanes() {
            let c: [f32; 4] = std::array::from_fn(|c| r.f(1, c, l));
            r.set4(0, l, c);
            r.set4(1, l, [c[3], c[2], c[1], c[0]]);
            if kill && c[0] > 0.6 {
                killed |= 1 << l;
            }
            if deep {
                r.set(8, 0, l, c[1].to_bits());
            }
        }
        r.call.killed = killed;
    });
    let formats = [(Format::Rgba8Unorm, 4), (Format::Bgra8Unorm, 4), (Format::Rgba32Float, 16)];
    let picked = [r.pick(&formats), r.pick(&formats)];
    let mut state = desc(&vs, Some(&ps), elements(slots), picked[0].0, samples);
    state.topology = r.pick(&[Topology::Triangles, Topology::Triangles, Topology::TriangleStrip, Topology::TriangleFan, Topology::Lines, Topology::LineStrip, Topology::Points]);
    state.strip_cut = r.next() % 2 == 0;
    state.raster.wire = r.next() % 6 == 0;
    state.raster.cull = r.pick(&[Cull::None, Cull::None, Cull::Front, Cull::Back]);
    state.raster.clip_depth = r.next() % 4 != 0;
    state.raster.bias = r.between(-1000, 1000);
    if wild && r.next() % 3 == 0 {
        state.raster.bias = r.pick(&[i32::MIN, i32::MAX, 0]);
        (state.raster.bias_slope, state.raster.bias_clamp) = (odd(&mut r), odd(&mut r));
    }
    let over = Blend { src: Factor::SrcAlpha, dst: Factor::InvSrcAlpha, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::InvSrcAlpha, op_alpha: BlendOp::Add };
    state.targets = picked.map(|(format, _)| Target { format, blend: (r.next() % 2 == 0).then_some(over), logic: None, mask: r.pick(&[15, 15, 15, 7]) }).to_vec();
    state.alpha_to_coverage = r.next() % 8 == 0;
    state.sample_mask = r.pick(&[u32::MAX, u32::MAX, 0x55]);
    let (depth_format, depth_bytes) = r.pick(&[(Format::D32Float, 4), (Format::D24UnormS8, 4), (Format::D16Unorm, 2), (Format::D32FloatS8, 8)]);
    let face = StencilFace { fail: StencilOp::IncWrap, depth_fail: StencilOp::Invert, pass: StencilOp::DecWrap, test: Compare::LessEqual };
    state.depth = Depth { test: r.pick(&[None, Some(Compare::Less), Some(Compare::GreaterEqual), Some(Compare::NotEqual)]), write: r.next() % 4 != 0, stencil: r.next() % 2 == 0, read_mask: 0x7f, write_mask: 0xff, front: face, back: KEEP };
    state.depth_format = depth_format;

    let count = r.pick(&[3, 30, 300, many]);
    let vertices: Vec<[f32; 12]> = (0..count)
        .map(|_| {
            let w = 0.25 + r.unit() * 3.0;
            let big = if count > 300 { 0.05 } else if count > 30 { 0.3 } else { 1.5 };
            let mid = [r.unit() * 2.0 - 1.0, r.unit() * 2.0 - 1.0];
            let mut v = [0.0; 12];
            v[0] = (mid[0] + (r.unit() - 0.5) * big) * w;
            v[1] = (mid[1] + (r.unit() - 0.5) * big) * w;
            v[2] = r.unit() * 1.2 * w - 0.1;
            v[3] = if r.next() % 10 == 0 { -w } else { w };
            v[4..].iter_mut().for_each(|v| *v = r.unit());
            if layers > 1 {
                v[8] = f32::from_bits(r.next() % 4);
            }
            if wild && r.next() % 5 == 0 {
                v[r.next() as usize % 12] = odd(&mut r);
            }
            v
        })
        .collect();
    let vertices = Guarded::of(&vertices);
    let indices: Vec<u16> = (0..count).map(|_| if r.next() % 20 == 0 { 0xffff } else { (r.next() % (count + 5)) as u16 }).collect();
    let indices = Guarded::of(&indices);

    // Targets with rows no longer than needed, against either border.
    let end = r.next() % 2 == 0;
    let mut memory: Vec<Guarded> = Vec::new();
    let mut plane = |format, bytes: usize| {
        let row = w as usize * samples as usize * bytes;
        let mut g = Guarded::new(row * (h * layers) as usize, end);
        g.all().iter_mut().enumerate().for_each(|(i, b)| *b = (i * 37 % 251) as u8);
        let plane = Plane { base: g.ptr(), row: row as u32, layer: (row * h as usize) as u64, layers, width: w, height: h, samples, format };
        memory.push(g);
        plane
    };
    let planes = [plane(picked[0].0, picked[0].1), plane(picked[1].0, picked[1].1), plane(depth_format, depth_bytes)];
    let mut views = vec![full(w, h)];
    if r.next() % 2 == 0 {
        views[0] = Viewport { x: r.unit() * 40.0 - 20.0, y: r.unit() * 40.0 - 20.0, width: r.unit() * 300.0, height: r.unit() * 300.0, near: r.unit(), far: r.unit() };
    }
    if wild {
        let v = &mut views[0];
        *match r.next() % 6 {
            0 => &mut v.x,
            1 => &mut v.y,
            2 => &mut v.width,
            3 => &mut v.height,
            4 => &mut v.near,
            _ => &mut v.far,
        } = odd(&mut r);
    }
    let scissors = if r.next() % 2 == 0 { EVERYWHERE.to_vec() } else { vec![[r.between(-50, w as i32 / 2), r.between(-50, h as i32 / 2), r.between(w as i32 / 2, 1000), r.between(h as i32 / 2, 1000)]] };
    let mut d = drawing(&state, &v, Some(&p), None, &views, Stream { base: vertices.ptr(), size: vertices.size as u32, stride: 48 }, count);
    d.color[0] = Some(planes[0]);
    d.color[1] = Some(planes[1]);
    d.depth = Some(planes[2]);
    d.scissors = &scissors;
    d.stencil = 0x10;
    d.instances = if count > 300 { 1 } else { r.pick(&[1, 1, 2, 7]) };
    if r.next() % 2 == 0 {
        d.indices = Some((Stream { base: indices.ptr(), size: indices.size as u32, stride: 2 }, false));
        d.base = r.between(-3, 3);
        d.first = r.next() % 4;
    }
    let far = [i32::MIN, i32::MAX, i32::MIN + 1, -1, 0, 70000];
    let scissors: Vec<[i32; 4]> = if wild && r.next() % 3 == 0 { vec![std::array::from_fn(|i| if r.next() % 2 == 0 { r.pick(&far) } else { d.scissors[0][i] })] } else { d.scissors.to_vec() };
    d.scissors = &scissors;
    if wild && r.next() % 4 == 0 {
        d.base = r.pick(&far);
        d.first = r.pick(&[0, u32::MAX, u32::MAX - 2, 1 << 31]);
        d.first_instance = r.pick(&[0, u32::MAX]);
    }
    // SAFETY: the memory is ours.
    let counts = unsafe { opos_raster::draw(&d, crew) };
    (memory.iter_mut().map(|m| m.all().to_vec()).collect(), counts)
}

/// Fewer draws where nothing is optimized.
const fn draws(n: u64) -> u64 {
    if cfg!(debug_assertions) { n / 8 } else { n }
}

/// The tests here take turns: each uses eight threads.
static TURN: Mutex<()> = Mutex::new(());

#[test]
fn the_picture_does_not_depend_on_the_threads() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let crowd = Crowd::new();
    let mut drawn = 0;
    for seed in 0..draws(240) {
        let (one, counts) = random_draw(seed, 5000, &Threads(1));
        drawn += (counts.samples > 0) as u32;
        for (name, crew) in [("backwards", &Backwards as &dyn Crew), ("28 threads", &crowd)] {
            let (many, others) = random_draw(seed, 5000, crew);
            assert!(one == many, "seed {seed}, {name}: another picture");
            assert_eq!(counts, others, "seed {seed}, {name}");
        }
    }
    println!("{drawn} of {} draws left something", draws(240));
    assert!(drawn as u64 > draws(120));
}

#[test]
fn nothing_is_written_outside() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    // Random draws in memory between forbidden pages.
    let next = AtomicU32::new(1000);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed as u64 >= 1000 + draws(8000) {
                        return;
                    }
                    random_draw(seed as u64, 600, &Threads(1));
                }
            });
        }
    });
}

/// A large draw whose shaders have no loops ends soon after it is stopped,
/// whichever of them runs then.
#[test]
fn a_stopped_draw_ends() {
    const SIDE: u32 = 256;
    for (threads, by_pixels) in [(1, true), (8, true), (1, false), (8, false)] {
        // Many chunks of small ones, or some that fill the target.
        let (size, times) = if by_pixels { (4.0, 400) } else { (0.01, 30_000) };
        let corners = [[-1.0, -1.0, 0.5, 1.0], [size - 1.0, -1.0, 0.5, 1.0], [-1.0, size - 1.0, 0.5, 1.0]].repeat(times);
        let (stop, after) = (AtomicU32::new(0), AtomicU32::new(0));
        let seen = |pixels: bool| {
            if stop.load(Ordering::Relaxed) != 0 {
                after.fetch_add(1, Ordering::Relaxed);
            } else if pixels == by_pixels {
                stop.store(1, Ordering::Relaxed);
            }
        };
        let (vs, v) = native(shader(Stage::Vertex, vec![io(Interpolate::Flat)], vec![sys(Sys::Position)]), |r: &mut Run| {
            seen(false);
            for l in r.lanes() {
                r.set4(0, l, std::array::from_fn(|c| r.f(0, c, l)));
            }
        });
        let (ps, p) = native(shader(Stage::Pixel, vec![], vec![io(Interpolate::Flat)]), |r: &mut Run| {
            seen(true);
            r.lanes().for_each(|l| r.set4(0, l, [1.0; 4]));
        });
        let desc = desc(&vs, Some(&ps), elements(1), Format::Rgba32Float, 1);
        let image = Image::new(SIDE, SIDE, 1, 1, Format::Rgba32Float, 16);
        let views = [full(SIDE, SIDE)];
        let d = Drawing { stop: &stop, ..drawing(&desc, &v, Some(&p), Some(&image), &views, stream(&corners, 16), corners.len() as u32) };
        draw(&d, threads);
        assert_ne!(stop.load(Ordering::Relaxed), 0);
        // A chunk of vertices or a primitive in a bin for each thread.
        let (after, most) = (after.load(Ordering::Relaxed), threads as u32 * (3 * 1024 + 64 * 64) / 8);
        assert!(after <= most, "{after} shaders ran after the stop, with {threads} threads");
    }
}
