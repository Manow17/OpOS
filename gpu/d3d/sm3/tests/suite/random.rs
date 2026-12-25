//! Shaders at random, held against the reference to the last bit. Of pixel
//! shaders 3.0 it is the odd one out: in branches of loops and at the edges
//! of texels WARP and a GPU draw what we do. WARP rounds sums its own way, and
//! numbers up to 50 that cancel leave that much; now and then it gives a NaN
//! alone. With a judge, `SM3_RANDOM` and `SM3_FROM` say up to which one and
//! from which on to try more.

use crate::common::case::{Case, Tex};
use crate::common::points::{PASS_TEXEL, case, old, pixel, tame, vertex};
use crate::common::random::{Random, body};
use crate::common::{Bound, EXACT, hold, hold_now, judge};
use opos_sm3::Shape;

fn filled(c: Case) -> Case {
    let mut c = tame(c);
    let floats = |n: usize| {
        let n = n as f32;
        [0.5 * n - 3.0, 1.25 - 0.3 * n, (n * 0.37).fract(), 0.125 * n]
    };
    for n in 0..64 {
        c.vertex_constants.floats[n] = floats(n);
        c.pixel_constants.floats[n] = floats(n);
    }
    // What holds numbers in bounds, and makes an address of one.
    c.vertex_constants.floats[0] = [50.0, -50.0, 9.0, 0.7123];
    c.pixel_constants.floats[0] = [50.0, -50.0, 9.0, 0.7123];
    // The coordinates of textures.
    c.pixel_constants.floats[13..15].copy_from_slice(&[[0.93, 0.89, 0.87, 1.9], [0.0131, 0.0173, 0.0219, 0.0331]]);
    let ints = [[3, 2, 1, 0], [2, 9, -3, 0], [1, 0, 1, 0]];
    c.vertex_constants.ints[..3].copy_from_slice(&ints);
    c.pixel_constants.ints[..3].copy_from_slice(&ints);
    (c.vertex_constants.bools, c.pixel_constants.bools) = (0b0101, 0b0110);
    c
}

fn told([x, y, z, mip]: [u32; 4]) -> [f32; 4] {
    [x as f32 * 0.25, y as f32 - 3.0, z as f32 * 0.25, mip as f32 + 1.0]
}

fn make(kind: usize, seed: u64) -> Case {
    let r = &mut Random::new(seed * 8 + kind as u64);
    match kind {
        0 => filled(vertex(&format!("vs30-{seed}"), &body(r, false, 0x30, "o1"))),
        1 => {
            let mut c = filled(pixel(&format!("ps30-{seed}"), &format!("dcl_2d s0\ndcl_cube s1\ndcl_volume s2\n{}", body(r, true, 0x30, "oC0"))));
            c.texture(0, Tex::floats(Shape::Flat, [16, 8, 1], 3, told));
            c.texture(1, Tex::floats(Shape::Cube, [8, 8, 1], 2, told));
            c.texture(2, Tex::floats(Shape::Volume, [8, 8, 4], 2, told));
            c.samplers.extend((0..3).map(|n| ((n, 7), 1)));
            c
        }
        2 => {
            let head = "vs_2_0\ndcl_position v4\ndcl_texcoord0 v0\ndcl_texcoord1 v1\ndcl_texcoord2 v2\ndcl_texcoord3 v3\nmov oPos, v4\n";
            filled(case(&format!("vs20-{seed}"), &format!("{head}{}", body(r, false, 0x20, "oT0")), PASS_TEXEL))
        }
        _ => {
            let body = body(r, true, 0x20, "oC0");
            // There the inputs are t0 to t3.
            let text = (0..4).fold(body, |t, n| t.replace(&format!("v{n}"), &format!("t{n}")));
            filled(old(&format!("ps20-{seed}"), &format!("ps_2_0\ndcl t0\ndcl t1\ndcl t2\ndcl t3\n{text}")))
        }
    }
}

fn run(kind: usize, group: &str, device: &str, bound: Bound, recorded: u64) {
    let cases = |seeds: std::ops::Range<u64>| seeds.map(|s| (make(kind, s), bound)).collect::<Vec<_>>();
    hold(group, device, &cases(0..recorded));
    let number = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    if let (Some(_), Some(more)) = (judge(), number("SM3_RANDOM")) {
        for first in (number("SM3_FROM").unwrap_or(recorded)..more).step_by(200) {
            hold_now(&[device, "ref", "hal"], &cases(first..more.min(first + 200)));
        }
    }
}

#[test]
pub fn vertex_shaders_3() {
    run(0, "random-vs30", "ref", EXACT, 60);
}

#[test]
pub fn pixel_shaders_3() {
    run(1, "random-ps30", "warp", Bound(1e-4, 5e-3), 12);
}

#[test]
pub fn vertex_shaders_2() {
    run(2, "random-vs20", "ref", EXACT, 60);
}

#[test]
pub fn pixel_shaders_2() {
    run(3, "random-ps20", "ref", EXACT, 60);
}
