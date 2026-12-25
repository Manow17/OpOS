//! The fixed functions of a vertex. What a vertex got is shown by pixel
//! shaders that hand on one of its colours or coordinates.

use crate::common::case::{Case, POINTS, STRIP, Tex, element};
use crate::common::fixed::{Moved, PROJECTION, WIDE, between, bits, one_of, place, points, some};
use crate::common::random::Random;
use crate::common::write::assemble;
use crate::common::{Bound, EXACT, draw, hold};
use opos_sm3::device::{Light, Material, rs, ta, top, tss};
use opos_sm3::fixed::Matrix;
use opos_sm3::{Shape, Usage};
use std::array::from_fn;
use std::collections::BTreeSet;

/// Unit vectors, roots and powers of up to 60 are approximated by the GPUs;
/// in 300 random states they are up to 3e-4 from the exact result.
const LIT: Bound = Bound(0.0, 4e-4);
/// Two to three matrices one after the other, of numbers up to 10.
const MOVED: Bound = Bound(2e-6, 2e-5);
const NEAR: Bound = Bound(2e-6, 2e-6);

type List = Vec<(Case, Bound)>;
type Kinds<'a> = &'a [(u8, Usage, u8)];

const PLACE: (u8, Usage, u8) = (2, Usage::Position, 0);
const NORMAL: (u8, Usage, u8) = (2, Usage::Normal, 0);

/// A shader that shows `v0`, `v1` or `t0` to `t7`.
fn show(c: &mut Case, what: &str) {
    c.pixel = Some(assemble(&format!("ps_2_0\ndcl {what}\nmov r0, {what}\nmov oC0, r0\n")));
}

fn new(name: impl Into<String>, what: &str) -> Case {
    let mut c = Case::new(name, [WIDE, 1]);
    c.device.projection = PROJECTION;
    show(&mut c, what);
    c
}

/// Puts a scene between two random moves, and points where each pixel sees
/// one; the rest of a vertex is random too.
fn scene(c: &mut Case, r: &mut Random, elements: Kinds) {
    let size = one_of(r, &[1.0, 1.0, 0.5, 2.0]);
    let (world, view) = (Moved::new(r, size), Moved::new(r, 1.0));
    c.device.worlds.insert(0, world.matrix());
    c.device.view = view.matrix();
    points(c, elements, |n, usage, index| {
        let kind = elements.iter().find(|e| (e.1, e.2) == (usage, index)).map_or(0, |e| e.0);
        match usage {
            Usage::Position => {
                let [x, y] = place(n);
                bits(&world.back(view.back([x, y, between(r, -8.0, 8.0)])))
            }
            Usage::Normal => {
                let v: [f32; 3] = some(r, -1.0, 1.0);
                let over = if r.once_in(2) { v.iter().map(|v| v * v).sum::<f32>().sqrt().recip() } else { 1.0 };
                bits(&v.map(|v| v * over))
            }
            _ if kind == 4 => vec![r.next()],
            _ => bits(&some::<4>(r, -1.0, 1.0)[..usize::from(kind) + 1]),
        }
    });
}

// ------------------------------------------------------------- lights ----

fn light(r: &mut Random, kind: u32) -> Light {
    let phi = between(r, 0.5, 3.1);
    Light {
        kind,
        diffuse: some(r, 0.0, 1.0),
        specular: some(r, 0.0, 1.0),
        ambient: some(r, 0.0, 0.2),
        position: some(r, -6.0, 6.0),
        direction: some(r, -1.0, 1.0),
        range: one_of(r, &[1000.0, 1000.0, 8.0]),
        falloff: one_of(r, &[1.0, 0.5, 3.0]),
        attenuation: [between(r, 0.2, 1.0), between(r, 0.0, 0.3), between(r, 0.0, 0.1)],
        theta: between(r, 0.0, phi),
        phi,
    }
}

const COLORS: [(u8, Usage, u8); 2] = [(4, Usage::Color, 0), (4, Usage::Color, 1)];
const SOURCES: [usize; 4] = [rs::DIFFUSEMATERIALSOURCE, rs::SPECULARMATERIALSOURCE, rs::AMBIENTMATERIALSOURCE, rs::EMISSIVEMATERIALSOURCE];

/// Lights shine on points with a normal and two colours.
fn lit(name: impl Into<String>, what: &str, r: &mut Random, elements: Kinds, kinds: &[u32]) -> Case {
    let mut c = new(name, what);
    scene(&mut c, r, elements);
    c.device.material = Material { diffuse: some(r, 0.0, 1.0), ambient: some(r, 0.0, 1.0), specular: some(r, 0.0, 1.0), emissive: some(r, 0.0, 0.2), power: one_of(r, &[0.0, 1.0, 0.5, 4.0, 17.3, 60.0]) };
    for (n, &kind) in (0..).zip(kinds) {
        c.device.lights.insert(3 * n, light(r, kind));
    }
    for (state, v) in [(rs::LIGHTING, 1), (rs::SPECULARENABLE, 1), (rs::AMBIENT, r.next() & 0x3f_3f3f)] {
        c.device.render[state] = v;
    }
    for state in SOURCES {
        c.device.render[state] = 0;
    }
    c
}

const ALL: [(u8, Usage, u8); 4] = [PLACE, NORMAL, COLORS[0], COLORS[1]];

fn lights() -> List {
    let mut list = Vec::new();
    let mut r = Random::new(1);
    let r = &mut r;
    for what in ["v0", "v1"] {
        for (kind, name) in [(1, "point"), (2, "spot"), (3, "directional")] {
            for local in [0, 1] {
                let mut c = lit(format!("{name}-{local}-{what}"), what, r, &ALL, &[kind]);
                c.device.render[rs::LOCALVIEWER] = local;
                c.device.render[rs::NORMALIZENORMALS] = local;
                list.push(c);
            }
        }
        list.push(lit(format!("eight-{what}"), what, r, &ALL, &[1, 2, 3, 1, 2, 3, 1, 2]));
        list.push(lit(format!("none-{what}"), what, r, &ALL, &[]));
        list.push(lit(format!("no-normal-{what}"), what, r, &[PLACE, COLORS[0], COLORS[1]], &[1, 3]));
        for (n, state) in SOURCES.into_iter().enumerate() {
            for from in [1, 2] {
                let mut c = lit(format!("source-{n}-{from}-{what}"), what, r, &ALL, &[3]);
                c.device.render[state] = from;
                list.push(c);
            }
        }
        // The material has to do where the vertices have no such colour.
        for (name, elements, on) in [("no-color", &[PLACE, NORMAL][..], 1), ("no-second", &ALL[..3], 1), ("off", &ALL[..], 0)] {
            let mut c = lit(format!("{name}-{what}"), what, r, elements, &[3]);
            for (state, from) in SOURCES.into_iter().zip([1, 2, 2, 1]) {
                c.device.render[state] = from;
            }
            c.device.render[rs::COLORVERTEX] = on;
            list.push(c);
        }
        // Without D3DRS_SPECULARENABLE the vertices' own colour stays.
        for (name, elements) in [("dull", &ALL[..]), ("dull-no-color", &ALL[..2])] {
            let mut c = lit(format!("{name}-{what}"), what, r, elements, &[1]);
            c.device.render[rs::SPECULARENABLE] = 0;
            list.push(c);
        }
        for (name, elements) in [("unlit", &ALL[..]), ("unlit-no-color", &ALL[..1])] {
            let mut c = lit(format!("{name}-{what}"), what, r, elements, &[1]);
            c.device.render[rs::LIGHTING] = 0;
            list.push(c);
        }
    }
    // The inner cone as wide as the outer one.
    let mut c = lit("wide-spot", "v0", r, &ALL, &[2]);
    for l in c.device.lights.values_mut() {
        (l.theta, l.phi) = (2.0, 2.0);
    }
    list.push(c);
    list.into_iter().map(|c| (c, LIT)).collect()
}

fn random_lights() -> List {
    let make = |seed: u64| {
        let mut r = Random::new(500 + seed);
        let r = &mut r;
        let kinds: Vec<u32> = (0..r.below(5)).map(|_| 1 + r.below(3) as u32).collect();
        let elements: Vec<_> = ALL.into_iter().filter(|e| *e == PLACE || !r.once_in(4)).collect();
        let mut c = lit(format!("{seed}"), if seed % 2 == 0 { "v0" } else { "v1" }, r, &elements, &kinds);
        for state in SOURCES {
            c.device.render[state] = r.below(3) as u32;
        }
        for state in [rs::COLORVERTEX, rs::NORMALIZENORMALS, rs::LOCALVIEWER, rs::SPECULARENABLE] {
            c.device.render[state] = u32::from(!r.once_in(3));
        }
        (c, LIT)
    };
    (0..100).map(make).collect()
}

// -------------------------------------------------------- coordinates ----

const MATRIX: Matrix = [[0.5, -0.25, 1.0, 0.125], [0.75, 1.5, -0.5, 0.25], [-1.0, 0.5, 0.25, 2.0], [0.375, -0.625, 0.875, 1.25]];

/// Coordinates out of set 2, or made, for one stage.
fn made(name: String, r: &mut Random, size: u8, origin: u32, flags: u32) -> Case {
    let stage = r.below(8);
    let mut c = new(name, &format!("t{stage}"));
    let elements = [PLACE, NORMAL, (size.saturating_sub(1), Usage::TexCoord, 2)];
    scene(&mut c, r, if size == 0 { &elements[..2] } else { &elements });
    c.device.coordinates[stage] = MATRIX;
    c.device.stages[stage][tss::TEXCOORDINDEX] = origin << 16 | 2;
    c.device.stages[stage][tss::TEXTURETRANSFORMFLAGS] = flags;
    c.device.render[rs::NORMALIZENORMALS] = r.below(2) as u32;
    c.device.render[rs::LOCALVIEWER] = r.below(2) as u32;
    c
}

fn coordinates() -> List {
    let mut list = Vec::new();
    let mut r = Random::new(2);
    for projected in [0, 256] {
        for count in 0..5 {
            for size in 1..5 {
                list.push(made(format!("set-{size}-{count}-{projected}"), &mut r, size, 0, count | projected));
            }
            for origin in 1..5 {
                // A sphere map's third component is nothing Windows promises.
                if origin < 4 || count < 3 && projected == 0 {
                    list.push(made(format!("made-{origin}-{count}-{projected}"), &mut r, 1, origin, count | projected));
                }
            }
        }
    }
    list.push(made("missing".into(), &mut r, 0, 0, 0));
    // A colour's worth of components is one to them.
    let mut c = made("short".into(), &mut r, 1, 0, 2);
    points(&mut c, &[PLACE, (6, Usage::TexCoord, 2)], |n, usage, _| if usage == Usage::Position { bits(&[place(n)[0], place(n)[1], 1.0]) } else { vec![0x0003_0002 * (n + 1)] });
    c.device.view = crate::common::case::device().view;
    c.device.worlds.clear();
    list.push(c);
    list.into_iter().map(|c| (c, MOVED)).collect()
}

// ----------------------------------------------------------- blending ----

/// Leaves x and y as they are, so that a point stays at its pixel however
/// its matrices are mixed.
fn deep(n: u8) -> Matrix {
    let n = f32::from(n);
    [[1.0, 0.0, 0.3 * n - 0.5, 0.0], [0.0, 1.0, 0.7 - 0.2 * n, 0.0], [0.0, 0.0, 1.0 + 0.25 * n, 0.0], [0.0, 0.0, 2.0 * n - 3.0, 1.0]]
}

fn blended(name: String, state: u32, indexed: bool, weights: u8, origin: u32) -> Case {
    let mut c = new(name, "t0");
    for n in 0..8 {
        c.device.worlds.insert(n, deep(n));
    }
    let mut elements = vec![PLACE, NORMAL];
    if weights > 0 {
        elements.push((weights - 1, Usage::BlendWeight, 0));
    }
    if indexed {
        elements.push((5, Usage::BlendIndices, 0));
    }
    if state == 255 {
        elements.extend([(2, Usage::Position, 1), (2, Usage::Normal, 1)]);
    }
    let mut r = Random::new(3);
    let r = &mut r;
    points(&mut c, &elements, |n, usage, _| match usage {
        Usage::Position => bits(&[place(n)[0], place(n)[1], between(r, -4.0, 4.0)]),
        Usage::Normal => bits(&some::<3>(r, -1.0, 1.0)),
        Usage::BlendWeight => bits(&some::<4>(r, 0.0, 0.5)[..weights.into()]),
        _ => vec![r.next() & 0x0707_0707],
    });
    c.device.render[rs::VERTEXBLEND] = state;
    c.device.render[rs::INDEXEDVERTEXBLENDENABLE] = indexed.into();
    c.real(rs::TWEENFACTOR, 0.3);
    c.device.stages[0][tss::TEXCOORDINDEX] = origin << 16;
    c
}

fn blends() -> List {
    let mut list = Vec::new();
    for (what, origin) in [("normal", 1), ("place", 2)] {
        for indexed in [false, true] {
            for state in [0_u32, 1, 2, 3, 256] {
                // A weight too few, and as many as are wanted.
                for weights in [state.saturating_sub(1), state] {
                    if state < 4 && !list.iter().any(|(c, _): &(Case, Bound)| c.name == format!("{what}-{state}-{indexed}-{weights}")) {
                        list.push((blended(format!("{what}-{state}-{indexed}-{weights}"), state, indexed, weights as u8, origin), MOVED));
                    }
                }
                if state == 256 {
                    list.push((blended(format!("{what}-{state}-{indexed}"), state, indexed, 2, origin), MOVED));
                }
            }
        }
        list.push((blended(format!("{what}-tween"), 255, false, 0, origin), MOVED));
    }
    list
}

// ---------------------------------------------------------------- fog ----

fn fogs() -> List {
    let mut list = Vec::new();
    let mut r = Random::new(4);
    for mode in 0..4 {
        for range in [0, 1] {
            let mut c = new(format!("{mode}-{range}"), "v0");
            scene(&mut c, &mut r, &[PLACE, COLORS[1]]);
            c.device.render[rs::FOGENABLE] = 1;
            c.device.render[rs::FOGCOLOR] = 0x20_4060;
            c.device.render[rs::FOGVERTEXMODE] = mode;
            c.device.render[rs::RANGEFOGENABLE] = range;
            c.real(rs::FOGSTART, 1.0);
            c.real(rs::FOGEND, 9.0);
            c.real(rs::FOGDENSITY, 0.15);
            list.push((c, NEAR));
        }
    }
    // Held to 0 and 1 only between the vertices.
    let mut c = Case::new("between", [16, 1]);
    show(&mut c, "v0");
    c.device.projection = PROJECTION;
    c.elements = vec![element(0, 0, 2, Usage::Position, 0)];
    c.streams = vec![(12, bits([[-1.0, 1.0, -30.0], [1.0, 1.0, 5.0], [-1.0, -1.0, -30.0], [1.0, -1.0, 5.0]].as_flattened()))];
    c.draws = vec![(STRIP, 2)];
    c.device.render[rs::FOGENABLE] = 1;
    c.device.render[rs::FOGVERTEXMODE] = 3;
    c.real(rs::FOGSTART, 2.0);
    c.real(rs::FOGEND, 12.0);
    // Colours are worked out at sixteenths of a pixel or so.
    list.push((c, Bound(0.0, 1e-3)));
    list
}

// -------------------------------------------------- pixels already, points ----

/// Vertices in pixels, with everything on that they do not care for.
fn ready() -> List {
    let mut list = Vec::new();
    for (name, what, flags) in [("first", "v0", 0), ("second", "v1", 0), ("flat", "t0", 0), ("matrix", "t0", 2), ("projected", "t0", 256)] {
        let mut c = new(name, what);
        c.device.viewport = [1.0, 0.0, 6.0, 1.0, 0.25, 0.5];
        let elements = [(3, Usage::PositionT, 0), COLORS[0], COLORS[1], (1, Usage::TexCoord, 0), (2, Usage::TexCoord, 1)];
        let mut r = Random::new(5);
        points(&mut c, &elements, |n, usage, index| match usage {
            Usage::PositionT => bits(&[n as f32, 0.0, 0.1 * n as f32, 0.25 + 0.125 * n as f32]),
            Usage::Color => vec![r.next()],
            _ => bits(&some::<3>(&mut r, 0.1, 1.0)[..usize::from(index) + 2]),
        });
        c.device.lights.insert(0, Light { kind: 3, diffuse: [1.0; 4], direction: [0.0, 0.0, 1.0], ..Light::default() });
        for (state, v) in [(rs::LIGHTING, 1), (rs::CLIPPLANEENABLE, 1)] {
            c.device.render[state] = v;
        }
        c.device.planes[0] = [0.0, 0.0, 0.0, -1.0];
        for n in 0..2 {
            c.device.coordinates[n] = MATRIX;
            c.device.stages[n][tss::TEXTURETRANSFORMFLAGS] = flags;
        }
        if flags == 256 {
            // The PC's GPU divides, but does not tell a program's shader by what.
            c.pixel = None;
            c.device.stages[0][tss::COLOROP] = top::SELECTARG1.into();
            c.device.stages[0][tss::TEXCOORDINDEX] = 1;
            c.texture(0, Tex::floats(Shape::Flat, [4, 4, 1], 1, |[x, y, ..]| [0.25 * x as f32, 0.25 * y as f32, 0.5, 1.0]));
        }
        list.push((c, NEAR));
    }
    // The second colour's alpha, whatever the mode; or the depth.
    for (name, vertex, table) in [("fog-alpha", 3, 0), ("fog-depth", 0, 3)] {
        let (mut c, bound) = list[0].clone();
        c.name = name.into();
        for (state, v) in [(rs::FOGENABLE, 1), (rs::FOGCOLOR, 0x20_4060), (rs::FOGVERTEXMODE, vertex), (rs::FOGTABLEMODE, table)] {
            c.device.render[state] = v;
        }
        list.push((c, bound));
    }
    list
}

/// Points as large as they are near.
fn sizes() -> List {
    let white = "ps_2_0\ndef c0, 1, 1, 1, 1\nmov oC0, c0\n";
    let make = |(name, own, scale, limits): (&str, Option<f32>, Option<[f32; 3]>, [f32; 2])| {
        let mut c = Case::new(name, [32, 16]);
        c.pixel = Some(assemble(white));
        c.device.projection = PROJECTION;
        c.elements = vec![element(0, 0, 2, Usage::Position, 0)];
        let mut words = bits(&[0.0, 0.0, 3.0]);
        if let Some(size) = own {
            c.elements.push(element(0, 12, 0, Usage::PointSize, 0));
            words.push(size.to_bits());
        }
        c.streams = vec![(4 * words.len() as u32, words)];
        c.draws = vec![(POINTS, 1)];
        c.real(rs::POINTSIZE, 5.3);
        c.real(rs::POINTSIZE_MIN, limits[0]);
        c.real(rs::POINTSIZE_MAX, limits[1]);
        if let Some(scale) = scale {
            c.device.render[rs::POINTSCALEENABLE] = 1;
            for (state, v) in [rs::POINTSCALE_A, rs::POINTSCALE_B, rs::POINTSCALE_C].into_iter().zip(scale) {
                c.real(state, v);
            }
        }
        (c, EXACT)
    };
    const FREE: [f32; 2] = [1.0, 64.0];
    [
        ("usual", None, None, FREE),
        ("own", Some(7.4), None, FREE),
        ("least", None, None, [9.3, 64.0]),
        ("most", None, None, [1.0, 3.3]),
        ("scaled", None, Some([100.0, 0.0, 0.0]), FREE),
        ("scaled-near", Some(2.3), Some([1.0, 2.0, 3.0]), FREE),
        ("scaled-most", None, Some([1.0, 0.0, 0.0]), [1.0, 11.4]),
        ("scaled-zero", None, Some([0.0; 3]), [1.0, 9.4]),
    ]
    .map(make)
    .into()
}

/// Planes of the world, under a view that turns.
fn planes() -> List {
    let mut list = Vec::new();
    let mut r = Random::new(6);
    for on in [1, 0b10_0110] {
        let mut c = Case::new(format!("{on:b}"), [16, 8]);
        show(&mut c, "v0");
        c.device.projection = PROJECTION;
        let view = Moved::new(&mut r, 1.0);
        c.device.view = view.matrix();
        c.elements = vec![element(0, 0, 2, Usage::Position, 0)];
        let corners = [[-1.0, 1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, -1.0, 0.0]].map(|v| view.back(v));
        c.streams = vec![(12, bits(corners.as_flattened()))];
        c.draws = vec![(STRIP, 2)];
        c.device.render[rs::CLIPPLANEENABLE] = on;
        // Each cuts off what lies beyond a line of the picture.
        let turn = c.device.view;
        c.device.planes = from_fn(|n| {
            let (x, y) = [(1.0, 0.31), (-0.2, 1.0), (0.3, -1.0), (-1.0, -0.2), (0.1, -1.0), (-0.7, 0.7)][n];
            let seen = [x, y, 0.4, 0.43 + 0.05 * n as f32];
            from_fn(|r| (0..4).map(|c| turn[r][c] * seen[c]).sum())
        });
        // Only which pixels are drawn counts: they are white.
        list.push((c, NEAR));
    }
    list
}

// -------------------------------------------------------------- whole ----

/// Both halves fixed: a lit, textured picture in fog.
fn whole() -> List {
    let mut r = Random::new(7);
    let r = &mut r;
    let make = |name: &str| {
        let mut c = lit(name, "v0", r, &[PLACE, NORMAL, COLORS[0], (1, Usage::TexCoord, 0)], &[1, 3]);
        c.pixel = None;
        c.texture(0, Tex::floats(Shape::Flat, [4, 4, 1], 1, |[x, y, ..]| [0.2 * x as f32 + 0.3, 0.9 - 0.2 * y as f32, 0.7, 0.8]));
        for (state, v) in [(tss::COLOROP, top::MODULATE2X), (tss::COLORARG1, ta::TEXTURE), (tss::COLORARG2, ta::CURRENT)] {
            c.device.stages[0][state] = v.into();
        }
        c
    };
    let mut list: Vec<Case> = ["plain", "fog", "sphere"].map(make).into();
    let fog = &mut list[1];
    for (state, v) in [(rs::FOGENABLE, 1), (rs::FOGCOLOR, 0x80_90a0), (rs::FOGVERTEXMODE, 1)] {
        fog.device.render[state] = v;
    }
    fog.real(rs::FOGDENSITY, 0.1);
    list[2].device.stages[0][tss::TEXCOORDINDEX] = 4 << 16;
    list.into_iter().map(|c| (c, LIT)).collect()
}

#[test]
pub fn lights_shine() {
    hold("fixed-lights", "hal", &lights());
}

#[test]
pub fn random_lights_shine() {
    hold("fixed-random-lights", "warp", &random_lights());
}

/// WARP leaves rubbish in components that no state asks for.
#[test]
pub fn coordinates_are_made() {
    hold("fixed-coordinates", "hal", &coordinates());
}

#[test]
pub fn matrices_blend() {
    hold("fixed-blends", "hal", &blends());
}

/// WARP draws no fog of vertices behind a program's pixel shader.
#[test]
pub fn fog_thickens() {
    hold("fixed-fog", "hal", &fogs());
}

#[test]
pub fn vertices_in_pixels() {
    hold("fixed-ready", "hal", &ready());
}

#[test]
pub fn points_scale() {
    hold("fixed-sizes", "warp", &sizes());
}

#[test]
pub fn planes_of_the_world_clip() {
    hold("fixed-planes", "hal", &planes());
}

#[test]
pub fn both_halves() {
    hold("fixed-whole", "hal", &whole());
}

/// Every kind of light, source, coordinate, blending and fog is in a named case.
#[test]
pub fn nothing_is_left_out() {
    let mut open: BTreeSet<(&str, u32)> = BTreeSet::new();
    let sources = ["diffuse source", "specular source", "ambient source", "emissive source"];
    open.extend((1..4).map(|v| ("light", v)));
    open.extend(sources.iter().flat_map(|s| (0..3).map(move |v| (*s, v))));
    open.extend((0..5).flat_map(|v| [("origin", v), ("count", v), ("projected count", v)]));
    open.extend([0, 1, 2, 3, 256].iter().flat_map(|v| [("blend", *v), ("indexed blend", *v)]));
    open.insert(("blend", 255));
    open.extend((1..4).flat_map(|v| [("fog", v), ("fog by range", v)]));
    open.extend(["specular", "local viewer", "unit normals", "colors of vertices"].iter().flat_map(|s| [(*s, 0), (*s, 1)]));
    for (c, _) in [lights(), coordinates(), blends(), fogs(), ready(), whole()].concat() {
        let on = |state: usize| c.device.render[state];
        if on(rs::LIGHTING) != 0 {
            for l in c.device.lights.values() {
                open.remove(&("light", l.kind));
            }
            for (name, state) in sources.into_iter().zip(SOURCES) {
                open.remove(&(name, on(state)));
            }
            for (name, state) in [("specular", rs::SPECULARENABLE), ("local viewer", rs::LOCALVIEWER), ("unit normals", rs::NORMALIZENORMALS), ("colors of vertices", rs::COLORVERTEX)] {
                open.remove(&(name, on(state)));
            }
        }
        for s in &c.device.stages {
            open.remove(&("origin", s[tss::TEXCOORDINDEX] >> 16));
            let flags = s[tss::TEXTURETRANSFORMFLAGS];
            open.remove(&(if flags & 256 != 0 { "projected count" } else { "count" }, flags & 255));
        }
        open.remove(&(if on(rs::INDEXEDVERTEXBLENDENABLE) != 0 { "indexed blend" } else { "blend" }, on(rs::VERTEXBLEND)));
        if on(rs::FOGENABLE) != 0 {
            open.remove(&(if on(rs::RANGEFOGENABLE) != 0 { "fog by range" } else { "fog" }, on(rs::FOGVERTEXMODE)));
        }
    }
    assert!(open.is_empty(), "no case has {open:?}");
}

/// Whatever the state, there is an answer: shaders that fit together, or a
/// reason.
#[test]
pub fn odd_states_are_answered() {
    const USAGES: [Usage; 9] = [Usage::Position, Usage::PositionT, Usage::Normal, Usage::Color, Usage::TexCoord, Usage::BlendWeight, Usage::BlendIndices, Usage::PointSize, Usage::Fog];
    let mut r = Random::new(8);
    let mut made = 0;
    for _ in 0..500 {
        let mut c = Case::new("any", [WIDE, 1]);
        let mut small = || if r.once_in(8) { r.next() >> r.below(32) } else { r.below(8) as u32 };
        c.device.render = from_fn(|_| small());
        c.device.stages = from_fn(|_| from_fn(|_| small()));
        for n in 0..small() % 20 {
            c.elements.push(element(0, 0, (small() % 17) as u8, USAGES[small() as usize % USAGES.len()], n as u8 % 2));
            c.device.lights.insert(small(), Light { kind: small(), ..Light::default() });
        }
        for t in &mut c.device.textures {
            *t = [None, Some(Shape::Flat), Some(Shape::Cube), Some(Shape::Volume)][small() as usize % 4];
        }
        c.draws = vec![(if small() < 2 { POINTS } else { STRIP }, 1)];
        let _ = c.device.fixed_state();
        if let Ok((vertex, pixel, _)) = draw::shaders(&c) {
            opos_shader::check(&opos_sm3::join(&vertex, &pixel)).expect("joined");
            opos_shader::check(&pixel.front.shader).expect("a pixel shader");
            made += 1;
        }
    }
    assert!(made > 100, "{made}");
}
