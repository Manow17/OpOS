//! Every instruction that calculates, in vertex and in pixel shaders, on
//! numbers that are chosen and numbers at random.

use crate::common::points::{pixel, vertex};
use crate::common::{Bound, EXACT, hold};

const NEAR: Bound = Bound(1e-5, 1e-6);
/// `expp` and `logp` promise ten bits; ours are whole, the reference's not.
const ROUGH: Bound = Bound(1e-4, 1e-4);
/// Direct3D asks for 0.002 of a sine; the GPU is this near.
const WAVE: Bound = Bound(0.0, 3e-5);

/// Name, instructions, how near, only in vertex shaders.
const BODIES: &[(&str, &str, Bound, bool)] = &[
    ("mov", "mov r0, v0", EXACT, false),
    ("add", "add r0, v0, v1", EXACT, false),
    ("mul", "mul r0, v0, v1", EXACT, false),
    ("mad", "mad r0, v0, v1, v2", NEAR, false),
    ("min", "min r0, v0, v1", EXACT, false),
    ("max", "max r0, v0, v1", EXACT, false),
    ("slt", "slt r0, v0, v1", EXACT, true),
    ("sge", "sge r0, v0, v1", EXACT, true),
    ("nop", "nop\nmov r0, v0\nnop", EXACT, false),
    ("frc", "frc r0, v0", EXACT, false),
    ("abs", "abs r0, v0", EXACT, false),
    ("sgn", "mov r1, v0\nmov r2, v0\nsgn r0, v0, r1, r2", EXACT, true),
    ("rcp", "rcp r0, v0.x", NEAR, false),
    ("rsq", "rsq r0, v0.y", NEAR, false),
    ("exp", "exp r0, v0.z", NEAR, false),
    ("expp", "expp r0, v0.z", ROUGH, true),
    ("log", "log r0, v0.w", NEAR, false),
    ("logp", "logp r0, v0.w", ROUGH, true),
    ("pow", "pow r0, v0.x, v1.y", NEAR, false),
    ("dp3", "dp3 r0, v0, v1", NEAR, false),
    ("dp4", "dp4 r0, v0, v1", NEAR, false),
    ("dp2add", "dp2add r0, v0, v1, v2.z", NEAR, false),
    ("lrp", "lrp r0, v0, v1, v2", NEAR, false),
    ("crs", "crs r0.xyz, v0, v1\nmov r0.w, v0.w", NEAR, false),
    ("nrm", "mov r0, v0\nnrm r0, v0", NEAR, false),
    ("sincos", "mov r0, v0\nfrc r1, v1\nadd r1, r1, r1\nsincos r0.xy, r1.x", WAVE, false),
    ("lit", "lit r0, v0", NEAR, true),
    ("dst", "dst r0, v0, v1", EXACT, true),
    ("cmp", "cmp r0, v0, v1, v2", EXACT, false),
    ("m4x4", "mov r1, v1\nmov r2, v2\nmov r3, v3\nmov r4, v0.wzyx\nm4x4 r0, v0, r1", NEAR, false),
    ("m4x3", "mov r1, v1\nmov r2, v2\nmov r3, v3\nmov r0, v0\nm4x3 r0.xyz, v0, r1", NEAR, false),
    ("m3x4", "mov r1, v1\nmov r2, v2\nmov r3, v3\nmov r4, v0.wzyx\nm3x4 r0, v0, r1", NEAR, false),
    ("m3x3", "mov r1, v1\nmov r2, v2\nmov r3, v3\nmov r0, v0\nm3x3 r0.xyz, v0, r1", NEAR, false),
    ("m3x2", "mov r1, v1\nmov r2, v2\nmov r0, v0\nm3x2 r0.xy, v0, r1", NEAR, false),
    ("saturate", "add_sat r0, v0, v1", EXACT, false),
    ("negative", "mov r0, -v0.wzyx", EXACT, false),
    ("absolute", "mov r0, -v0_abs", EXACT, false),
    ("setp", "mov r0, v1\nsetp_gt p0, v0, v1\n(p0) mov r0, v2\nsetp_le p0.xy, v2, v1\n(!p0.x) add r0.xz, r0, v3", EXACT, false),
    ("if", "mov r0, v0\nif_ne v0.x, v1.y\nadd r0, r0, v1\nif_lt v0.y, v1.x\nmov r0.x, v2.y\nelse\nmov r0.y, v2.x\nendif\nendif", EXACT, false),
];

// The PC's GPU: the reference's pixel shader has no infinities.
#[test]
pub fn pixels_calculate() {
    let mut cases: Vec<_> = BODIES.iter().filter(|b| !b.3).map(|b| (pixel(b.0, b.1), b.2)).collect();
    // A predicate's word without the bit that every other operand has.
    let mut bare = pixel("bare-predicate", "mov r0, v1\nsetp_gt p0, v0, v1\n(!p0) mov r0, v2");
    bare.pixel.iter_mut().flatten().filter(|w| **w == 0xbde4_1000).for_each(|w| *w &= !(1 << 31));
    cases.push((bare, EXACT));
    hold("pixel-arith", "hal", &cases);
}

#[test]
pub fn vertices_calculate() {
    // All but what is approximated is exact there.
    let near = ["rcp", "rsq", "exp", "log", "pow", "nrm", "lit", "expp", "logp"];
    let mut cases: Vec<_> = BODIES.iter().filter(|b| !["cmp", "dp2add"].contains(&b.0)).map(|b| (vertex(b.0, b.1), if near.contains(&b.0) { b.2 } else { EXACT })).collect();
    // A comparison that is none.
    let mut never = vertex("never", "mov r0, v0\nif_gt v0.x, v1.y\nmov r0, v2\nendif");
    never.vertex.iter_mut().flatten().filter(|w| **w == 0x0201_0029).for_each(|w| *w &= !0xff_0000);
    cases.push((never, EXACT));
    hold("vertex-arith", "ref", &cases);
}
