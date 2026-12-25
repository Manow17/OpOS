//! Loops, conditions, subroutines, predicates and addressed registers.

use crate::common::case::Case;
use crate::common::points::{pixel, vertex};
use crate::common::{Bound, EXACT, hold};

/// Constants that tell where they are.
fn filled(mut c: Case) -> Case {
    for (n, v) in c.vertex_constants.floats.iter_mut().enumerate() {
        *v = [n as f32, n as f32 + 0.25, -(n as f32), 1000.0 - n as f32];
    }
    for (n, v) in c.pixel_constants.floats.iter_mut().enumerate() {
        *v = [n as f32, n as f32 + 0.25, -(n as f32), 1000.0 - n as f32];
    }
    let ints = [[3, 0, 1, 0], [0, 0, 1, 0], [4, 10, -2, 0], [2, 1, 3, 0], [255, 0, 1, 0], [5, 2, 0, 0], [3, 2, -1, 0]];
    c.vertex_constants.ints[..7].copy_from_slice(&ints);
    c.pixel_constants.ints[..7].copy_from_slice(&ints);
    c.vertex_constants.bools = 0b1010;
    c.pixel_constants.bools = 0b1010;
    c
}

/// Of both stages.
const BOTH: &[(&str, &str)] = &[
    ("rep", "mov r0, v0\nrep i0\nadd r0, r0, v1\nendrep"),
    ("rep-none", "mov r0, v0\nrep i1\nadd r0, r0, v1\nendrep"),
    ("rep-most", "mov r0, v0\nmov r1, c1.x\nrep i4\nadd r0, r0, r1\nendrep"),
    ("rep-def", "defi i7, 5, 0, 0, 0\nmov r0, v0\nrep i7\nadd r0, r0, v1\nendrep"),
    ("rep-in-rep", "mov r0, v0\nmov r1, c1.x\nrep i0\nrep i3\nadd r0, r0, r1\nendrep\nadd r0.x, r0.x, r1\nendrep"),
    ("break", "mov r0, v0\nmov r1, c1.x\nrep i4\nadd r0, r0, r1\nif_gt r0.x, v1.x\nbreak\nendif\nadd r0.y, r0.y, r1\nendrep"),
    ("break-if", "mov r0, v0\nmov r1, c1.x\nrep i4\nadd r0, r0, r1\nbreak_ge r0.y, v1.x\nadd r0.x, r0.x, r1\nendrep"),
    ("break-predicate", "mov r0, v0\nmov r1, c1.x\nrep i4\nadd r0, r0, r1\nsetp_ge p0, r0, v1\nbreakp p0.z\nadd r0.x, r0.x, r1\nendrep"),
    ("if-bool", "mov r0, v0\nif b1\nmov r0.x, v1.x\nif b2\nmov r0.y, v1.y\nelse\nmov r0.z, v1.z\nendif\nendif\nif !b3\nmov r0.w, v2.w\nendif"),
    ("if-def", "defb b1, false\nmov r0, v0\nif b1\nmov r0, v1\nelse\nmov r0, v2\nendif"),
    ("if-predicate", "mov r0, v0\nsetp_lt p0, v0, v1\nif p0.y\nmov r0, v1\nelse\nif !p0.z\nmov r0, v2\nendif\nendif"),
    ("compare", "mov r0, c0\nif_gt v0.x, v1.x\nadd r0.x, r0.x, c1.x\nendif\nif_eq v0.y, v0.z\nadd r0.y, r0.y, c1.x\nendif\nif_ge v0.y, v1.y\nadd r0.z, r0.z, c1.x\nendif\nif_lt v0.z, v1.z\nadd r0.w, r0.w, c1.x\nendif\nif_ne v0.w, v1.w\nadd r0.x, r0.x, c2.x\nendif\nif_le v0.w, v1.w\nadd r0.y, r0.y, c2.x\nendif"),
    ("call", "mov r0, v0\ncall l1\ncall l0\nmov OUT, r0\nret\nlabel l0\ncall l1\nmul r0, r0, c2.x\nret\nlabel l1\nadd r0, r0, v1\nret"),
    ("call-if", "mov r0, v0\ncallnz l0, b1\ncallnz l0, b2\ncallnz l1, !b2\nsetp_gt p0, v0, v1\ncallnz l1, p0.x\nmov OUT, r0\nret\nlabel l0\nadd r0, r0, v1\nret\nlabel l1\nmul r0, r0, c2.x\nret"),
    ("predicated", "mov r0, v0\nsetp_ne p0, v0, v1\n(p0) add r0, r0, v2\n(!p0) mul r0.xy, v0, v3\n(p0.w) mov_sat r0.z, v1"),
];

/// Of vertex shaders alone.
const VERTEX: &[(&str, &str)] = &[
    ("loop", "mov r0, v0\nloop aL, i0\nadd r0, r0, c[aL + 4]\nendloop"),
    ("loop-down", "mov r0, v0\nloop aL, i2\nmul r0, r0, c2.x\nadd r0, r0, c[aL + 1]\nendloop"),
    ("loop-still", "mov r0, v0\nloop aL, i5\nadd r0, r0, c[aL]\nendloop"),
    ("loop-in-loop", "mov r0, v0\nloop aL, i0\nadd r0, r0, c[aL]\nloop aL, i3\nadd r0.xy, r0, c[aL]\nendloop\nadd r0.z, r0, c[aL]\nendloop"),
    ("loop-around-call", "mov r0, v0\nloop aL, i0\ncall l0\nendloop\nmov OUT, r0\nret\nlabel l0\nadd r0, r0, c[aL + 3]\nret"),
    ("address", "def c60, 0.1, 0.1, 0.1, 0.1\ndef c61, -30, -30, -30, -30\nadd r1, v0, c60\nmax r1, r1, c61\nmin r1, r1, -c61\nmova a0, r1\nmov r0.x, c[a0.x + 40].x\nmov r0.y, c[a0.y + 40].y\nmov r0.z, c[a0.z + 40].z\nmov r0.w, c[a0.w + 40].w"),
    ("address-near", "def c60, 0.13, 0.13, 0.13, 0.13\ndef c61, -30, -30, -30, -30\nmul r1, v0, c60\nmax r1, r1, c61\nmin r1, r1, -c61\nmova a0, r1\nmov r0.x, c[a0.x + 40].x\nmov r0.y, c[a0.y + 40].y\nmov r0.z, c[a0.z + 40].z\nmov r0.w, c[a0.w + 40].w"),
    ("address-def", "def c41, 5, 6, 7, 8\ndef c60, 0.1, 0.1, 0.1, 0.1\ndef c61, -30, -30, -30, -30\nadd r1, v0, c60\nmax r1, r1, c61\nmin r1, r1, -c61\nmova a0, r1\nmov r0, c[a0.x + 40]\nadd r0, r0, c41"),
    ("input-address", "mov r0, v0\nloop aL, i0\nadd r0, r0, v[aL]\nendloop"),
];

/// Of pixel shaders alone.
const PIXEL: &[(&str, &str)] = &[
    ("loop", "mov r0, v0\nloop aL, i0\nmul r0, r0, c2.x\nadd r0, r0, v[aL]\nendloop"),
    ("loop-down", "mov r0, v0\nloop aL, i6\nadd r0, r0, v[aL + 1].yxwz\nendloop"),
];

fn cases(list: &[(&str, &str)], pixels: bool) -> Vec<(Case, Bound)> {
    let make = |(name, body): &(&str, &str)| {
        let out = if pixels { "oC0" } else { "o1" };
        let body = body.replace("OUT", out);
        (filled(if pixels { pixel(name, &body) } else { vertex(name, &body) }), EXACT)
    };
    list.iter().map(make).collect()
}

/// What Direct3D leaves open, as the PC's GPU and WARP have it: halfway goes
/// to the even number, and outside of the constants and of
/// the inputs is 0.
const OPEN: &[(&str, &str)] = &[
    ("round", "def c60, 3.5, -3.5, 4, 0\nmin r1, v0, c60.x\nmax r1, r1, c60.y\nmova a0, r1\nmov r0.x, c[a0.x + 40].x\nmov r0.y, c[a0.y + 40].y\nmov r0.z, c[a0.z + 40].z\nmov r0.w, c[a0.w + 40].w"),
    ("outside-far", "def c60, -300, 600, 0, 0\nmul r1, v0, c60.y\nadd r1, r1, c60.x\nmova a0, r1\nmov r0.x, c[a0.x + 300].x\nmov r0.y, c[a0.y + 400].y\nmov r0.z, c[a0.z + 511].z\nmov r0.w, c[a0.w + 2000].w"),
    ("outside", "def c60, -300, 600, 0, 0\nmul r1, v0, c60.y\nadd r1, r1, c60.x\nmova a0, r1\nmov r0.x, c[a0.x].x\nmov r0.y, c[a0.y].y\nmov r0.z, c[a0.z].z\nmov r0.w, c[a0.w].w"),
];

#[test]
pub fn open_questions() {
    hold("open", "warp", &cases(OPEN, false));
    hold("open-pixels", "warp", &cases(&[("inputs-outside", "mov r0, v0\nloop aL, i0\nadd r0, r0, v[aL + 200]\nendloop")], true));
}

#[test]
pub fn vertices_flow() {
    let mut list = cases(BOTH, false);
    list.extend(cases(VERTEX, false));
    hold("vertex-flow", "ref", &list);
}

#[test]
pub fn pixels_flow() {
    let mut list = cases(BOTH, true);
    list.extend(cases(PIXEL, true));
    hold("pixel-flow", "ref", &list);
}
