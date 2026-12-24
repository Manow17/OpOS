//! Batches by hand, drawn from their bytes. Every batch is cut into packets by
//! the engine's model, which holds it to the manual's rules on the way.

mod common;
#[path = "common/batch.rs"]
mod batch;
#[path = "common/ram.rs"]
mod ram;
#[path = "common/surface.rs"]
mod surface;

use batch::*;
use common::*;
use opos_xe_eu::unit::Thread;
use opos_xe_isa::{Instr, Num, Opcode, Operand, decode};
use opos_xe_model::decode::{COPY, RENDER};
use opos_gputypes::Error;
use surface::{Image, image};

/// Of three corners in pixels: how much of each a point is.
fn weights([a, b, c]: [[f32; 2]; 3], x: f32, y: f32) -> [f32; 3] {
    let cross = |p: [f32; 2], q: [f32; 2]| (q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0]);
    let all = [cross(b, c), cross(c, a), cross(a, b)];
    let sum: f32 = all.iter().sum();
    all.map(|v| v / sum)
}

const CORNERS: [[f32; 2]; 3] = [[3.2, 5.1], [60.3, 11.4], [17.7, 58.9]];
const COLORS: [[f32; 4]; 3] = [[1.0, 0.0, 0.2, 1.0], [0.0, 1.0, 0.4, 0.5], [0.1, 0.3, 1.0, 0.0]];

/// A place in pixels before the division by `w`.
fn position([x, y]: [f32; 2], z: f32, w: f32) -> [f32; 4] {
    [(x / 32.0 - 1.0) * w, (1.0 - y / 32.0) * w, z * w, w]
}

fn triangle(w: [f32; 3]) -> Batch {
    let mut b = Batch::new();
    b.vertices(&[0, 1, 2].map(|n| [position(CORNERS[n], 0.5, w[n]), COLORS[n]]));
    b.pixel_shader(&smooth(8), &smooth(16), 1, 1);
    b
}

fn mixed(weights: [f32; 3]) -> [f32; 4] {
    core::array::from_fn(|c| (0..3).map(|n| weights[n] * COLORS[n][c]).sum())
}

#[test]
fn a_triangle() {
    let mut b = triangle([1.0; 3]);
    b.draw(false, [3, 0, 1, 0, 0]);
    b.picture().check(|x, y| {
        let w = weights(CORNERS, x, y);
        if w.iter().all(|w| *w >= 0.0) { mixed(w) } else { [0.0; 4] }
    });
}

/// What the triangle's formula says of a pixel, by the corners' `w`.
fn by_perspective(at: [f32; 2], w: [f32; 3]) -> Option<[f32; 3]> {
    let all = weights(CORNERS, at[0], at[1]);
    let over: [f32; 3] = core::array::from_fn(|n| all[n] / w[n]);
    let sum: f32 = over.iter().sum();
    all.iter().all(|w| *w >= 0.0).then(|| over.map(|v| v / sum))
}

#[test]
fn eight_and_sixteen_pixels_with_perspective() {
    let w = [1.0, 3.0, 2.0];
    let pictures = [1, 2, 3].map(|widths| {
        let mut b = triangle(w);
        b.pixel_shader(&smooth(8), &smooth(16), widths, 1);
        b.draw(false, [3, 0, 1, 0, 0]);
        b.picture()
    });
    pictures[0].check(|x, y| by_perspective([x, y], w).map_or([0.0; 4], mixed));
    assert!(pictures[0].0 == pictures[1].0 && pictures[1].0 == pictures[2].0);
    // Weights without perspective: the plane on the screen.
    let mut b = triangle(w);
    b.set(0x14, &[1 << 31 | 1 << 14]);
    b.draw(false, [3, 0, 1, 0, 0]);
    b.picture().check(|x, y| by_perspective([x, y], [1.0; 3]).map_or([0.0; 4], mixed));
}

/// A pixel in clip space, and a colour that is a number.
fn point(x: u32, y: u32, n: f32) -> [[f32; 4]; 2] {
    [position([x as f32 + 0.5, y as f32 + 0.5], 0.0, 1.0), [n / 255.0, 0.0, 0.0, 1.0]]
}

fn lit(p: &Picture) -> Vec<(u32, u32, u8)> {
    (0..SIDE * SIDE).map(|n| (n % SIDE, n / SIDE)).filter(|(x, y)| p.at(*x, *y) != [0; 4]).map(|(x, y)| (x, y, p.at(x, y)[0])).collect()
}

#[test]
fn points_by_instance() {
    let points: Vec<_> = (0..8).map(|n| point(4 * n + 1, n, n as f32 + 1.0)).collect();
    let draw = |rates: [Option<u32>; 2], call| {
        let mut b = Batch::new();
        b.vertices(&points);
        b.pixel_shader(&smooth(8), &[], 1, 1);
        b.set(0x4b, &[1]);
        b.instancing(0, rates[0]);
        b.instancing(1, rates[1]);
        b.draw(false, call);
        lit(&b.picture())
    };
    // Vertices 2 to 4.
    assert_eq!(draw([None; 2], [3, 2, 1, 0, 0]), [(9, 2, 3), (13, 3, 4), (17, 4, 5)]);
    // One an instance, from the fourth on.
    assert_eq!(draw([Some(1); 2], [1, 0, 2, 4, 0]), [(17, 4, 5), (21, 5, 6)]);
    // The colour changes with every second instance only, the start is not
    // divided.
    assert_eq!(draw([Some(1), Some(2)], [1, 0, 4, 1, 0]), [(5, 1, 2), (9, 2, 2), (13, 3, 3), (17, 4, 3)]);
    // Beyond the buffer all is zero: the corner of w = 0 is nowhere.
    assert_eq!(draw([None; 2], [4, 7, 1, 0, 0]), [(29, 7, 8)]);
}

/// Four corners of a square and more, two by two from the left.
fn ladder() -> Vec<[[f32; 4]; 2]> {
    (0..10).map(|n| [position([4.2 + 10.0 * (n / 2) as f32, if n % 2 == 0 { 8.2 } else { 30.2 }], 0.5, 1.0), [n as f32 * 20.0 / 255.0, 0.0, 0.0, 1.0]]).collect()
}

#[test]
fn indices_strips_and_flat_colours() {
    let draw = |topology: u32, indices: &[u16], provoking: u32, call| {
        let mut b = Batch::new();
        b.vertices(&ladder());
        b.pixel_shader(&smooth(8), &smooth(16), 3, 1);
        b.set(0x1f, &[1 << 29 | 1 << 28 | 1 << 22 | 1 << 11 | 1 << 5, 0, 1, !0, !0]);
        b.set(0x4b, &[topology]);
        b.state.insert(0x0c, vec![0x780c_0100, 0xffff]);
        b.set(0x13, &[128 << 12 | 1 << 1, 0, provoking << 29 | provoking << 25 | 1 << 11 | 8]);
        let bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        b.ram.put(INDICES, &bytes);
        b.set(0x0a, &[1 << 8, INDICES as u32, 0, bytes.len() as u32]);
        // Backs away: every triangle must show its front.
        b.set(0x50, &[1 << 26 | 3 << 16 | 1 << 1 | 1 | u32::from(topology == 5) << 21, 0, 0, 0]);
        b.draw(true, call);
        b.picture()
    };
    // The upper left and the lower right of a square, by their flat colours.
    let squares = |p: &Picture| [0, 1, 2, 3].map(|n| [p.at(6 + 10 * n, 10)[0], p.at(12 + 10 * n, 28)[0]]);
    // The strip's first triangle turns against the clock, a reversed strip's
    // counts as turning with it.
    let strip = [2, 0, 1, 2, 3, 4, 5, 0xffff, 6, 7, 8, 9];
    for topology in [5, 13] {
        let fronts = squares(&draw(topology, &strip, 0, [11, 1, 1, 0, 0]));
        assert_eq!(fronts, [[0, 20], [40, 60], [0, 0], [120, 140]]);
    }
    // The third corner's colour, and a base for the indices.
    let last = squares(&draw(13, &strip, 2, [7, 1, 1, 0, 2]));
    assert_eq!(last, [[0, 0], [80, 100], [120, 140], [0, 0]]);
    // A list: two corners left over are nothing.
    let list = squares(&draw(4, &[0, 2, 1, 1, 2, 3, 4, 5], 0, [8, 0, 1, 0, 0]));
    assert_eq!(list, [[0, 20], [0, 0], [0, 0], [0, 0]]);
    // A fan around the first.
    let fan = squares(&draw(6, &[0, 2, 3, 1], 1, [4, 0, 1, 0, 0]));
    assert_eq!(fan, [[40, 60], [0, 0], [0, 0], [0, 0]]);
}

/// The attribute's bits, as they lie in memory.
fn raw() -> Vec<Instr> {
    let mut all: Vec<Instr> = (0..4).map(|c| op(Opcode::Mov, 8, to(124 + c, Num::Ud, 1), &[one(4 + c / 2, c % 2 * 4 + 3, Num::Ud)])).collect();
    all.push(color(8));
    all
}

#[test]
fn numbers_the_hardware_makes() {
    let mut b = Batch::new();
    b.target(0, &target(RGBA32F), TARGET);
    b.vertices(&(0..4).map(|n| point(n, 3, 0.0)).collect::<Vec<_>>());
    b.instancing(0, Some(1));
    b.pixel_shader(&raw(), &[], 1, 1);
    b.set(0x1f, &[1 << 29 | 1 << 28 | 1 << 22 | 1 << 11 | 1 << 5, 0, 1, !0, !0]);
    b.set(0x4b, &[1]);
    // The colour's element: an integer 1, a vertex's number with the start,
    // an instance's without, and the first instance.
    b.set(0x09, &[element(0, RGBA32F, 0), ALL, element(0, RGBA32F, 16), 4 << 28 | 2 << 24 | 2 << 20 | 2 << 16]);
    b.set(0x4a, &[1 << 31 | 2 << 29 | 1 << 16 | 1 << 15 | 1 << 13 | 1]);
    b.set(0x56, &[1 << 31 | 3 << 29 | 1 << 28 | 1 << 16, 0]);
    b.state.insert(0x0c, vec![0x780c_0800, 0]);
    b.draw(false, [1, 9, 2, 1, 0]);
    let all = b.run().unwrap();
    let texel = |x: usize| all[0][(3 * 64 + x) * 16..][..16].as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect::<Vec<_>>();
    assert_eq!([texel(1), texel(2)], [[1, 9, 0, 1], [1, 9, 1, 1]]);
}

const TRIANGLE_2: [[f32; 2]; 3] = [[60.8, 50.2], [2.1, 40.7], [40.3, 2.6]];

#[test]
fn depth_and_stencil() {
    let mut b = triangle([1.0; 3]);
    let all = [0, 1, 2].map(|n| [position(CORNERS[n], 0.25, 1.0), COLORS[n]]);
    let second = [0, 1, 2].map(|n| [position(TRIANGLE_2[n], [0.0, 0.25, 0.5][n], 1.0), [1.0; 4]]);
    b.vertices(&[all, second].concat());
    let size = 63 << 17 | 63 << 1;
    b.set(0x05, &[1 << 29 | 1 << 28 | 1 << 24 | 255, DEPTH as u32, 0, size, 0, 0, SIDE / 4]);
    b.set(0x06, &[1 << 29 | 1 << 28 | 127, STENCIL as u32, 0, size, 0, 0, SIDE / 4]);
    for n in 0..0x4000 / 4 {
        b.ram.words(DEPTH + 4 * n, &[1f32.to_bits()]);
    }
    // Written where it passes, and 7 left beside it.
    let masks = 0xff << 24 | 0xff << 16;
    b.set(0x4e, &[2 << 23 | 2 << 5 | 0b1111, masks, 7 << 8]);
    b.draw(false, [3, 0, 1, 0, 0]);
    // Nearer, and only where there is no 7 yet; where only the depth fails
    // the stencil counts up.
    b.set(0x4e, &[5 << 26 | 6 << 8 | 2 << 5 | 0b1111, masks, 7 << 8]);
    b.draw(false, [3, 3, 1, 0, 0]);
    let p = b.picture();
    let far = |w: [f32; 3]| w[1] * 0.25 + w[2] * 0.5;
    p.check(|x, y| match (by_perspective([x, y], [1.0; 3]), weights(TRIANGLE_2, x, y).iter().all(|w| *w >= 0.0)) {
        (Some(w), _) => mixed(w),
        (None, true) => [1.0; 4],
        _ => [0.0; 4],
    });
    for (x, y) in (0..SIDE * SIDE).map(|n| (n % SIDE, n / SIDE)) {
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let two = weights(TRIANGLE_2, cx, cy);
        let (want, mark) = match (by_perspective([cx, cy], [1.0; 3]), two.iter().all(|w| *w >= 0.0)) {
            (Some(_), _) => (0.25, 7),
            (None, true) => (far(two), 0),
            _ => (1.0, 0),
        };
        let tiled = |x: u32, row: u32| u64::from((row / 32 * 2 + x / 128) * 4096 + x % 128 / 16 * 512 + row % 32 * 16 + x % 16);
        let depth = f32::from_bits(b.ram.word(DEPTH + tiled(x * 4, y)));
        assert!((depth - want).abs() < 1e-4, "{x} {y}: {depth} {want}");
        let at = surface::stencil(opos_xe_eu::state::surface::STENCIL, 128, x, y);
        assert_eq!(b.ram.get(STENCIL + at, 1), [mark], "{x} {y}");
    }
}

/// A rectangle by its lower right, lower left and upper left corner, with the
/// pixels' places over 64 as the attribute.
fn rectangle(b: &mut Batch, [x0, y0, x1, y1]: [f32; 4]) {
    b.vertices(&[[x1, y1], [x0, y1], [x0, y0]].map(|p| [position(p, 0.0, 1.0), [p[0] / 64.0, p[1] / 64.0, 0.0, 1.0]]));
    b.set(0x4b, &[15]);
}

const TEXEL: fn(u32, u32) -> [u32; 4] = |x, y| [x * 16, y * 16, 77, 255];

fn textured() -> Batch {
    let mut b = Batch::new();
    rectangle(&mut b, [8.0, 16.0, 40.0, 48.0]);
    let i = Image { format: RGBA8, tile: 0, size: [16, 16], pitch: 64, slice: 16, layers: 1, mips: 1 };
    b.target(1, &i, TEXTURE);
    (0..256).for_each(|n| b.ram.put(TEXTURE + n * 4, &TEXEL(n as u32 % 16, n as u32 / 16).map(|v| v as u8)));
    b.ram.words(DYNAMIC + SAMPLERS, &[0, 0, 0x1000, 2 << 6 | 2 << 3 | 2]);
    let mut code = [interpolate(10, 4, 0, 2, 0), interpolate(11, 4, 1, 2, 0)].concat();
    code.push(message(send(2, 8, Operand::whole(20), 4, [(10, 2), (0, 0)]), 1 << 17 | 0x18 << 12 | 1, 0, false));
    code.push(answered());
    code.extend((0..4).map(|c| op(Opcode::Mov, 8, to(124 + c, Num::F, 1), &[row(20 + c, Num::F)])));
    code.push(color(8));
    b.pixel_shader(&code, &[], 1, 1);
    b.draw(false, [3, 0, 1, 0, 0]);
    b
}

#[test]
fn a_texture_too_large_to_copy() {
    let mut b = textured();
    b.target(1, &Image { format: RGBA32F, tile: 0, size: [16384, 16384], pitch: 16384 * 16, slice: 16384, layers: 1, mips: 1 }, TEXTURE);
    assert_eq!(b.run().map(drop), Err(Error::Unsupported));
}

#[test]
fn a_rectangle_with_a_texture() {
    textured().picture().check(|x, y| {
        let inside = (8.0..40.0).contains(&x) && (16.0..48.0).contains(&y);
        if inside { TEXEL(x as u32 / 4, y as u32 / 4).map(|v| v as f32 / 255.0) } else { [0.0; 4] }
    });
}

#[test]
fn blending_masks_and_borders() {
    let mut b = Batch::new();
    rectangle(&mut b, [0.0, 0.0, 64.0, 64.0]);
    (0..SIDE * SIDE).for_each(|n| b.ram.put(TARGET + u64::from(n) * 4, &[51, 102, 153, 255]));
    // Half of the new one and a constant's part of the old one, the new alpha
    // alone; no blue.
    let factors = 3 << 26 | 7 << 21;
    let own = 1 << 13 | 0x11 << 8;
    b.blend(1 << 30, &[[1 << 31 | factors | own | 1, 3]]);
    b.blend_constant([0.5, 0.25, 1.0, 1.0]);
    b.set(0x4d, &[1 << 30 | 1 << 29 | 1 << 24 | 0x11 << 19 | 3 << 14 | 7 << 9 | 1 << 7]);
    b.pixel_shader(&plain([1.0, 0.0, 1.0, 0.5]), &[], 1, 0);
    b.scissor([10, 12, 50, 40]);
    b.set(0x100, &[0, 63 << 16 | 29, 0]);
    b.draw(false, [3, 0, 1, 0, 0]);
    b.picture().check(|x, y| {
        let inside = (10.0..30.0).contains(&x) && (12.0..40.0).contains(&y);
        if inside { [0.5 + 0.2 * 0.5, 0.4 * 0.25, 0.6, 0.5] } else { [0.2, 0.4, 0.6, 1.0] }
    });
    // An operation on the bits: the old ones where the new ones are set.
    b.blend(0, &[[0, 1 << 31 | 8 << 27]]);
    b.set(0x4d, &[1 << 30]);
    b.words.clear();
    b.bases();
    b.pixel_shader(&plain([1.0, 0.0, 240.0 / 255.0, 0.0]), &[], 1, 0);
    b.set(0x100, &[0, 63 << 16 | 63, 0]);
    b.scissor([0, 0, 5, 64]);
    b.draw(false, [3, 0, 1, 0, 0]);
    let p = b.picture();
    assert_eq!((p.at(4, 9), p.at(5, 9)), ([51, 0, 153 & 240, 0], [51, 102, 153, 255]));
}

/// The samples' places from the pixel's centre, in sixteenths.
const FOUR: [[i32; 2]; 4] = [[-2, -6], [6, -2], [-6, 2], [2, 6]];
const EIGHT: [[i32; 2]; 8] = [[1, -3], [-1, 3], [5, 1], [-3, -5], [-5, 5], [-7, -1], [3, 7], [7, -7]];
const TWO: [[i32; 2]; 2] = [[4, 4], [-4, -4]];

fn multisampled(b: &mut Batch, log: u32) -> &'static [[i32; 2]] {
    let byte = |[x, y]: [i32; 2]| ((x + 8) << 4 | (y + 8)) as u32;
    let word = |places: &[[i32; 2]]| places.iter().rev().fold(0, |w, p| w << 8 | byte(*p));
    b.set(0x11c, &[0, 0, 0, 0, word(&EIGHT[4..]), word(&EIGHT[..4]), word(&FOUR), 0x88 << 16 | word(&TWO)]);
    b.set(0x0d, &[log << 1]);
    let mut state = image(&target(RGBA8), TARGET);
    state[4] |= log << 3;
    b.ram.words(SURFACES, &state);
    [&TWO[..], &FOUR, &EIGHT][log as usize - 1]
}

/// The colour's message says that the thread is a sample's.
fn by_sample(mut code: Vec<Instr>) -> Vec<Instr> {
    let last = code.pop().unwrap();
    code.push(message(last, 1 << 13, 0, true));
    code
}

#[test]
fn samples_of_a_pixel() {
    for (log, widths, each) in [(1, 1, false), (2, 3, false), (3, 2, false), (1, 3, true), (2, 1, true), (2, 2, true), (3, 3, true)] {
        let mut b = triangle([1.0; 3]);
        let places = multisampled(&mut b, log);
        if each {
            b.pixel_shader(&by_sample(smooth(8)), &by_sample(smooth(16)), widths, 1);
            b.set(0x14, &[1 << 31 | 1 << 13]);
            b.set(0x4f, &[1 << 31 | 1 << 8 | 1 << 6]);
        } else {
            b.pixel_shader(&smooth(8), &smooth(16), widths, 1);
        }
        b.draw(false, [3, 0, 1, 0, 0]);
        let p = b.picture();
        let count = places.len() as u32;
        for n in 0..SIDE * SIDE * count {
            let (x, y, s) = (n / count % SIDE, n / count / SIDE, n % count);
            let centre = [x as f32 + 0.5, y as f32 + 0.5];
            let place = places[s as usize];
            let sample = [centre[0] + place[0] as f32 / 16.0, centre[1] + place[1] as f32 / 16.0];
            let parts = weights(CORNERS, sample[0], sample[1]);
            // So near an edge a corner's place, whole 1/256 of a pixel, decides.
            if parts.iter().any(|w| w.abs() < 1e-4) {
                continue;
            }
            let inside = parts.iter().all(|w| *w >= 0.0);
            let at = if each { sample } else { centre };
            let want = if inside { mixed(weights(CORNERS, at[0], at[1])) } else { [0.0; 4] };
            let got = p.sample(count, x, y, s);
            let near = got.iter().zip(want).all(|(g, w)| (f32::from(*g) - w.clamp(0.0, 1.0) * 255.0).abs() <= 1.0);
            assert!(near, "{log} {widths} {each}: {x} {y} {s}: {got:?} {want:?}");
        }
    }
    // The message without its mark, and the mark without need.
    let mut b = triangle([1.0; 3]);
    multisampled(&mut b, 2);
    b.set(0x4f, &[1 << 31 | 1 << 8 | 1 << 6]);
    b.draw(false, [3, 0, 1, 0, 0]);
    assert!(matches!(b.run(), Err(Error::Invalid(_))));
}

#[test]
fn pixels_killed() {
    let red = |code: &mut Vec<Instr>| {
        let mut cut = op(Opcode::Cmp, 8, null(Num::F), &[row(124, Num::F), float(0.5)]);
        cut.condition = Some((opos_xe_isa::test::LT, 0));
        let mut last = code.pop().unwrap();
        last.predicate = Some((0, false, 1));
        code.extend([cut, last]);
    };
    let mut code = smooth(8);
    red(&mut code);
    let mut b = triangle([1.0; 3]);
    b.pixel_shader(&code, &[], 1, 1);
    b.set(0x4f, &[1 << 31 | 1 << 28 | 1 << 8]);
    b.draw(false, [3, 0, 1, 0, 0]);
    b.picture().check(|x, y| by_perspective([x, y], [1.0; 3]).map(mixed).filter(|c| c[0] < 0.5).unwrap_or([0.0; 4]));
    // The state must say that it kills.
    b.words.clear();
    b.bases();
    b.set(0x4f, &[1 << 31 | 1 << 8]);
    b.draw(false, [3, 0, 1, 0, 0]);
    assert!(matches!(b.run(), Err(Error::Invalid(_))));
}

/// Two targets, the shader's colours in constants.
fn two_targets() -> Batch {
    let mut b = Batch::new();
    rectangle(&mut b, [0.0, 0.0, 64.0, 64.0]);
    b.target(1, &target(RGBA8), TARGET_2);
    b.ram.words(DYNAMIC + CONSTANTS, &[0.2f32, 0.4, 0.6, 0.8].map(f32::to_bits));
    b.ram.words(DYNAMIC + CONSTANTS + 64, &[1.0f32, 0.0, 0.2, 1.0].map(f32::to_bits));
    // Buffers 0 and 2, a register each, for the pixel shader alone.
    let at = (DYNAMIC + CONSTANTS) as u32;
    b.state.insert(0x6d, vec![0x786d_0f00, 0]);
    b.state.insert(0x6d00, vec![0x786d_1004, 5 << 16, at | 1, 0, (at + 64) | 1, 0]);
    let mut code: Vec<Instr> = (0..4).map(|c| op(Opcode::Mov, 8, to(100 + c, Num::F, 1), &[one(4, c, Num::F)])).collect();
    code.extend((0..4).map(|c| op(Opcode::Mov, 8, to(124 + c, Num::F, 1), &[one(5, c, Num::F)])));
    code.push(message(send(5, 8, null(Num::Ud), 0, [(100, 4), (0, 0)]), 0xc << 14 | 4 << 8 | 1, 1 << 12, false));
    code.push(color(8));
    b.pixel_shader(&code, &[], 1, 0);
    let flags = b.state[&0x20][6];
    b.state.get_mut(&0x20).unwrap()[6] = flags | 1 << 11;
    b
}

fn two_targets_drawn(b: &mut Batch) {
    b.draw(false, [3, 0, 1, 0, 0]);
    let all = b.run().unwrap();
    assert_eq!((all.len(), all[0].len()), (2, 64 * 64 * 4));
    // In the order of the targets' numbers.
    let texels: Vec<[u8; 4]> = all.iter().map(|p| p[400..404].try_into().unwrap()).collect();
    assert_eq!(texels, [[255, 0, 51, 255], [51, 102, 153, 204]]);
}

#[test]
fn constants_and_two_targets() {
    two_targets_drawn(&mut two_targets());
}

/// The rows of volume 9's table on page 522 that the test above has not.
#[test]
fn binding_tables_without_a_pool_and_at_256_bytes() {
    // No pool: from the surface states' start.
    let mut b = two_targets();
    b.wide_table(2);
    b.set(0x119, &[0; 3]);
    b.set(0x2a, &[(TABLES - SURFACES) as u32]);
    two_targets_drawn(&mut b);
    // GT_MODE's bit 10, with a pool that begins 768 bytes before the table:
    // the pointer's bits 15 to 5 stand for 18 to 8. The upper half names the
    // bits that are written.
    let aligned = |mode: &[u32]| {
        let mut b = two_targets();
        b.ram.words(TABLES + 0x1300, &[0, 64]);
        b.set(0x119, &[(TABLES + 0x1000) as u32 | 1 << 11, 0, 0x4000]);
        b.set(0x2a, &[0x300 >> 3]);
        mode.iter().for_each(|m| b.words.extend([0x1100_0001, 0x7008, *m]));
        b
    };
    two_targets_drawn(&mut aligned(&[1 << 26 | 1 << 10]));
    two_targets_drawn(&mut aligned(&[1 << 26 | 1 << 10, 1 << 16]));
    let drawn = |mut b: Batch| std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| two_targets_drawn(&mut b)));
    assert!(drawn(aligned(&[1 << 10])).is_err(), "a bit that its mask does not name");
}

fn dispatch(b: &mut Batch, code: &[Instr], [threads, constants]: [u32; 2], walker: [u32; 15]) {
    b.code(0, code);
    // Local memory of 1 KB, a barrier; a register for each, one for all.
    b.ram.words(DYNAMIC + DESCRIPTORS, &[0, 0, 0, SAMPLERS as u32, 0, 1 << 16, 1 << 21 | 1 << 16 | threads, 1]);
    b.flush();
    b.words.push(0x6904_0302);
    b.bases();
    b.words.extend(three(0x119, &[TABLES as u32 | 1 << 11, 0, 0x4000]));
    b.words.extend([0x7000_0007, 0, 0, 99 << 16 | 2 << 8, 0, 2 << 16 | 32, 0, 0, 0]);
    b.words.extend([0x7001_0002, 0, constants, CONSTANTS as u32]);
    b.words.extend([0x7002_0002, 0, 32, DESCRIPTORS as u32]);
    b.words.extend(walker);
    b.words.extend([0x7004_0000, 0]);
}

/// Each lane leaves a number, all wait, and each takes its opposite's.
fn meeting() -> Vec<Instr> {
    let ud = |n: u8, a: Operand, code: Opcode, b: Operand| op(code, 8, to(n, Num::Ud, 1), &[a, b]);
    let (local, shift) = (row(2, Num::Ud), imm(Num::Ud, 2));
    let group = |sub| one(0, sub, Num::Ud);
    let mut all = vec![
        // Its place in local memory, and 100 times the group's number of 3 a row.
        ud(10, local, Opcode::Shl, shift),
        ud(12, group(6), Opcode::Mul, imm(Num::Uw, 3)),
        ud(12, row(12, Num::Ud), Opcode::Add, group(1)),
        ud(13, row(12, Num::Ud), Opcode::Mul, imm(Num::Uw, 100)),
        ud(11, row(13, Num::Ud), Opcode::Add, local),
        message(send(12, 8, null(Num::Ud), 0, [(10, 1), (11, 1)]), 9 << 14 | 2 << 12 | 0b1110 << 8 | 254, 0, false),
        op(Opcode::Mov, 8, to(14, Num::Ud, 1), &[one(0, 2, Num::Ud)]),
        message(send(3, 1, null(Num::Ud), 0, [(14, 1), (0, 0)]), 4, 0, false),
        Instr { function: 14, ..op(Opcode::Sync, 1, Operand::NOTHING, &[]) },
        ud(15, minus(local), Opcode::Add, imm(Num::Ud, 15)),
        ud(15, row(15, Num::Ud), Opcode::Shl, shift),
        message(send(12, 8, Operand::whole(16), 1, [(15, 1), (0, 0)]), 1 << 14 | 2 << 12 | 0b1110 << 8 | 254, 0, false),
        // The constant for all is added; into the buffer by group and lane.
        answered(),
        ud(16, row(16, Num::Ud), Opcode::Add, one(1, 0, Num::Ud)),
        ud(17, row(12, Num::Ud), Opcode::Shl, imm(Num::Ud, 6)),
        ud(17, row(17, Num::Ud), Opcode::Add, row(10, Num::Ud)),
        message(send(12, 8, null(Num::Ud), 0, [(17, 1), (16, 1)]), 9 << 14 | 2 << 12 | 0b1110 << 8, 0, false),
        op(Opcode::Mov, 8, to(112, Num::Ud, 1), &[row(0, Num::Ud)]),
    ];
    let mut end = send(7, 8, null(Num::Ud), 0, [(112, 1), (0, 0)]);
    end.message.as_mut().unwrap().end = true;
    all.push(end);
    // The barrier's message has one lane, whatever runs.
    all.iter_mut().filter(|i| i.op == Opcode::Send && i.lanes == 1).for_each(|i| i.no_mask = true);
    all
}

/// Six groups of two threads, the last one with six lanes.
const WALKER: [u32; 15] = [0x7105_000d, 0, 0, 0, 1, 0, 0, 3, 0, 0, 2, 0, 1, 0x3f, !0];

fn compute() -> Batch {
    let b = Batch::empty();
    b.ram.words(SURFACES, &[4 << 29 | 0x1ff << 18, 0, 0x7f | 7 << 16, 0, 0, 0, 0, surface::SELECT, DATA as u32]);
    b.ram.words(TABLES, &[0]);
    // For all: 5. For each: its lanes' numbers.
    b.ram.words(DYNAMIC + CONSTANTS, &[5]);
    b.ram.words(DYNAMIC + CONSTANTS + 32, &core::array::from_fn::<u32, 16, _>(|n| n as u32));
    b
}

#[test]
fn groups_that_wait_for_each_other() {
    let mut b = compute();
    dispatch(&mut b, &meeting(), [2, 128], WALKER);
    assert_eq!(b.run().unwrap(), Vec::<Vec<u8>>::new());
    for group in 0..6 {
        for n in 0..16 {
            let got = b.ram.word(DATA + u64::from(group * 64 + n * 4));
            // Lanes 14 and 15 do not run: nobody writes, and theirs is what
            // local memory holds before anybody has.
            match n {
                0 | 1 => assert_ne!(got, group * 100 + 15 - n + 5),
                14 | 15 => assert_eq!(got, 0),
                _ => assert_eq!(got, group * 100 + 15 - n + 5, "{group} {n}"),
            }
        }
    }
    // A barrier the descriptor does not know, too few constants, no state.
    let mut b = compute();
    dispatch(&mut b, &meeting(), [2, 128], WALKER);
    b.ram.words(DYNAMIC + DESCRIPTORS + 24, &[1 << 16 | 2]);
    assert!(b.run().is_err());
    let mut b = compute();
    dispatch(&mut b, &meeting(), [2, 64], WALKER);
    assert!(b.run().is_err());
}

/// Linear pixels of four bytes, `tiled` in rows of 128 bytes a tile.
fn y_tile(x: u32, y: u32, pitch: u32) -> u64 {
    let u = x * 4;
    u64::from((y / 32 * (pitch / 128) + u / 128) * 4096 + u % 128 / 16 * 512 + y % 32 * 16 + u % 16)
}

fn number(x: u32, y: u32) -> u32 {
    y << 16 | x | 0x0a00_0b00
}

fn tiles() -> Batch {
    let mut b = Batch::empty();
    for (x, y) in (0..48 * 40).map(|n| (n % 48, n / 48)) {
        b.ram.words(DATA + u64::from(y * 256 + x * 4), &[number(x, y)]);
    }
    let pair = |x: u32, y: u32| y << 16 | x;
    // Linear to Y tiles, 256 bytes a row: at (5, 3) from (2, 1), and all of it
    // four rows and eight pixels farther by the offset.
    b.words.extend([0x5050_000a, 1 << 30 | 63, pair(5, 3), pair(35, 33), TARGET as u32, 0, pair(8, 4), pair(2, 1), 255, DATA as u32, 0, 0]);
    // Back to a linear one by the fast copy, sixteen bytes at a time.
    b.words.extend([0x5080_0008 | 2 << 20, 3 << 24 | 512, pair(4, 0), pair(36, 32), TARGET_2 as u32, 0, pair(12, 7), 64, TARGET as u32, 0]);
    // A colour over some of it.
    b.words.extend([0x5110_0009, 1 << 30 | 63, pair(40, 40), pair(42, 41), TARGET as u32, 0, 0, 0x1234_5678, 0, 0, 0]);
    b.words.extend([0x1300_4003, DATA as u32 - 64, 0, 77, 0]);
    b
}

#[test]
fn copies_from_tile_to_tile() {
    let b = tiles();
    b.copies().unwrap();
    for (x, y) in (0..64 * 64).map(|n| (n % 64, n / 64)) {
        let inside = (13..43).contains(&x) && (7..37).contains(&y);
        let want = match (x, y) {
            (40 | 41, 40) => 0x1234_5678,
            _ if inside => number(x - 11, y - 6),
            _ => 0,
        };
        assert_eq!(b.ram.word(TARGET + y_tile(x, y, 256)), want, "{x} {y}");
    }
    for (x, y) in [(5, 0), (34, 29), (20, 20)] {
        assert_eq!(b.ram.word(TARGET_2 + u64::from(y * 512 + x * 4)), number(x + 8 - 11, y + 7 - 6), "{x} {y}");
    }
    assert_eq!((b.ram.word(TARGET_2), b.ram.word(DATA - 64)), (0, 77));
}

fn numbers() -> Batch {
    let mut b = triangle([1.0; 3]);
    let at = DATA as u32;
    // GPR 0 = 40, GPR 1 = 3; 2 = 0 - 1, 3 = 0 + 1; the carry of 0 - 1 in 4.
    b.words.extend([0x1100_0007, 0x2600, 40, 0x2604, 0, 0x2608, 3, 0x260c, 0]);
    let alu = |op: u32, a: u32, b: u32| op << 20 | a << 10 | b;
    let sum = |op, to| [alu(0x80, 0x20, 0), alu(0x80, 0x21, 1), alu(op, 0, 0), alu(0x180, to, 0x31)];
    b.words.push(0x0d00_0008);
    b.words.extend(sum(0x101, 2));
    b.words.extend(sum(0x100, 3));
    b.words.push(alu(0x180, 4, 0x33));
    b.words.extend([0x0d00_0003, alu(0x80, 0x20, 1), alu(0x480, 0x21, 0), alu(0x104, 0, 0), alu(0x180, 5, 0x31)]);
    [0x2610, 0x2618, 0x2620, 0x2628, 0x262c].iter().zip(0..).for_each(|(r, n)| b.words.extend([0x1200_0002, *r, at + 4 * n, 0]));
    // Memory to memory, atomically, and back into a register.
    b.words.extend([0x1000_0002, at + 32, 0, 100]);
    b.words.extend([0x17c4_0709 & !(1 << 22) & !0xff | 9, at + 32, 0, 11, 0, 0, 0, 0, 0, 0, 0]);
    b.words.extend([0x1700_0003, at + 36, 0, at + 32, 0]);
    // Waits for what is there.
    b.words.extend([0x0e00_c003, 111, at + 36, 0, 0]);
    // A draw by numbers from the registers: three vertices, once.
    b.words.extend([0x1100_0009, 0x2430, 0, 0x2434, 3, 0x2438, 1, 0x243c, 0, 0x2440, 0]);
    b.draw(false, [0; 5]);
    let head = b.words.len() - 7;
    b.words[head] |= 1 << 10;
    // How many samples passed, and the time after.
    b.words.extend([0x7a00_0004, 1 << 13, 0, 0, 0, 0]);
    b.words.extend([0x7a00_0004, 1 << 13 | 2 << 14, at + 40, 0, 0, 0]);
    b.words.extend([0x7a00_0004, 1 << 20 | 3 << 14, at + 48, 0, 0, 0]);
    // Equal sources make the predicate, and a draw without it is none.
    b.words.extend([0x0600_0000 | 3 << 6 | 2]);
    b.words.extend([0x7b00_0105, 0, 3, 0, 1, 0, 0]);
    b
}

#[test]
fn the_streamers_numbers() {
    let b = numbers();
    let p = b.picture();
    let covered = lit(&p).len() as u32;
    let w = |n: u64| b.ram.word(DATA + 4 * n);
    assert_eq!([w(0), w(1), w(2), w(3), w(4)], [37, 43, 0, !(3 ^ 40), !0]);
    assert_eq!([w(8), w(9), w(10), w(11)], [111, 111, covered, 0]);
    assert!(w(12) > 0);
}

#[test]
fn what_a_batch_forgets_shows() {
    // The state of a batch before is not there.
    for kind in [0x10, 0x12, 0x13, 0x14, 0x1f, 0x20, 0x21, 0x23, 0x24, 0x30, 0x4b, 0x4d, 0x4e, 0x4f, 0x50, 0x6d, 0x100, 0x09, 0x0d] {
        let mut b = triangle([1.0; 3]);
        b.state.remove(&kind);
        b.draw(false, [3, 0, 1, 0, 0]);
        let packets = b.cut(RENDER);
        let error = opos_xe_eu::replay(&packets, &b.ram, &Threads(2));
        assert!(matches!(error, Err(Error::Invalid(_))), "{kind:#x}: {:?}", error.map(|_| ()));
    }
    // A picture that is copied before it is flushed is the old one.
    let copy = |flush: u32| {
        let mut b = triangle([1.0; 3]);
        b.draw(false, [3, 0, 1, 0, 0]);
        b.words.extend([0x7a00_0004, 1 << 20 | flush, 0, 0, 0, 0]);
        let from = TARGET as u32 + y_tile(27, 25, 256) as u32;
        b.words.extend([0x1700_0003, DATA as u32, 0, from, 0]);
        let p = opos_xe_eu::replay(&b.cut(RENDER), &b.ram, &Threads(2)).unwrap().remove(0);
        let at = (25 * SIDE + 27) as usize * 4;
        (b.ram.word(DATA), u32::from_le_bytes(p[at..at + 4].try_into().unwrap()))
    };
    let (seen, drawn) = copy(1 << 12);
    assert!(seen == drawn && seen != 0);
    // Without a flush, with the depths' alone, and with the depth stall that
    // keeps the colours back (9:44).
    for flush in [0, 1 << 13 | 1, 1 << 13 | 1 << 12] {
        assert_eq!(copy(flush).0, 0, "{flush:#x}");
    }
}

/// Corners go to the rasterizer as they are only within the guard band: what is
/// seen lies in it, and it lies in the rasterizer's numbers (9:209).
#[test]
fn a_guard_band_around_what_is_seen() {
    let drawn = |tests: u32, band: [f32; 4]| {
        let mut b = triangle([1.0; 3]);
        b.set(0x12, &[1 << 10, 1 << 31 | tests, 0]);
        b.ram.words(DYNAMIC + VIEWPORT + 32, &band.map(f32::to_bits));
        b.draw(false, [3, 0, 1, 0, 0]);
        opos_xe_eu::replay(&b.cut(RENDER), &b.ram, &Threads(2)).map(drop)
    };
    const BOTH: u32 = 1 << 28 | 1 << 26;
    // 32 pixels to each side of 32: the band ends at 32,768 pixels.
    const MOST: [f32; 4] = [-1025.0, 1022.9, -1022.9, 1025.0];
    assert_eq!(drawn(BOTH, MOST), Ok(()));
    assert_eq!(drawn(1 << 28, [0.0; 4]), Ok(()));
    for n in 0..4 {
        for wrong in [MOST[n] * 1.01, MOST[n].signum() * 0.9] {
            let mut band = MOST;
            band[n] = wrong;
            assert!(matches!(drawn(BOTH, band), Err(Error::Invalid(_))), "{band:?}");
        }
    }
    assert!(matches!(drawn(0, MOST), Err(Error::Invalid(_))));
}

/// Position from the first element; the second one's numbers are the layer, the
/// viewport and two distances.
fn header_shader() -> Vec<Instr> {
    let mov = |to_reg: u8, from: Operand| op(Opcode::Mov, 8, to(to_reg, Num::Ud, 1), &[from]);
    let mut all: Vec<Instr> = [0, 3].map(|n| mov(100 + n, imm(Num::Ud, 0))).into();
    all.extend([(101, 6), (102, 7), (104, 2), (105, 3), (106, 4), (107, 5)].map(|(t, f)| mov(t, row(f, Num::Ud))));
    all.push(message(send(6, 8, null(Num::Ud), 0, [(1, 1), (100, 8)]), 1 << 19 | 7, 0, false));
    all.push(mov(119, row(1, Num::Ud)));
    all.extend((0..4).map(|n| mov(120 + n, row(8 + n % 2, Num::Ud))));
    all.push(message(send(6, 8, null(Num::Ud), 0, [(119, 1), (120, 4)]), 1 << 19 | 2 << 4 | 7, 0, true));
    all
}

#[test]
fn layers_viewports_and_distances() {
    let mut b = Batch::new();
    let number = f32::from_bits;
    let at = |x: f32| position([x, 8.5], 0.0, 1.0);
    // The last two are cut away by a distance each; the fourth is not, since
    // nobody asks for the one that is negative there.
    b.vertices(&[
        [at(4.5), [number(0), number(0), 1.0, 1.0]],
        [at(8.5), [number(1), number(0), 1.0, 1.0]],
        [at(12.5), [number(1), number(1), 1.0, 1.0]],
        [at(16.5), [number(0), number(5), 1.0, 1.0]],
        [at(20.5), [number(0), number(0), -1.0, 1.0]],
        [at(24.5), [number(0), number(0), 1.0, -1.0]],
    ]);
    b.vertex_shader(&header_shader(), 2);
    b.state.get_mut(&0x10).unwrap()[8] = 1 << 21 | 1 << 16 | 1 << 8 | 2;
    b.pixel_shader(&plain([1.0; 4]), &[], 1, 0);
    b.set(0x4b, &[1]);
    let i = Image { layers: 2, ..target(RGBA8) };
    b.target(0, &i, TARGET);
    // A second viewport, half as wide and twenty pixels lower.
    let f = f32::to_bits;
    b.ram.words(DYNAMIC + 0x800, &[f(32.0), f(-32.0), f(1.0), f(32.0), f(32.0), 0, 0, 0, f(-2.0), f(2.0), f(-2.0), f(2.0), 0, f(63.0), 0, f(63.0)]);
    b.ram.words(DYNAMIC + 0x840, &[f(16.0), f(-32.0), f(1.0), f(16.0), f(52.0), 0, 0, 0, f(-2.0), f(2.0), f(-2.0), f(2.0), 0, f(63.0), 0, f(63.0)]);
    b.ram.words(DYNAMIC + 0x880, &[0, f(1.0), 0, f(1.0)]);
    b.ram.words(DYNAMIC + 0x8a0, &[0, 63 << 16 | 63, 0, 63 << 16 | 63]);
    b.set(0x21, &[0x800]);
    b.set(0x23, &[0x880]);
    b.set(0x0f, &[0x8a0]);
    b.set(0x12, &[1 << 10, 1 << 31 | 1 << 28, 1]);
    b.draw(false, [6, 0, 1, 0, 0]);
    let all = b.run().unwrap().remove(0);
    let lit: Vec<usize> = all.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| **p != [0; 4]).map(|(n, _)| n).collect();
    let place = |layer: usize, x: usize, y: usize| (layer * 64 + y) * 64 + x;
    // A viewport that is not there is the first.
    assert_eq!(lit, [place(0, 4, 8), place(0, 16, 8), place(1, 8, 8), place(1, 6, 28)]);
}

#[test]
fn fronts_backs_and_two_colours() {
    // The corners go round with the clock.
    let drawn = |raster: u32| {
        let mut b = triangle([1.0; 3]);
        b.set(0x50, &[1 << 26 | 1 << 1 | 1 | raster, 0, 0, 0]);
        b.draw(false, [3, 0, 1, 0, 0]);
        !lit(&b.picture()).is_empty()
    };
    let (none, front, back, both, against) = (1 << 16, 2 << 16, 3 << 16, 0, 1 << 21);
    let seen = [none, front, back, both, front | against, back | against].map(drawn);
    let turned = seen[1];
    assert_eq!(seen, [true, turned, !turned, false, !turned, turned]);
    let cross = |[a, b, c]: [[f32; 2]; 3]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    // On a screen whose rows go down a positive area is with the clock.
    assert_eq!(turned, cross(CORNERS) < 0.0);

    // The old colour times the shader's second one, and the first added.
    let mut b = Batch::new();
    rectangle(&mut b, [0.0, 0.0, 64.0, 64.0]);
    (0..SIDE * SIDE).for_each(|n| b.ram.put(TARGET + u64::from(n) * 4, &[200, 100, 40, 255]));
    let colors = [0.1, 0.2, 0.3, 0.0, 0.5, 0.25, 0.0, 1.0];
    let mut code: Vec<Instr> = colors.iter().zip(120..).map(|(v, n)| op(Opcode::Mov, 8, to(n, Num::F, 1), &[float(*v)])).collect();
    code.push(message(send(5, 8, null(Num::Ud), 0, [(120, 8), (0, 0)]), 0xc << 14 | 1 << 12 | 2 << 8, 0, true));
    b.pixel_shader(&code, &[], 1, 0);
    b.blend(0, &[[1 << 31 | 1 << 26 | 9 << 21, 3]]);
    b.set(0x4d, &[1 << 30 | 1 << 29 | 1 << 24 | 9 << 19 | 1 << 14 | 9 << 9]);
    b.draw(false, [3, 0, 1, 0, 0]);
    b.picture().check(|_, _| [0.1 + 0.5 * 200.0 / 255.0, 0.2 + 0.25 * 100.0 / 255.0, 0.3, 1.0]);
}

#[test]
fn a_depth_from_the_shader_and_a_bias() {
    let word = |format: u32, raster: [u32; 4], extra: u32, code: Vec<Instr>| {
        let mut b = Batch::new();
        rectangle(&mut b, [0.0, 0.0, 64.0, 64.0]);
        b.set(0x05, &[1 << 29 | 1 << 28 | format << 24 | 255, DEPTH as u32, 0, 63 << 17 | 63 << 1, 0, 0, SIDE / 4]);
        b.set(0x4e, &[0b11, 0, 0]);
        // The viewport puts 0 at 0.5, and depths stay behind that.
        b.ram.words(DYNAMIC + 8, &[0.5f32.to_bits()]);
        b.ram.words(DYNAMIC + 20, &[0.5f32.to_bits()]);
        b.ram.words(DYNAMIC + 0x40, &[0.5f32.to_bits()]);
        b.pixel_shader(&code, &[], 1, 0);
        b.set(0x4f, &[1 << 31 | extra]);
        b.set(0x50, &raster);
        b.draw(false, [3, 0, 1, 0, 0]);
        b.run().unwrap();
        b.ram.word(DEPTH + 0x230)
    };
    let drawn = |raster, extra, code| f32::from_bits(word(1, raster, extra, code));
    let raster = 1 << 26 | 1 << 16 | 1 << 1 | 1;
    assert_eq!(drawn([raster, 0, 0, 0], 0, plain([1.0; 4])), 0.5);
    // The constant counts in units of the depth's last place, 2^-24 here; the
    // slope is none on what faces the eye.
    let bias = drawn([raster | 1 << 9, 1000f32.to_bits(), 5f32.to_bits(), 0], 0, plain([1.0; 4]));
    assert_eq!(bias, 0.5 + 1000.0 / 16777216.0);
    // In 16 bits its unit is their smallest step.
    let narrow = word(5, [raster | 1 << 9, 1000f32.to_bits(), 0, 0], 0, plain([1.0; 4])) & 0xffff;
    assert!(matches!(narrow, 33767 | 33768), "{narrow}");
    // The depth is behind the colours.
    let mut code: Vec<Instr> = (123..127).map(|n| op(Opcode::Mov, 8, to(n, Num::F, 1), &[float(1.0)])).collect();
    code.push(op(Opcode::Mov, 8, to(127, Num::F, 1), &[float(0.625)]));
    code.push(message(send(5, 8, null(Num::Ud), 0, [(123, 5), (0, 0)]), 0xc << 14 | 1 << 12 | 4 << 8, 0, true));
    assert_eq!(drawn([raster, 0, 0, 0], 1 << 26, code), 0.625);
}

#[test]
fn a_target_nobody_writes() {
    let drawn = |disabled: u32, writeable: u32| {
        let mut b = triangle([1.0; 3]);
        b.blend(0, &[[disabled, 3]]);
        b.set(0x4d, &[writeable << 30]);
        b.draw(false, [3, 0, 1, 0, 0]);
        b.run().map(|all| all[0].iter().any(|v| *v != 0))
    };
    assert_eq!(drawn(0b1111, 0), Ok(false));
    assert_eq!(drawn(0b0111, 1), Ok(true));
    assert!(matches!(drawn(0b0111, 0), Err(Error::Invalid(_))));
}

#[test]
fn elements_without_a_buffer() {
    let drawn = |second: u32| {
        let mut b = Batch::new();
        b.vertices(&[]);
        b.pixel_shader(&plain([1.0; 4]), &[], 1, 0);
        b.set(0x4b, &[1]);
        // The middle of the picture and ones, from buffers that are not set.
        b.set(0x09, &[element(3, 0, 0), 0x2223_0000, element(4, RGBA32F, 0), second]);
        b.state.remove(&0x08);
        b.draw(false, [1, 0, 1, 0, 0]);
        b.run().map(|all| all[0].as_chunks::<4>().0.iter().filter(|p| **p == [255; 4]).count())
    };
    assert_eq!(drawn(0x3333_0000), Ok(1));
    assert!(matches!(drawn(0x1333_0000), Err(Error::Invalid(_))));
}

fn samples() -> Batch {
    let mut b = triangle([1.0, 3.0, 2.0]);
    multisampled(&mut b, 2);
    b.pixel_shader(&smooth(8), &smooth(16), 3, 1);
    b.draw(false, [3, 0, 1, 0, 0]);
    b
}

fn groups() -> Batch {
    let mut b = compute();
    dispatch(&mut b, &meeting(), [2, 128], WALKER);
    b
}

/// Turns up to three bits of a batch, or of what it reads, and runs it; how
/// many of `rounds` are errors.
fn damaged(make: fn() -> Batch, engine: u8, rounds: u64) -> u64 {
    let mut dice = Dice(24);
    let mut turned = |word: u32| word ^ 1 << dice.below(32);
    let mut dice = Dice(42);
    let mut errors = 0;
    for _ in 0..rounds {
        let mut b = make();
        // A turned bit can make many thousand instances of one.
        b.scissor([24, 24, 32, 32]);
        let mut packets = b.cut(engine);
        for _ in 0..=dice.below(3) {
            let at = match dice.below(3) {
                0 => {
                    let p = dice.below(packets.len());
                    let n = dice.below(packets[p].words.len());
                    packets[p].words[n] = turned(packets[p].words[n]);
                    continue;
                }
                1 => [SURFACES, SURFACES + 32, DYNAMIC, DYNAMIC + BLEND, DYNAMIC + SAMPLERS, DYNAMIC + DESCRIPTORS][dice.below(6)] + dice.below(8) as u64 * 4,
                _ => CODE + [0, 0x4000, 0x6000][dice.below(3)] + dice.below(80) as u64 * 4,
            };
            b.ram.words(at, &[turned(b.ram.word(at))]);
        }
        errors += u64::from(opos_xe_eu::replay(&packets, &b.ram, &Threads(2)).is_err());
    }
    errors
}

/// The check 24-over-decode: a batch and its shaders with bits turned are
/// errors or other pictures, and never the end of the program.
#[test]
#[ignore = "waits: 16, 19"]
fn batches_with_turned_bits() {
    let kinds: [(fn() -> Batch, u8); 5] = [(samples, RENDER), (textured, RENDER), (groups, RENDER), (tiles, COPY), (numbers, RENDER)];
    let count = if cfg!(debug_assertions) { 100 } else { 400 };
    let errors: Vec<u64> = std::thread::scope(|s| {
        let runs = kinds.map(|(make, engine)| s.spawn(move || damaged(make, engine, count)));
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    });
    assert!(errors.iter().all(|e| (count / 20..count).contains(e)), "{errors:?} errors of {count} each");
}

/// The check 24-over-decode: any instructions at all.
#[test]
#[ignore = "waits: 16, 19"]
fn instructions_with_turned_bits() {
    let forms: Vec<u128> = opos_xe_isa::forms().iter().map(|f| u128::from_le_bytes(opos_xe_isa::encode(f).unwrap())).collect();
    let mut dice = Dice(0x24);
    let mut errors = 0;
    let count = if cfg!(debug_assertions) { 10_000 } else { 100_000 };
    for _ in 0..count {
        let code: Vec<[u8; 16]> = (0..8)
            .map(|_| match dice.below(8) {
                0 => (u128::from(dice.next()) << 64 | u128::from(dice.next())).to_le_bytes(),
                1 => (forms[dice.below(forms.len())] ^ 1 << dice.below(128)).to_le_bytes(),
                _ => forms[dice.below(forms.len())].to_le_bytes(),
            })
            .collect();
        let mut registers = fresh();
        registers.as_flattened_mut().iter_mut().for_each(|b| *b = dice.next() as u8);
        let lanes = dice.next() as u32;
        let mut thread = Thread::new(0, lanes);
        // Loops need not run for long.
        thread.left = 2000;
        let read = |at: u32| code.get(at as usize / 16).map_or(Err(Error::Lost), decode);
        errors += usize::from(thread.run(&read, &mut registers, &mut |_, _, _, _| Ok(())).is_err());
    }
    assert!(errors > count / 2, "{errors}");
}
