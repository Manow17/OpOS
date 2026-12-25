//! What reads textures: every instruction, every kind of texture, projected,
//! with a level chosen or worked out, and with pixel shader 1's own ways.

use crate::common::case::{Case, STRIP, Tex, element};
use crate::common::points::{old, pixel, tame, vertex};
use crate::common::write::assemble;
use crate::common::{Bound, EXACT, hold};
use opos_sm3::device::tss;
use opos_sm3::{Shape, Usage};

/// Every texel tells its face or slice, its level and its place.
fn told([x, y, z, mip]: [u32; 4]) -> [f32; 4] {
    [x as f32 + 0.5, y as f32 - 3.0, z as f32 * 0.25, mip as f32 + 1.0]
}

fn textured(c: Case) -> Case {
    let mut c = tame(c);
    c.texture(0, Tex::floats(Shape::Flat, [16, 8, 1], 4, told));
    c.texture(1, Tex::floats(Shape::Cube, [8, 8, 1], 3, told));
    c.texture(2, Tex::floats(Shape::Volume, [8, 8, 4], 3, told));
    c.texture(3, Tex::floats(Shape::Flat, [4, 4, 1], 1, |[x, y, ..]| [x as f32 / 4.0 - 0.375, 0.5 - y as f32 / 3.0, y as f32 / 4.0, x as f32 / 3.0]));
    // Mip levels are taken, the nearest of each.
    for n in 0..4 {
        c.samplers.insert((n, 7), 1);
    }
    c
}

/// Of pixel shaders 3.0.
const THREE: &[(&str, &str)] = &[
    ("flat", "dcl_2d s0\ntexld r0, v0, s0"),
    ("cube", "dcl_cube s1\ntexld r0, v0, s1"),
    ("volume", "dcl_volume s2\ntexld r0, v0, s2"),
    ("swizzled", "dcl_2d s0\ntexld r0, v0.wzyx, s0.yxwz"),
    ("divided", "dcl_2d s0\nmov r1, v0\nadd r1.w, v0_abs, c0.x\ntexldp r0, r1, s0"),
    ("divided-volume", "dcl_volume s2\nmov r1, v0\nadd r1.w, v0_abs, c0.x\ntexldp r0, r1, s2"),
    ("divided-cube", "dcl_cube s1\nmov r1, v0\nadd r1.w, v0_abs, c0.x\ntexldp r0, r1, s1"),
    ("biased", "dcl_2d s0\nmov r1, v0\nmul r1.w, v1, c0.z\ntexldb r0, r1, s0"),
    ("exact", "dcl_2d s0\nmov r1, v0\nmul r1.w, v1, c0.y\ntexldl r0, r1, s0"),
    ("exact-cube", "dcl_cube s1\nmov r1, v0\nmul r1.w, v1, c0.y\ntexldl r0, r1, s1"),
    ("exact-volume", "dcl_volume s2\nmov r1, v0\nmul r1.w, v1, c0.y\ntexldl r0, r1, s2"),
    ("slopes", "dcl_2d s0\nmul r1, v1, c0.z\nmul r2, v2, c0.z\ntexldd r0, v0, s0, r1, r2"),
    ("slopes-volume", "dcl_volume s2\nmul r1, v1, c0.z\nmul r2, v2, c0.z\ntexldd r0, v0, s2, r1, r2"),
    ("predicated", "dcl_2d s0\nmov r0, v1\nmov r1, v0\nmul r1.w, v1, c0.y\nsetp_gt p0, v0, v1\n(p0) texldl r0, r1, s0"),
];

#[test]
pub fn pixels_read() {
    let make = |(name, body): &(&str, &str)| {
        let mut c = textured(pixel(name, body));
        c.pixel_constants.floats[0] = [1.5, 0.3417, 0.057, 0.0];
        (c, EXACT)
    };
    let mut list: Vec<_> = THREE.iter().map(make).collect();
    // With bits set that say nothing.
    let mut c = make(&("divided-more", "dcl_2d s0\nmov r1, v0\nadd r1.w, v0_abs, c0.x\ntexldp r0, r1, s0"));
    c.0.pixel.iter_mut().flatten().filter(|w| **w == 0x0301_0042).for_each(|w| *w |= 0x82_0000);
    list.push(c);
    hold("texture", "ref", &list);
}

/// The vertex shader's own samplers, behind number 256.
#[test]
pub fn vertices_read() {
    let mut list = Vec::new();
    for (name, kind, tex) in [
        ("flat", "2d", Tex::floats(Shape::Flat, [16, 8, 1], 4, told)),
        ("cube", "cube", Tex::floats(Shape::Cube, [8, 8, 1], 3, told)),
        ("volume", "volume", Tex::floats(Shape::Volume, [8, 8, 4], 3, told)),
    ] {
        let c = vertex(name, &format!("dcl_{kind} s2\nmov r1, v0\nmul r1.w, v1, c0.y\ntexldl r0, r1, s2"));
        let mut c = tame(c);
        c.vertex_constants.floats[0] = [1.5, 0.3417, 0.057, 0.0];
        c.textures.insert(259, tex);
        c.samplers.insert((259, 7), 1);
        list.push((c, EXACT));
    }
    hold("vertex-texture", "ref", &list);
}

/// Pixel shaders 1 and 2, whole.
const OLD: &[(&str, &str)] = &[
    ("tex", "ps_1_1\ntex t0\nmov r0, t0"),
    ("tex-cube", "ps_1_1\ntex t1\nmov r0, t1"),
    ("tex-volume", "ps_1_1\ntex t2\nmov r0, t2"),
    ("texcoord", "ps_1_1\ntexcoord t0\nmov r0, t0"),
    ("texkill", "ps_1_1\ntexkill t0\ntexcoord t1\nmov r0, t1"),
    ("texbem", "ps_1_1\ntex t0\ntexbem t3, t0\nmov r0, t3"),
    ("texbeml", "ps_1_1\ntex t0\ntexbeml t3, t0\nmov r0, t3"),
    ("texreg2ar", "ps_1_1\ntex t0\ntexreg2ar t3, t0\nmov r0, t3"),
    ("texreg2gb", "ps_1_1\ntex t0\ntexreg2gb t3, t0\nmov r0, t3"),
    ("texreg2rgb", "ps_1_2\ntexcoord t0\ntexreg2rgb t2, t0\nmov r0, t2"),
    ("texm3x2tex", "ps_1_1\ntexcoord t0\ntexm3x2pad t2, t0\ntexm3x2tex t3, t0\nmov r0, t3"),
    ("texm3x2tex-signed", "ps_1_1\ntexcoord t0\ntexm3x2pad t2, t0_bx2\ntexm3x2tex t3, t0_bx2\nmov r0, t3"),
    ("texm3x3", "ps_1_2\ntexcoord t0\ntexm3x3pad t1, t0\ntexm3x3pad t2, t0\ntexm3x3 t3, t0\nmov r0, t3"),
    ("texm3x3tex", "ps_1_1\ntex t0\ntexm3x3pad t1, t0\ntexm3x3pad t2, t0\ntexm3x3tex t3, t0\nmov r0, t3"),
    ("texm3x3spec", "ps_1_1\ntex t0\ntexm3x3pad t1, t0\ntexm3x3pad t2, t0\ntexm3x3spec t3, t0, c0\nmov r0, t3"),
    ("texm3x3vspec", "ps_1_1\ntex t0\ntexm3x3pad t1, t0\ntexm3x3pad t2, t0\ntexm3x3vspec t3, t0\nmov r0, t3"),
    ("texdp3", "ps_1_2\ntexcoord t0\ntexdp3 t3, t0\nmov r0, t3"),
    ("texdp3tex", "ps_1_2\ntexcoord t0\ntexdp3tex t3, t0\nmov r0, t3"),
    ("texld-14", "ps_1_4\ntexld r0, t0"),
    ("texld-14-dz", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nphase\ntexld r0, r0_dz.xyz"),
    ("texld-14-dw", "ps_1_4\ntexld r0, t0_dw.xyw"),
    ("texcrd-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nmov r0.w, c0.w"),
    ("texcrd-14-dw", "ps_1_4\ntexcrd r0.xy, t0_dw.xyw\nmov r0.zw, c0.w"),
    ("phase", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nmad r0.xyz, r0, c0.x, c0.y\nphase\ntexld r3, r0\nmov r0, r3"),
    ("bem", "ps_1_4\ntexcrd r0.xyz, t0.xyz\ntexcrd r1.xyz, t1.xyz\nbem r2.xy, r0, r1\nmov r0.xy, r2\nmov r0.zw, c0.x"),
    ("texkill-14", "ps_1_4\ntexcrd r0.xyz, t0.xyz\nmov r1.xyz, c0\nphase\ntexkill r0\nmov r0.xyz, r1\nmov r0.w, c0.w"),
    ("ps20", "ps_2_0\ndcl t0\ndcl_2d s0\ntexld r0, t0, s0\nmov oC0, r0"),
    ("ps20-projected", "ps_2_0\ndcl t0\ndcl_2d s0\nabs r1, t0\nadd r1.w, r1, c0.x\ntexldp r0, r1, s0\nmov oC0, r0"),
    ("texkill-20", "ps_2_0\ndcl t0\ndcl t1\nmov r0, t1\ntexkill t0\nmov oC0, r0"),
];

fn older(name: &str, text: &str) -> Case {
    let mut c = textured(old(name, text));
    c.pixel_constants.floats[0] = [0.75, -0.5, 0.25, 1.0];
    // What a volume or cube is read by lies in stages 1 and 2; the results
    // of matrices in a cube where there are three rows.
    if name.starts_with("texm3x3") {
        c.texture(3, Tex::floats(Shape::Cube, [8, 8, 1], 1, told));
        c.texture(0, Tex::floats(Shape::Flat, [16, 8, 1], 1, |[x, y, ..]| [x as f32 * 0.19 - 1.4, 0.83 - y as f32 * 0.27, (x * y) as f32 * 0.031 - 0.9, 1.0]));
    }
    if name.starts_with("texm3x3") || name.starts_with("texcrd") || name.starts_with("texdp3") {
        c.textures.retain(|n, _| *n == 3 || *n == 0 && name.ends_with("tex") | name.ends_with("spec"));
    }
    if name == "texcoord" {
        c.textures.clear();
    }
    for (n, v) in [(tss::BUMPENVMAT00, 0.5f32), (tss::BUMPENVMAT00 + 1, -0.25), (tss::BUMPENVMAT00 + 2, 0.125), (tss::BUMPENVMAT00 + 3, 0.75), (tss::BUMPENVLSCALE, 0.5), (tss::BUMPENVLOFFSET, 0.25)] {
        c.device.stages[3][n] = v.to_bits();
        c.device.stages[2][n] = (v * 2.0).to_bits();
    }
    c
}

// Before 2.0 by the PC's GPU: the reference has 1 in w of `texcoord` and
// leaves w alone in `texbeml`.
#[test]
pub fn old_pixels_read() {
    let list: Vec<_> = OLD.iter().map(|(name, text)| (older(name, text), NEAR)).collect();
    hold("old-texture", "hal", &list);
}

const NEAR: Bound = Bound(1e-5, 1e-6);

/// D3DTTFF_PROJECTED divides by w, whatever count a vertex shader is told.
#[test]
pub fn stages_divide() {
    let mut list = Vec::new();
    for count in [0, 2, 3, 4] {
        let mut c = older(&format!("tex-by-{count}"), "ps_1_1\ntex t0\nmov r0, t0");
        c.device.stages[0][tss::TEXTURETRANSFORMFLAGS] = 256 | count;
        list.push((c, EXACT));
    }
    hold("projected", "ref", &list);
}

/// A square, so that the level is worked out from the slopes.
#[test]
pub fn levels_are_found() {
    let mut list = Vec::new();
    for (name, shape, scale) in [("flat", Shape::Flat, 1.0f32), ("flat-far", Shape::Flat, 3.0), ("flat-farther", Shape::Flat, 9.0), ("cube", Shape::Cube, 2.0), ("volume", Shape::Volume, 5.0)] {
        let mut c = Case::new(name, [16, 16]);
        c.vertex = Some(assemble("vs_3_0\ndcl_position v0\ndcl_texcoord0 v1\ndcl_position o0\ndcl_texcoord0 o1\nmov o0, v0\nmov o1, v1\n"));
        c.pixel = Some(assemble(&format!("ps_3_0\ndcl_texcoord0 v0\ndcl_{} s0\ntexld r0, v0, s0\nmov oC0, r0\n", shape.name())));
        c.elements = vec![element(0, 0, 3, Usage::Position, 0), element(0, 16, 3, Usage::TexCoord, 0)];
        // A cube is seen from inside, at one face.
        let far = if shape == Shape::Cube { 5.0 } else { 0.613 };
        let corner = |x: f32, y: f32| [x, y, 0.5, 1.0, scale * x + 0.137, 0.7 * scale * y + 0.219, 0.3 * scale * x + far, 1.0];
        let words = [corner(-1.0, 1.0), corner(1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0)].as_flattened().iter().map(|f| f.to_bits()).collect();
        c.streams = vec![(32, words)];
        c.draws = vec![(STRIP, 2)];
        c.texture(0, Tex::floats(shape, if shape == Shape::Volume { [8, 8, 8] } else { [16, 16, 1] }, 4, told));
        c.samplers.insert((0, 7), 1);
        list.push((c, EXACT));
    }
    hold("levels", "ref", &list);
}
