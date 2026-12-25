//! The texture stages of the fixed functions, behind a shader that hands them
//! two colours and eight coordinates.

use crate::common::case::{Case, Tex};
use crate::common::fixed::{WIDE, between, bits, place, points, some};
use crate::common::random::Random;
use crate::common::write::assemble;
use crate::common::{Bound, EXACT, draw, hold};
use opos_sm3::device::{rs, ta, top, tss};
use opos_sm3::{Reason, Shape, Usage};
use std::collections::BTreeSet;

/// Every operation is rounded, here and there; in 400 random states the
/// reference is no farther than 2.2e-7 from the exact result.
const NEAR: Bound = Bound(0.0, 2e-6);

type List = Vec<(Case, Bound)>;

const MODIFIERS: [u8; 4] = [0, ta::COMPLEMENT, ta::ALPHAREPLICATE, ta::COMPLEMENT | ta::ALPHAREPLICATE];

/// Points with colours of their own, and in each texture one of four texels.
fn base(name: &str, seed: u64) -> Case {
    let mut c = Case::new(name, [WIDE, 1]);
    let sets = |f: fn(usize) -> String| (0..8).map(f).collect::<String>();
    let vertex = format!(
        "vs_2_0\ndcl_position v0\ndcl_color0 v1\ndcl_color1 v2\n{}mov oPos, v0\nmov oD0, v1\nmov oD1, v2\n{}mov oFog, v10.x\n",
        sets(|n| format!("dcl_texcoord{n} v{}\n", n + 3)),
        sets(|n| format!("mov oT{n}, v{}\n", n + 3)),
    );
    c.vertex = Some(assemble(&vertex));
    let mut r = Random::new(seed);
    let r = &mut r;
    coordinates(&mut c, r, |n, set| [((n + set) % 4) as f32 / 4.0 + 0.125, 0.5, 0.5, 1.0]);
    for n in 0..8 {
        let texels: [[f32; 4]; 4] = std::array::from_fn(|_| some(r, 0.0, 1.0));
        c.texture(n, Tex::floats(Shape::Flat, [4, 1, 1], 1, |[x, ..]| texels[x as usize]));
        c.device.stages[n as usize][tss::CONSTANT] = r.next();
    }
    c.device.render[rs::TEXTUREFACTOR] = r.next();
    c
}

fn coordinates(c: &mut Case, r: &mut Random, at: impl Fn(u32, u32) -> [f32; 4]) {
    let mut elements = vec![(3, Usage::Position, 0), (3, Usage::Color, 0), (3, Usage::Color, 1)];
    elements.extend((0..8).map(|n| (3, Usage::TexCoord, n)));
    points(c, &elements, |n, usage, index| match usage {
        Usage::Position => bits(&[place(n)[0], place(n)[1], 0.5, 1.0]),
        Usage::Color => bits(&some::<4>(r, 0.0, 1.0)),
        _ => bits(&at(n, index.into())),
    });
}

/// An operation and its arguments 0, 1 and 2.
type How = (u8, [u8; 3]);

fn stage(c: &mut Case, n: usize, color: How, alpha: How) {
    let s = &mut c.device.stages[n];
    for (state, v) in [(tss::COLOROP, color.0), (tss::COLORARG0, color.1[0]), (tss::COLORARG1, color.1[1]), (tss::COLORARG2, color.1[2])] {
        s[state] = v.into();
    }
    for (state, v) in [(tss::ALPHAOP, alpha.0), (tss::ALPHAARG0, alpha.1[0]), (tss::ALPHAARG1, alpha.1[1]), (tss::ALPHAARG2, alpha.1[2])] {
        s[state] = v.into();
    }
}

fn only(argument: u8) -> How {
    (top::SELECTARG1, [ta::CURRENT, argument, ta::CURRENT])
}

/// The first stage makes a current colour unlike all others.
fn begun(name: &str, seed: u64) -> Case {
    let mut c = base(name, seed);
    stage(&mut c, 0, only(ta::SPECULAR), only(ta::CONSTANT));
    c
}

const THREE: [u8; 3] = [ta::CURRENT, ta::TEXTURE, ta::DIFFUSE];

fn operations() -> List {
    let mut list = Vec::new();
    for op in top::SELECTARG1..=top::LERP {
        if matches!(op, top::PREMODULATE | top::BUMPENVMAP | top::BUMPENVMAPLUMINANCE) {
            continue;
        }
        let mut c = begun(&format!("color-{op}"), op.into());
        stage(&mut c, 1, (op, THREE), only(ta::TFACTOR));
        list.push((c, NEAR));
        if !(top::MODULATEALPHA_ADDCOLOR..=top::DOTPRODUCT3).contains(&op) {
            let mut c = begun(&format!("alpha-{op}"), op.into());
            stage(&mut c, 1, only(ta::TEXTURE), (op, THREE));
            list.push((c, NEAR));
        }
    }
    list
}

fn arguments() -> List {
    let mut list = Vec::new();
    for argument in ta::DIFFUSE..=ta::CONSTANT {
        for how in MODIFIERS {
            let mut c = base(&format!("{argument}-{how:x}"), argument.into());
            stage(&mut c, 0, (top::ADD, [0, ta::DIFFUSE, ta::TEXTURE]), (top::MODULATE, [0, ta::DIFFUSE, ta::TEXTURE]));
            c.device.stages[0][tss::RESULTARG] = ta::TEMP.into();
            stage(&mut c, 1, only(ta::SPECULAR), only(ta::CONSTANT));
            stage(&mut c, 2, only(argument | how), only(argument | how));
            list.push((c, NEAR));
        }
    }
    list
}

/// Where the reference goes its own way and WARP and the PC's GPU agree.
fn odd() -> List {
    let mut list = Vec::new();
    for op in [top::DISABLE].into_iter().chain(top::MODULATEALPHA_ADDCOLOR..=top::DOTPRODUCT3).chain([0]) {
        let mut c = begun(&format!("alpha-{op}"), op.into());
        stage(&mut c, 1, (top::MODULATE, THREE), (op, THREE));
        list.push(c);
    }
    // Only the low five bits of 100 count; the others are no operations.
    for op in [0, 28, 100] {
        let mut c = begun(&format!("color-{op}"), 1);
        stage(&mut c, 1, (op, THREE), (top::MODULATE, THREE));
        list.push(c);
    }
    let mut c = begun("temp-last", 2);
    stage(&mut c, 1, (top::MODULATE, THREE), only(ta::TEXTURE));
    c.device.stages[1][tss::RESULTARG] = ta::TEMP.into();
    list.push(c);
    for name in ["premodulate", "premodulate-none", "premodulate-end"] {
        let mut c = begun(name, 3);
        stage(&mut c, 1, (top::PREMODULATE, THREE), (top::PREMODULATE, THREE));
        if name != "premodulate-end" {
            stage(&mut c, 2, only(ta::CURRENT), only(ta::CURRENT));
        }
        if name == "premodulate-none" {
            without(&mut c, 2);
        }
        list.push(c);
    }
    let mut c = begun("bump-last", 4);
    stage(&mut c, 1, (top::BUMPENVMAP, THREE), only(ta::CONSTANT));
    c.device.render[rs::SPECULARENABLE] = 1;
    list.push(c);
    let mut c = begun("bump-none", 5);
    stage(&mut c, 1, (top::BUMPENVMAP, THREE), only(ta::CURRENT));
    stage(&mut c, 2, only(ta::TEXTURE), only(ta::TEXTURE));
    without(&mut c, 1);
    list.push(c);
    list.into_iter().map(|c| (c, NEAR)).collect()
}

fn without(c: &mut Case, n: u32) {
    c.textures.remove(&n);
    c.device.textures[n as usize] = None;
}

/// The second stage has no texture. (WARP's alpha of it is 0.)
fn missing() -> List {
    let from = [ta::CURRENT, ta::TFACTOR, ta::CURRENT];
    let modified = ta::TEXTURE | ta::COMPLEMENT | ta::ALPHAREPLICATE;
    let cases: [(&str, How, How); 6] = [
        ("ends", (top::MODULATE, [ta::CURRENT, ta::TFACTOR, ta::TEXTURE]), only(ta::TFACTOR)),
        ("ends-modified", (top::ADD, [ta::CURRENT, modified, ta::TFACTOR]), only(ta::TFACTOR)),
        ("unused", (top::SELECTARG1, [ta::TEXTURE, ta::TFACTOR, ta::TEXTURE]), only(ta::TFACTOR)),
        ("alpha", only(ta::TFACTOR), (top::MODULATE, [ta::CURRENT, ta::TEXTURE, ta::TFACTOR])),
        ("blend", (top::BLENDTEXTUREALPHA, from), only(ta::TFACTOR)),
        ("blend-pm", (top::BLENDTEXTUREALPHAPM, from), only(ta::TFACTOR)),
    ];
    let make = |(name, color, alpha): (&str, How, How)| {
        let mut c = begun(name, 6);
        stage(&mut c, 1, color, alpha);
        without(&mut c, 1);
        (c, NEAR)
    };
    cases.map(make).into()
}

/// Every texel tells where it is.
fn told([x, y, z, _]: [u32; 4]) -> [f32; 4] {
    [x as f32 / 16.0 + 0.03125, y as f32 / 16.0, z as f32 / 8.0, 0.75]
}

fn shaped(c: &mut Case, n: u32, shape: Shape) {
    c.texture(n, Tex::floats(shape, if shape == Shape::Flat { [16, 16, 1] } else { [8, 8, if shape == Shape::Volume { 4 } else { 1 }] }, 1, told));
}

const SHAPES: [(&str, Shape); 3] = [("flat", Shape::Flat), ("cube", Shape::Cube), ("volume", Shape::Volume)];

fn shapes() -> List {
    let mut list = Vec::new();
    for (name, shape) in SHAPES {
        for projected in [false, true] {
            let mut c = base(&format!("{name}{}", if projected { "-projected" } else { "" }), 7);
            coordinates(&mut c, &mut Random::new(7), |n, _| {
                let n = n as f32;
                // Nowhere near the edge of a texel.
                [0.5 * n - 0.41, 0.47 * n - 1.36, 0.95 - 0.26 * n, 1.5 + 0.25 * n]
            });
            shaped(&mut c, 0, shape);
            stage(&mut c, 0, only(ta::TEXTURE), only(ta::TEXTURE));
            c.device.stages[0][tss::TEXTURETRANSFORMFLAGS] = if projected { 256 } else { 0 };
            list.push((c, EXACT));
        }
    }
    list
}

/// Texels of quarters move the coordinates by sixteenths, never near the edge
/// of a texel.
fn bumps() -> List {
    let mut list = Vec::new();
    let quarters = |[x, ..]: [u32; 4]| [[0.25, -0.5, 0.75, 1.0], [-0.75, 0.25, 0.25, 0.5], [1.0, 0.0, 1.5, 0.25], [0.5, 0.5, -0.25, 0.0]][x as usize];
    let bump = |c: &mut Case, n: usize, op: u8| {
        c.texture(n as u32, Tex::floats(Shape::Flat, [4, 1, 1], 1, quarters));
        stage(c, n, (op, THREE), only(ta::CURRENT));
        let s = &mut c.device.stages[n];
        for (state, v) in [(tss::BUMPENVMAT00, 0.25f32), (tss::BUMPENVMAT00 + 1, -0.5), (tss::BUMPENVMAT00 + 2, 0.75), (tss::BUMPENVMAT00 + 3, 0.25), (tss::BUMPENVLSCALE, 0.8), (tss::BUMPENVLOFFSET, 0.15)] {
            s[state] = v.to_bits();
        }
    };
    let start = |name: &str| {
        let mut c = base(name, 8);
        coordinates(&mut c, &mut Random::new(8), |n, set| {
            let at = |v: u32| (v % 16) as f32 / 16.0 + 0.041_25;
            if set == 0 { [(n % 4) as f32 / 4.0 + 0.125, 0.5, 0.5, 1.0] } else { [2.0 * at(4 * n + 3), 2.0 * at(4 * n + 12), 2.0 * at(8 * n + 4), 2.0] }
        });
        c
    };
    for (name, shape) in SHAPES {
        for (how, op, flags) in [("", top::BUMPENVMAP, 0), ("-light", top::BUMPENVMAPLUMINANCE, 0), ("-projected", top::BUMPENVMAP, 256)] {
            let mut c = start(&format!("{name}{how}"));
            bump(&mut c, 0, op);
            shaped(&mut c, 1, shape);
            stage(&mut c, 1, only(ta::TEXTURE), only(ta::TEXTURE));
            c.device.stages[1][tss::TEXTURETRANSFORMFLAGS] = flags;
            list.push((c, NEAR));
        }
    }
    // One moves the next, which then moves nothing, and nothing that comes
    // after that.
    let (plain, light) = (top::BUMPENVMAP, top::BUMPENVMAPLUMINANCE);
    for (name, ops) in [("chain", &[plain, plain][..]), ("chain-light", &[light, plain]), ("long-chain", &[plain, light, light]), ("longer-chain", &[plain; 4]), ("not-read", &[light, 0]), ("second", &[0, light])] {
        let mut c = start(name);
        for (n, op) in ops.iter().enumerate() {
            match op {
                0 => stage(&mut c, n, only(ta::DIFFUSE), only(ta::DIFFUSE)),
                op => bump(&mut c, n, *op),
            }
        }
        shaped(&mut c, ops.len() as u32, Shape::Flat);
        stage(&mut c, ops.len(), only(ta::TEXTURE), only(ta::TEXTURE));
        list.push((c, NEAR));
    }
    list
}

/// What follows the stages.
fn ends() -> List {
    let mut list = Vec::new();
    for (name, states) in [
        ("specular", &[(rs::SPECULARENABLE, 1)][..]),
        ("fog", &[(rs::SPECULARENABLE, 1), (rs::FOGENABLE, 1), (rs::FOGCOLOR, 0x20_a0e0)][..]),
        ("alpha-test", &[(rs::ALPHATESTENABLE, 1), (rs::ALPHAFUNC, 5), (rs::ALPHAREF, 0x60)][..]),
    ] {
        let mut c = base(name, 9);
        stage(&mut c, 0, (top::MODULATE, THREE), (top::MODULATE, THREE));
        for &(state, v) in states {
            c.device.render[state] = v;
        }
        list.push((c, NEAR));
    }
    list
}

/// States at random, but for what the reference does its own way.
fn random() -> List {
    let make = |seed: u64| {
        let mut c = base(&format!("{seed}"), 1000 + seed);
        let mut r = Random::new(seed);
        let r = &mut r;
        let count = 1 + r.below(8);
        for n in 0..count {
            let mut arguments = || std::array::from_fn(|_| r.below(7) as u8 | MODIFIERS[r.below(8).saturating_sub(4)]);
            let (first, second) = (arguments(), arguments());
            let color: Vec<u8> = (2..=16).chain(18..=21).chain(24..=26).collect();
            let alpha: Vec<u8> = (2..=16).chain(25..=26).collect();
            stage(&mut c, n, (color[r.below(color.len())], first), (alpha[r.below(alpha.len())], second));
            if n + 1 < count && r.once_in(4) {
                c.device.stages[n][tss::RESULTARG] = ta::TEMP.into();
            }
        }
        for n in (0..8).filter(|_| r.once_in(10)).collect::<Vec<_>>() {
            // Texels are not held to 0 and 1.
            let texels: [[f32; 4]; 4] = std::array::from_fn(|_| std::array::from_fn(|_| between(r, -1.0, 2.0)));
            c.texture(n, Tex::floats(Shape::Flat, [4, 1, 1], 1, |[x, ..]| texels[x as usize]));
        }
        c.device.render[rs::SPECULARENABLE] = r.once_in(3).into();
        (c, NEAR)
    };
    (0..200).map(make).collect()
}

#[test]
pub fn operations_combine() {
    hold("fixed-operations", "ref", &operations());
}

#[test]
pub fn arguments_are_chosen() {
    hold("fixed-arguments", "ref", &arguments());
}

#[test]
pub fn odd_states() {
    hold("fixed-odd", "warp", &odd());
}

#[test]
pub fn textures_are_missing() {
    hold("fixed-missing", "hal", &missing());
}

#[test]
pub fn textures_have_shapes() {
    hold("fixed-shapes", "ref", &shapes());
}

#[test]
pub fn bumps_move() {
    hold("fixed-bumps", "ref", &bumps());
}

#[test]
pub fn specular_fog_and_alpha_follow() {
    hold("fixed-ends", "ref", &ends());
}

#[test]
pub fn random_stages() {
    hold("fixed-stages", "ref", &random());
}

/// Only an argument that is looked at is refused.
#[test]
pub fn unknown_arguments() {
    for (op, refused) in [(top::MODULATE, true), (top::SELECTARG2, false)] {
        let mut c = base("unknown", 10);
        stage(&mut c, 0, (op, [ta::CURRENT, 9, ta::DIFFUSE]), only(ta::DIFFUSE));
        assert_eq!(draw::shaders(&c).err(), refused.then(|| Reason::Argument.into()));
    }
}

/// Every operation and every argument is in one of the named cases.
#[test]
pub fn nothing_is_left_out() {
    let mut open: BTreeSet<(&str, u32)> = BTreeSet::new();
    for op in top::DISABLE..=top::LERP {
        open.extend([("color", op.into()), ("alpha", op.into())]);
    }
    for argument in ta::DIFFUSE..=ta::CONSTANT {
        open.extend(MODIFIERS.iter().flat_map(|how| [("color argument", u32::from(argument | how)), ("alpha argument", u32::from(argument | how))]));
    }
    for (c, _) in [operations(), arguments(), odd(), missing(), shapes(), bumps(), ends()].concat() {
        for s in &c.device.stages {
            open.remove(&("color", s[tss::COLOROP]));
            if s[tss::COLOROP] == u32::from(top::DISABLE) {
                break;
            }
            open.remove(&("alpha", s[tss::ALPHAOP]));
            for (what, op, argument) in [("color argument", tss::COLOROP, tss::COLORARG1), ("alpha argument", tss::ALPHAOP, tss::ALPHAARG1)] {
                if s[op] == u32::from(top::SELECTARG1) {
                    open.remove(&(what, s[argument]));
                }
            }
        }
    }
    assert!(open.is_empty(), "no case has {open:?}");
}
