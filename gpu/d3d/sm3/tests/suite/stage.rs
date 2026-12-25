//! What lies between and around the two shaders: how they are joined, and
//! what the device does that Direct3D 10 and later leave to shaders.

use crate::common::case::{Case, POINTS, STRIP, element};
use crate::common::write::assemble;
use crate::common::{Bound, EXACT, hold};
use opos_sm3::Usage;
use opos_sm3::device::rs;

const NEAR: Bound = Bound(2e-6, 1e-6);

/// A square over the picture, its corners at the depths `z` and with the
/// w's `w`; two vectors that differ in every corner come with it.
pub fn square(name: &str, z: [f32; 4], w: [f32; 4], vertex: &str, pixel: &str) -> Case {
    let mut c = Case::new(name, [16, 8]);
    c.vertex = Some(assemble(vertex));
    c.pixel = Some(assemble(pixel));
    c.elements = vec![element(0, 0, 3, Usage::Position, 0), element(0, 16, 3, Usage::TexCoord, 0), element(0, 32, 3, Usage::Color, 0)];
    let mut words = Vec::new();
    for n in 0..4 {
        let (x, y) = ([-1.0, 1.0][n % 2], [1.0, -1.0][n / 2]);
        let w = w[n];
        let one = [x * w, y * w, z[n] * w, w, x * 0.8 + 0.1, y * 0.7 - 0.2, 0.3 * (x + y), 0.6 - 0.35 * x, 0.5 + 0.4 * x, 0.5 - 0.3 * y, 0.25 * n as f32, 0.9 - 0.2 * n as f32];
        words.extend(one.map(f32::to_bits));
    }
    c.streams = vec![(48, words)];
    c.draws = vec![(STRIP, 2)];
    c
}

pub const FLAT: [f32; 4] = [0.5; 4];
const ONE: [f32; 4] = [1.0; 4];
const DEEP: [f32; 4] = [0.1, 0.8, 0.3, 0.95];
pub const FAR: [f32; 4] = [1.0, 2.5, 1.5, 4.0];

const V2: &str = "vs_2_0\ndcl_position v0\ndcl_texcoord0 v1\ndcl_color0 v2\nmov oPos, v0\nmov oT0, v1\nmov oT1, v2\nmov oD0, v2\nmov oD1, v1\nmov oFog, v1.w\n";
const V3: &str = "vs_3_0\ndcl_position v0\ndcl_texcoord0 v1\ndcl_color0 v2\ndcl_position o0\ndcl_texcoord0 o1\ndcl_color0 o2\nmov o0, v0\nmov o1, v1\nmov o2, v2\n";
const P2: &str = "ps_2_0\ndcl v0\nmov oC0, v0\n";
const P3: &str = "ps_3_0\ndcl_color0 v0\nmov oC0, v0\n";

/// Fog of every kind, before a pixel shader 2.0; 3.0 does its own.
#[test]
pub fn fog() {
    let mut list = Vec::new();
    for (name, table, w) in [("vertex", 0, FAR), ("exp-w", 1, FAR), ("exp2-w", 2, FAR), ("linear-w", 3, FAR), ("exp-z", 1, ONE), ("exp2-z", 2, ONE), ("linear-z", 3, ONE)] {
        for (vertex, pixel, three) in [(V2, P2, false), (V3, P3, true)] {
            let mut c = square(&format!("{name}{}", if three { "-3" } else { "" }), DEEP, w, vertex, pixel);
            c.device.render[rs::FOGENABLE] = 1;
            c.device.render[rs::FOGTABLEMODE] = table;
            c.device.render[rs::FOGCOLOR] = 0x80ff_4020;
            c.real(rs::FOGSTART, if w == ONE { 0.2 } else { 1.25 });
            c.real(rs::FOGEND, if w == ONE { 0.9 } else { 3.5 });
            c.real(rs::FOGDENSITY, 0.6);
            if w != ONE {
                // A projection with perspective: fog goes by w.
                c.device.projection = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0], [0.0, 0.0, -1.0, 0.0]];
            }
            list.push((c, NEAR));
        }
    }
    hold("fog", "ref", &list);
}

#[test]
pub fn alpha_test() {
    let mut list = Vec::new();
    for how in 1..9 {
        for (vertex, pixel) in [(V2, P2), (V3, P3)] {
            let mut c = square(&format!("{}-{how}", &pixel[..6]), FLAT, ONE, vertex, pixel);
            c.device.render[rs::ALPHATESTENABLE] = 1;
            c.device.render[rs::ALPHAFUNC] = how;
            c.device.render[rs::ALPHAREF] = 0x73;
            // Some pixels are as the reference value.
            let words = &mut c.streams[0].1;
            for n in 0..4 {
                words[12 * n + 11] = if n % 2 == 0 { 0x73 as f32 / 255.0 } else { [0.21f32, 0.8][n / 2] }.to_bits();
            }
            list.push((c, NEAR));
        }
    }
    hold("alpha", "ref", &list);
}

#[test]
pub fn planes_clip() {
    let mut list = Vec::new();
    for (name, on, vertex, pixel) in [("one", 1, V2, P2), ("two", 0b11, V3, P3), ("six", 0b11_1111, V2, P2), ("some", 0b10_0100, V3, P3)] {
        let mut c = square(name, DEEP, FAR, vertex, pixel);
        c.device.render[rs::CLIPPLANEENABLE] = on;
        c.device.planes = [[1.0, 0.31, 0.0, 0.43], [-0.2, 1.0, 0.0, 0.71], [0.3, -1.0, 0.1, 0.83], [-1.0, -0.2, 0.0, 0.77], [0.0, 0.1, -1.0, 0.87], [0.7, 0.7, 0.0, 0.91]];
        // The reference works out what comes with a clipped corner in few bits.
        list.push((c, Bound(1e-2, 2e-3)));
    }
    hold("planes", "ref", &list);
}

/// Points of several sizes, with and without coordinates of their own.
#[test]
pub fn points_have_sizes() {
    let sized2 = "vs_2_0\ndcl_position v0\ndcl_texcoord0 v1\nmov oPos, v0\nmov oT0, v1\nmov oD0, v1\nmov oPts, v1.x\n";
    let plain2 = "vs_2_0\ndcl_position v0\ndcl_texcoord0 v1\nmov oPos, v0\nmov oT0, v1\nmov oD0, v1\n";
    let sized3 = "vs_3_0\ndcl_position v0\ndcl_texcoord0 v1\ndcl_position o0\ndcl_texcoord0 o1\ndcl_color0 o2\ndcl_psize o3\nmov o0, v0\nmov o1, v1\nmov o2, v1\nmov o3, v1.x\n";
    let read2 = "ps_2_0\ndcl t0\ndcl v0\nmov r0, t0\nmov r0.w, v0.y\nmov oC0, r0\n";
    let read3 = "ps_3_0\ndcl_texcoord0 v0\ndcl_color0 v1\nmov r0, v0\nmov r0.w, v1.y\nmov oC0, r0\n";
    let mut list = Vec::new();
    for (name, vertex, pixel, sprites) in [
        ("sized-2", sized2, read2, 0),
        ("sized-3", sized3, read3, 0),
        ("plain", plain2, read2, 0),
        ("sprites-2", sized2, read2, 1),
        ("sprites-3", sized3, read3, 1),
        ("sprites-plain", plain2, read2, 1),
        ("sprites-rest", plain2, "ps_2_0\ndcl t0\nmov r1, t0\nmov r0, r1.wzyx\nmov oC0, r0\n", 1),
    ] {
        let mut c = Case::new(name, [32, 16]);
        c.vertex = Some(assemble(vertex));
        c.pixel = Some(assemble(pixel));
        c.elements = vec![element(0, 0, 3, Usage::Position, 0), element(0, 16, 3, Usage::TexCoord, 0)];
        let point = |x: f32, y: f32, w: f32, size: f32| [x * w, y * w, 0.5 * w, w, size, 0.25, 0.5, 0.75];
        c.streams = vec![(32, [point(-0.71, 0.4, 1.0, 6.0), point(0.2, -0.13, 2.0, 9.3), point(0.77, 0.6, 1.0, 1.0), point(-0.4, -0.7, 0.5, 40.0)].as_flattened().iter().map(|f| f.to_bits()).collect())];
        c.draws = vec![(POINTS, 4)];
        c.device.render[rs::POINTSPRITEENABLE] = sprites;
        c.real(rs::POINTSIZE, 5.0);
        c.real(rs::POINTSIZE_MIN, 2.0);
        c.real(rs::POINTSIZE_MAX, 12.0);
        // The reference puts corners on sixteenths of a pixel.
        list.push((c, if sprites == 0 { NEAR } else { Bound(0.0, 0.0625 / 4.0) }));
    }
    hold("points", "ref", &list);
}

/// vPos and vFace, slopes, and `texkill` that asks for depth.
#[test]
pub fn pixels_know_their_place() {
    let body = |name: &str, text: &str| square(name, DEEP, FAR, V3, text);
    let mut list = vec![
        (body("place", "ps_3_0\ndcl vPos.xy\nmov r0, vPos.xyxy\nmov oC0, r0\n"), EXACT),
        (body("face", "ps_3_0\ndcl vFace\ndef c0, 3, -4, 0, 1\ncmp r0, vFace, c0.x, c0.y\nmov oC0, r0\n"), EXACT),
        (body("face-if", "ps_3_0\ndcl_color0 v0\ndcl vFace\ndef c0, 0, 1, 2, 3\nmov r0, c0\nif_gt vFace, c0.x\nmov r0, v0\nendif\nmov oC0, r0\n"), NEAR),
        (body("slopes", "ps_3_0\ndcl_texcoord0 v0\ndsx r0, v0\ndsy r1, v0\nmov r0.zw, r1.xyxy\nmov oC0, r0\n"), Bound(1e-3, 1e-5)),
    ];
    for cull in [2, 3] {
        let mut c = body(&format!("face-{cull}"), "ps_3_0\ndcl vFace\ndef c0, 3, -4, 0, 1\ncmp r0, vFace, c0.x, c0.y\nmov oC0, r0\n");
        // Its two halves turn opposite ways.
        let words = c.streams[0].1.clone();
        c.streams[0].1 = [0, 1, 2, 1, 2, 3].iter().flat_map(|n| words[12 * n..12 * n + 12].to_vec()).collect();
        c.draws = vec![(4, 2)];
        c.other.insert(22, cull);
        list.push((c, EXACT));
    }
    hold("place", "ref", &list);
}

/// Two squares one after the other, and the depths their pixels work out say
/// where which is seen.
#[test]
pub fn depths_are_written() {
    let old = "vs_1_1\ndcl_position v0\ndcl_texcoord0 v1\ndcl_color0 v2\nmov oPos, v0\nmov oT0, v1\nmov oT1, v2\nmov oT2, v2.wzyx\nmov oD0, v2\n";
    let list = [
        ("written", V3, "ps_3_0\ndcl_color0 v0\ndcl_texcoord0 v1\nmov oC0, v0\nmov oDepth, v1.x\n"),
        ("written-2", V2, "ps_2_0\ndcl v0\ndcl t0\nmov r1, t0\nmov oC0, v0\nmov oDepth, r1.w\n"),
        ("their-own", V3, P3),
        ("texdepth", old, "ps_1_4\ntexcrd r5.xyz, t0.xyz\nphase\ntexdepth r5\nmov r0, v0\n"),
        ("texm3x2depth", old, "ps_1_3\ntexcoord t0\ntexm3x2pad t1, t0\ntexm3x2depth t2, t0\nmov r0, v0\n"),
    ];
    let make = |(name, vertex, pixel)| {
        let mut c = square(name, DEEP, ONE, vertex, pixel);
        let mut first = c.streams[0].1.clone();
        // No pixel divides 0 by 0.
        first.chunks_mut(12).for_each(|v| v[4] = (f32::from_bits(v[4]) + 0.017).to_bits());
        // The second one's vectors lie the other way round.
        let corners = [0, 1, 2, 2, 1, 3];
        let second = corners.iter().flat_map(|n| [&first[12 * n..12 * n + 4], &first[12 * (3 - n) + 4..12 * (3 - n) + 12]].concat());
        c.streams[0].1 = corners.iter().flat_map(|n| first[12 * n..12 * n + 12].to_vec()).chain(second).collect();
        for v in c.streams[0].1.chunks_mut(12).skip(6) {
            v[2] = (1.0 - f32::from_bits(v[2])).to_bits();
            // Nowhere as deep as the first, nor next to 0.
            v[4..8].iter_mut().zip([0.93, 1.07, 0.96, 1.04]).for_each(|(v, by)| *v = (f32::from_bits(*v) * by + 0.031).to_bits());
        }
        c.draws = vec![(4, 4)];
        c.depth = true;
        c.other.extend([(7, 1), (22, 1)]);
        (c, NEAR)
    };
    hold("depths", "hal", &list.map(make));
}

/// The outputs' register is worked out.
#[test]
pub fn outputs_are_addressed() {
    let vertex = "vs_3_0\ndcl_position v0\ndcl_texcoord0 v1\ndcl_color0 v2\ndcl_position o0\ndcl_texcoord0 o1\ndcl_texcoord1 o2\ndcl_texcoord2 o3\nmov o0, v0\nmov r0, v1\nmov r1, v2\nloop aL, i0\nmov o[aL + 1], r0\nmul r0, r0, r1\nendloop\n";
    let pixel = "ps_3_0\ndcl_texcoord0 v0\ndcl_texcoord1 v1\ndcl_texcoord2 v2\nmov r0, v0\nmul r0, r0, v1\nadd r0, r0, v2\nmov oC0, r0\n";
    let make = |(name, ints)| {
        let mut c = square(name, FLAT, ONE, vertex, pixel);
        c.vertex_constants.ints[0] = ints;
        (c, NEAR)
    };
    hold("addressed", "ref", &[("up", [3, 0, 1, 0]), ("down", [3, 2, -1, 0])].map(make));
}

/// Colours are the first corner's where shading is flat.
#[test]
pub fn flat_shading() {
    let mut list = Vec::new();
    for (name, vertex, pixel) in [("two", V2, "ps_2_0\ndcl v0\ndcl v1\ndcl t0\nmov r0, v0\nadd r0, r0, v1\nadd r0, r0, t0\nmov oC0, r0\n"), ("three", V3, "ps_3_0\ndcl_color0 v0\ndcl_texcoord0 v1\nmov r0, v0\nadd oC0, r0, v1\n")] {
        let mut c = square(name, FLAT, FAR, vertex, pixel);
        c.device.render[rs::SHADEMODE] = 1;
        list.push((c, NEAR));
    }
    hold("flat", "ref", &list);
}

/// What the vertex shader does not give, and registers that are shared. The
/// PC's GPU says what is missing; the reference has 0 for all.
#[test]
pub fn stages_are_joined() {
    let packed = "vs_3_0\ndcl_position v0\ndcl_texcoord0 v1\ndcl_color0 v2\ndcl_position o0\ndcl_texcoord0 o5.xy\ndcl_texcoord4 o7\ndcl_normal o2.xyz\nmov o0, v0\nmov o5.xy, v1\nmov o7, v2\nmov o2.xyz, v2.wzyx\n";
    let bare = "vs_2_0\ndcl_position v0\nmov oPos, v0\n";
    let list = [
        ("moved", packed, "ps_3_0\ndcl_texcoord4 v0\ndcl_normal v3.xyz\ndcl_texcoord0 v9.xy\nmov r0, v0\nadd r0.xyz, r0, v3\nadd r0.xy, r0, v9\nmov oC0, r0\n"),
        ("short", packed, "ps_3_0\ndcl_texcoord0 v2\nmov oC0, v2\n"),
        ("no-color", bare, "ps_2_0\ndcl v0\nmov oC0, v0\n"),
        ("no-second", bare, "ps_2_0\ndcl v1\nmov oC0, v1\n"),
        ("no-coordinate", bare, "ps_2_0\ndcl t3\nmov oC0, t3\n"),
        ("half-color", "vs_2_0\ndcl_position v0\ndcl_color0 v1\nmov oPos, v0\nmov oD0.xy, v1\n", P2),
    ];
    hold("joined", "hal", &list.map(|(name, v, p)| (square(name, FLAT, ONE, v, p), NEAR)));
}

/// The vertex shader's constants of whole numbers and every element type.
#[test]
pub fn elements_arrive() {
    let mut list = Vec::new();
    let data = [0x3f40_0000u32, 0xbe80_0000, 0x4120_0000, 0x3f80_0000, 0x80ff_017f, 0x7fff_8001, 0x3555_c000, 0x2bff_e07f];
    for kind in 0..17u8 {
        let at = match kind {
            0..=3 => 16,
            4 | 5 | 8 | 13 | 14 => 32,
            _ => 36,
        };
        let mut c = square(&format!("type-{kind}"), FLAT, ONE, "vs_2_0\ndcl_position v0\ndcl_texcoord0 v1\nmov oPos, v0\nmov oT0, v1\n", "ps_2_0\ndcl t0\nmov r0, t0\nmov oC0, r0\n");
        c.elements = vec![element(0, 0, 3, Usage::Position, 0), element(0, at, kind, Usage::TexCoord, 0)];
        for v in c.streams[0].1.chunks_mut(12) {
            v[4..].copy_from_slice(&data);
        }
        list.push((c, Bound(1e-6, 1e-7)));
    }
    let mut c = square("missing", FLAT, ONE, "vs_2_0\ndcl_position v0\ndcl_texcoord3 v1\nmov oPos, v0\nmov oT0, v1\n", "ps_2_0\ndcl t0\nmov r0, t0\nmov oC0, r0\n");
    c.elements.truncate(2);
    list.push((c, EXACT));
    hold("elements", "warp", &list);
}
