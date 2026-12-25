//! Shader models 1: what later ones do another way or not at all.

use crate::common::case::Case;
use crate::common::points::{PASS_TEXEL, case, old, tame};
use crate::common::{Bound, EXACT, hold};

const NEAR: Bound = Bound(1e-5, 1e-6);
const ROUGH: Bound = Bound(1e-4, 1e-4);

/// Of vertex shaders 1.1: v0 to v3 are the four vectors.
const VERTEX: &[(&str, &str, Bound)] = &[
    ("rcp", "rcp r0, v0.w", NEAR),
    ("rsq", "rsq r0, v0.w", NEAR),
    ("exp", "exp r0, v0.w", NEAR),
    ("log", "log r0, v0.w", NEAR),
    ("expp", "expp r0, v0.w", ROUGH),
    ("expp-x", "expp r0, v0.x", ROUGH),
    ("logp", "logp r0, v0.w", ROUGH),
    ("logp-y", "logp r0, v0.y", ROUGH),
    ("frc", "frc r0.xy, v0\nmov r0.zw, v0", EXACT),
    ("lit", "lit r0, v0", NEAR),
    ("dst", "mov r1, v1\ndst r0, v0, r1", EXACT),
    ("mad", "mov r1, v1\nmov r2, v2\nmad r0, v0, -r1.yxwz, r2", NEAR),
    ("min-max", "nop\nmov r1, v1\nmin r0, v0, r1\nmax r0.yw, v0, r1", EXACT),
    ("compare", "mov r1, v1\nslt r0, v0, r1\nsge r0.yw, v0.wzyx, r1", EXACT),
    ("dot", "mov r1, v1\ndp3 r0, v0, r1\ndp4 r0.zw, v0, r1", NEAR),
    ("defined", "add r0, v0, c20", EXACT),
    ("m4x4", "m4x4 r0, v0, c4", NEAR),
    ("m4x3", "mov r0, v0\nm4x3 r0.xyz, v0, c4", NEAR),
    ("m3x4", "m3x4 r0, v0, c4", NEAR),
    ("m3x3", "mov r0, v0\nm3x3 r0.xyz, v0, c4", NEAR),
    ("m3x2", "mov r0, v0\nm3x2 r0.xy, v0, c4", NEAR),
    ("address", "mul r1, v0, c0.x\nmov a0.x, r1.x\nmov r0, c[a0.x + 40]\nmov a0.x, r1.y\nadd r0, r0, c[a0.x + 40].wzyx", EXACT),
];

fn filled(c: Case) -> Case {
    let mut c = tame(c);
    for (n, v) in c.vertex_constants.floats[..96].iter_mut().enumerate() {
        *v = [n as f32, n as f32 + 0.25, -(n as f32), 1000.0 - n as f32];
    }
    c.vertex_constants.floats[0] = [0.02, 0.5, 1.0, 2.0];
    c.pixel_constants.floats[..4].copy_from_slice(&[[0.75, -0.5, 0.25, 1.0], [-0.3, 0.9, 0.5, 0.45], [3.0, -2.5, 1.5, 0.5], [0.1, 0.2, 0.3, 0.6]]);
    c
}

#[test]
pub fn vertices_calculate() {
    let head = "vs_1_1\ndcl_position v4\ndcl_texcoord0 v0\ndcl_texcoord1 v1\ndcl_texcoord2 v2\nmov oPos, v4\n";
    let make = |&(name, body, bound): &(&str, &str, Bound)| {
        let head = if name == "defined" { head.replace("vs_1_1", "vs_1_1\ndef c20, 0.5, -1.25, 3, 100") } else { head.into() };
        (filled(case(name, &format!("{head}{body}\nmov oT0, r0\n"), PASS_TEXEL)), bound)
    };
    hold("vertex-1", "ref", &VERTEX.iter().map(make).collect::<Vec<_>>());
}

/// The colours are held to 0 and 1, fog and size are one component.
#[test]
pub fn vertices_give() {
    let head = "vs_1_1\ndcl_position v4\ndcl_texcoord0 v0\ndcl_texcoord1 v1\nmov oPos, v4\n";
    let read = "ps_2_0\ndcl v0\ndcl v1\nmov r0, v0\nadd r0, r0, v1\nmov oC0, r0\n";
    let list = [
        ("colors", "mov oD0, v0\nmov oD1, v1\n", read),
        ("parts", "mov oT0.xy, v0\nmov oT0.zw, v1\n", PASS_TEXEL),
    ];
    hold("vertex-1-out", "ref", &list.map(|(name, body, pixel)| (filled(case(name, &format!("{head}{body}"), pixel)), EXACT)));
}

/// t0 to t3 are the vectors, v0 and v1 the last two held to 0 and 1.
const PIXEL: &[(&str, &str)] = &[
    ("add", "ps_1_1\ntexcoord t0\nadd r0, t0, v0"),
    ("sub", "ps_1_1\ntexcoord t0\nsub r0, t0, v0"),
    ("mul", "ps_1_1\ntexcoord t0\nmul r0, t0, v0"),
    ("mad", "ps_1_1\ntexcoord t0\nmad r0, t0, v0, v1"),
    ("lrp", "ps_1_1\ntexcoord t0\nlrp r0, t0, v0, v1"),
    ("dp3", "ps_1_1\ntexcoord t0\ndp3 r0, t0, v0"),
    ("dp4", "ps_1_2\ntexcoord t0\ndp4 r0, t0, v0"),
    ("cnd", "ps_1_1\ntexcoord t0\nmov r0, t0\ncnd r0, r0.a, v0, v1"),
    ("nop", "ps_1_1\ntexcoord t0\nnop\nmov r0, t0"),
    ("nop-14", "ps_1_4\ndef c5, 0.5, -0.25, 0.125, 1\ntexcrd r0.xyz, t0.xyz\nnop\nadd r0.xyz, r0, c5\nmov r0.w, c5.x"),
    ("sub-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nsub r0.xyz, r0, v0\nmov r0.w, v0.w"),
    ("lrp-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nlrp r0.xyz, v0, r0, v1\nmov r0.w, v0.w"),
    ("dp3-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\ndp3 r0, r0, v0"),
    ("dp4-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nphase\nmov r0.w, v1.w\ndp4 r0, r0, v0"),
    ("cnd-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\ncnd r0.xyz, r0, v0, v1\nmov r0.w, v0.w"),
    ("cmp", "ps_1_2\ntexcoord t0\ncmp r0, t0_bias, v0, v1"),
    ("cmp-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\ncmp r0.xyz, r0, v0, v1\nmov r0.w, v0.w"),
    ("bias", "ps_1_1\ntexcoord t0\nadd r0, t0_bias, c0"),
    ("bias-less", "ps_1_1\ntexcoord t0\nadd r0, -t0_bias, c0"),
    ("sign", "ps_1_1\ntexcoord t0\nadd r0, t0_bx2, c0"),
    ("sign-less", "ps_1_1\ntexcoord t0\nadd r0, -t0_bx2, c0"),
    ("rest", "ps_1_1\ntexcoord t0\nmul r0, 1-t0, v0"),
    ("less", "ps_1_1\ntexcoord t0\nadd r0, -t0, v0"),
    ("twice", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nadd r0.xyz, r0_x2, c0\nmov r0.w, c0.w"),
    ("twice-less", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nadd r0.xyz, -r0_x2, c0.x\nmov r0.w, c0.w"),
    ("times-2", "ps_1_1\ntexcoord t0\nmul_x2 r0, t0, c3"),
    ("times-4", "ps_1_1\ntexcoord t0\nmul_x4 r0, t0, c3"),
    ("times-8", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nmul_x8 r0.xyz, r0, c3\nmov r0.w, c0.w"),
    ("half", "ps_1_1\ntexcoord t0\nadd_d2 r0, t0, v0"),
    ("quarter", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nadd_d4 r0.xyz, r0, v0\nmov r0.w, c0.w"),
    ("eighth", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nadd_d8 r0.xyz, r0, v0\nmov r0.w, c0.w"),
    ("held", "ps_1_1\ntexcoord t0\nadd_x2_sat r1, t0, v0\nsub r0, r1, c3"),
    ("together", "ps_1_1\ntexcoord t0\nmov r0, t0\nmov r1, v0\nadd r0.xyz, r0, r1\n+ mul r0.w, r0, r1\ndp3 r1.xyz, r0, v1\n+ mov r0.w, r1.w\nadd r0, r0, r1"),
    ("alpha", "ps_1_1\ntexcoord t0\nmul r0, t0.a, v0\nadd r0, r0, v1.a"),
    ("blue", "ps_1_1\ntexcoord t0\nmov r0.xyz, t0\n+ mov r0.w, t0.b"),
    ("swizzled", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nadd r0.xyz, r0.g, v0.r\nmov r0.w, c0.w"),
    ("great-constants", "ps_1_1\nmov r0, c2\nadd_d2 r0, r0, c1"),
    ("defined", "ps_1_1\ndef c1, 0.3, -0.6, 0.2, 0.9\ntexcoord t0\nmad r0, t0, c1, c0"),
];

// The reference has 1 in w of `texcoord`, unlike the GPU.
#[test]
pub fn pixels_calculate() {
    hold("pixel-1", "hal", &PIXEL.iter().map(|(name, text)| (filled(old(name, text)), NEAR)).collect::<Vec<_>>());
}
