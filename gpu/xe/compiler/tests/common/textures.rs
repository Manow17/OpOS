//! Made-up textures: an answer is made from the question, as far as a texture
//! of that kind looks at it. The interpreter and compiled code ask the same.

use opos_shader::run::{Call, Help, Lanes, Program, SampleHow, SoftView};
use std::sync::Arc;

/// Runs a program among views of which some are textures of one kind.
pub struct Among {
    pub program: Arc<dyn Program>,
    pub views: Vec<usize>,
    pub kind: Kind,
    /// How many numbers a lane puts out: 0 at first.
    pub outputs: usize,
}

/// A view's dimension and samples, as a [`SoftView`] says them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Kind {
    pub dimension: u8,
    pub samples: u8,
}

pub const KINDS: [Kind; 6] = [
    Kind { dimension: 3, samples: 1 },
    Kind { dimension: 2, samples: 1 },
    Kind { dimension: 4, samples: 1 },
    Kind { dimension: 5, samples: 1 },
    Kind { dimension: 3, samples: 4 },
    Kind { dimension: 1, samples: 1 },
];

impl Program for Among {
    unsafe fn run(&self, call: &mut Call) {
        let count = self.views.iter().max().map_or(0, |n| n + 1).max(8);
        // SAFETY: a call has the views the shader names, eight at least here.
        let mut views: Vec<SoftView> = (0..count).map(|i| unsafe { call.views.cast::<SoftView>().add(i).read_unaligned() }).collect();
        for &i in &self.views {
            (views[i].dimension, views[i].samples) = (self.kind.dimension, self.kind.samples);
        }
        let (old, help) = (call.views, call.help);
        (call.views, call.help) = (views.as_ptr().cast(), &HELP);
        SUM.with(|s| s.set(0));
        // SAFETY: the same call with other views.
        unsafe { core::slice::from_raw_parts_mut(call.outputs, self.outputs).fill([0; 8]) };
        unsafe { self.program.run(call) };
        (call.views, call.help) = (old, help);
    }
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

fn answer(parts: &[u32]) -> u32 {
    parts.iter().fold(0, |h, &p| mix(h ^ u64::from(if f32::from_bits(p).is_nan() { 0x7fc0_0000 } else { p })).wrapping_add(1)) as u32
}

/// A float as arithmetic sees it: no denormals.
fn seen(x: u32) -> u32 {
    if f32::from_bits(x).is_subnormal() || x << 1 == 0 { 0 } else { x }
}

/// Which side of a cube a direction meets; 6 for one that is not a number or
/// whose length has no inverse.
fn side(at: [f32; 3]) -> u32 {
    let most = at.iter().fold(0f32, |m, x| m.max(x.abs()));
    if !at.iter().all(|x| x.is_finite()) || !(f32::MIN_POSITIVE..=8.507_059e37).contains(&most) {
        return 6;
    }
    let axis = at.iter().position(|x| x.abs() == most).expect("one is the longest");
    2 * axis as u32 + u32::from(at[axis] < 0.0)
}

/// Refuses a direction that is not on the cube.
pub fn on_cube(at: [f32; 3]) {
    let most = at.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!(side(at) == 6 || (most - 1.0).abs() < 1e-6, "{at:?} is not on the cube");
}

unsafe fn dimension(call: *const Call, view: u32) -> (u8, u8) {
    // SAFETY: the caller's.
    let v = unsafe { (*call).views.cast::<SoftView>().add(view as usize).read_unaligned() };
    (v.dimension, v.samples)
}

unsafe fn lane(v: *const Lanes, i: usize) -> [u32; 4] {
    // SAFETY: four Lanes.
    core::array::from_fn(|k| unsafe { (*v.add(k))[i] })
}

unsafe fn fill(live: u32, out: *mut Lanes, count: usize, ask: impl Fn(usize) -> Option<u32>) {
    for i in (0..8).filter(|i| live >> i & 1 == 1) {
        for k in 0..4 {
            let v = ask(i).filter(|_| k < count).map_or(0, |h| ((answer(&[h, k as u32]) as i32 >> 8) as f32 / 65536.0).to_bits());
            // SAFETY: four Lanes.
            unsafe { (*out.add(k))[i] = v };
        }
    }
}

/// What of whole coordinates counts. A cube's sides are layers.
fn texel(dimension: u8, [x, y, z, layer]: [u32; 4]) -> [u32; 3] {
    match dimension {
        2 => [x, 0, layer],
        3 => [x, y, layer],
        4 => [x, y, z],
        5 => [x, y, layer.wrapping_mul(6).wrapping_add(z)],
        _ => [x, 0, 0],
    }
}

unsafe extern "C" fn sample(call: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    // SAFETY: as `Help` says, for all of these.
    unsafe {
        let how = *how;
        let kind = how.kind & 3;
        let given = how.kind >> 8 & 3;
        let one = kind == 0 && !compare.is_null();
        fill(live, out, if one { 1 } else if kind == 2 { 2 } else { 4 }, |i| {
            let (dimension, _) = dimension(call, (*view)[i]);
            if dimension == 0 {
                return None;
            }
            let [x, y, z, layer] = lane(at, i).map(seen);
            let cube = dimension == 5;
            let place = match dimension {
                2 => [x, 0, layer],
                3 => [x, y, layer],
                4 => [x, y, z],
                5 => [side([x, y, z].map(f32::from_bits)), 0, layer],
                _ => [x, 0, 0],
            };
            let mut h = answer(&[(*view)[i], (*sampler)[i], kind, how.offset[0] as u32, how.offset[1] as u32, how.offset[2] as u32, place[0], place[1], place[2]]);
            if kind == 1 {
                h = answer(&[h, if compare.is_null() { how.channel } else { 0 }]);
            }
            // Slopes on a cube are asked as the mip they give.
            h = answer(&[h, if cube && given == 3 { 2 } else { given }]);
            let axes = match dimension {
                2 => 1,
                3 => 2,
                4 => 3,
                _ => 0,
            };
            match given {
                0 => {}
                3 if !cube => h = (0..axes).fold(h, |h, k| answer(&[h, seen((*lod.add(k))[i]), seen((*lod.add(3 + k))[i])])),
                _ if cube => {}
                _ => h = answer(&[h, seen((*lod)[i])]),
            }
            Some(if compare.is_null() { h } else { answer(&[h, seen((*compare)[i])]) })
        });
    }
}

/// Not so torn: what is asked nearly the same is answered nearly the same.
unsafe extern "C" fn smooth(call: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        let how = *how;
        let (kind, given) = (how.kind & 3, how.kind >> 8 & 3);
        let count = if kind == 0 && !compare.is_null() { 1 } else if kind == 2 { 2 } else { 4 };
        for i in (0..8).filter(|i| live >> i & 1 == 1) {
            let (dimension, _) = dimension(call, (*view)[i]);
            let [x, y, z, layer] = lane(at, i).map(|x| f32::from_bits(seen(x)));
            let place = match dimension {
                2 => [x, 0.0, layer],
                3 => [x, y, layer],
                4 => [x, y, z],
                5 if side([x, y, z]) == 6 => [layer, 0.0, 0.0],
                5 => {
                    let most = x.abs().max(y.abs()).max(z.abs());
                    [x / most + layer, y / most, z / most]
                }
                _ => [x, 0.0, 0.0],
            };
            let axes = [0, 0, 1, 2, 3, 0][usize::from(dimension)];
            let of = |v: *const Lanes| f32::from_bits((*v)[i]);
            let more = match given {
                0 => 0.0,
                3 => (0..axes).map(|k| of(lod.add(k)) - 2.0 * of(lod.add(3 + k))).sum(),
                _ if dimension == 5 => 0.0,
                _ => of(lod),
            } + if compare.is_null() { 0.0 } else { of(compare) };
            let base = answer(&[(*view)[i], (*sampler)[i], how.kind, if kind == 1 && compare.is_null() { how.channel } else { 0 }, how.offset[0] as u32, how.offset[1] as u32]);
            for k in 0..4 {
                let share = |n: u32| (answer(&[base, k as u32, n]) % 64) as f32 / 64.0;
                let v = share(0) + share(1) * place[0] + share(2) * place[1] + share(3) * place[2] + share(4) * more;
                (*out.add(k))[i] = if k < count { v.to_bits() } else { 0 };
            }
        }
    }
}

unsafe extern "C" fn fetch(call: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        fill(live, out, 4, |i| {
            let (dimension, samples) = dimension(call, (*view)[i]);
            let [x, y, z] = texel(dimension, lane(at, i));
            (dimension != 0).then(|| answer(&[(*view)[i], x, y, z, (*lod)[i], if samples > 1 { (*sample)[i] } else { 0 }]))
        });
    }
}

/// Adds what is written to one word: any order gives the same.
unsafe extern "C" fn write(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32) {
    unsafe {
        for i in (0..8).filter(|i| live >> i & 1 == 1) {
            let sum = SUM.with(|s| s.get());
            let [x, y, z] = texel(dimension(call, (*view)[i]).0, lane(at, i));
            let [a, b, c, d] = lane(values, i);
            SUM.with(|s| s.set(sum.wrapping_add(answer(&[(*view)[i], x, y, z, a, b, c, d]))));
        }
    }
}

thread_local! {
    /// What was written, all together.
    pub static SUM: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

unsafe extern "C" fn atomic(call: *const Call, view: *const Lanes, op: u32, at: *const Lanes, value: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        let compares = op == opos_shader::AtomicOp::CompareSwap as u32;
        for i in (0..8).filter(|i| live >> i & 1 == 1) {
            let [x, y, z] = texel(dimension(call, (*view)[i]).0, lane(at, i));
            let h = answer(&[(*view)[i], op, x, y, z, (*value)[i], if compares { (*compare)[i] } else { 0 }]);
            (*out)[i] = h;
            SUM.with(|s| s.set(s.get().wrapping_add(answer(&[h, 77]))));
        }
    }
}

unsafe extern "C" fn size(call: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes) {
    unsafe {
        for i in (0..8).filter(|i| live >> i & 1 == 1) {
            let (dimension, _) = dimension(call, (*view)[i]);
            let of = |k: u32| answer(&[(*view)[i], (*lod)[i], k]) % 4096 + 1;
            let all = match dimension {
                0 => [0; 4],
                1 => [answer(&[(*view)[i], 5]) % 4096, 0, 0, 0],
                2 => [of(0), 1, of(2), of(3)],
                _ => [0, 1, 2, 3].map(of),
            };
            (0..4).for_each(|k| (*out.add(k))[i] = all[k]);
        }
    }
}

unsafe extern "C" fn barrier(_: *const Call) {}

pub static HELP: Help = Help { sample, fetch, write, atomic, size, barrier, ..opos_shader::run::REFUSED };
pub static SMOOTH: Help = Help { sample: smooth, fetch, write, atomic, size, barrier, ..opos_shader::run::REFUSED };
