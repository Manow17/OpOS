//! The compositor's shaders.
//!
//! They repeat the CPU renderer's arithmetic: channels are whole numbers
//! from 0 to 255, held in f32s, which are exact as far as is needed here,
//! and each step rounds where the CPU's does. Blending (one, one minus the
//! source's alpha, into 8 bits) then rounds like `opos_gfx::pixel::over`. So
//! an adapter that computes as it should gives the CPU's picture, but for a
//! shadow's alpha, which may round the other way.

use crate::pen::{E, Pen};
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_shader::{Shader, Stage};

/// Where the shaders find what they draw, in the root.
pub mod root {
    /// The rectangle, in clip coordinates: left, top, right, bottom (f32).
    pub const RECT: u32 = 0;
    /// The view of the layer's picture.
    pub const PICTURE: u32 = 4;
    /// The layer on the screen: its top left corner and its size.
    pub const PLACE: u32 = 6;
    pub const SIZE: u32 = 8;
    /// 0 to 255 (f32).
    pub const OPACITY: u32 = 10;
    /// The round corners' radius, and their table's address.
    pub const RADIUS: u32 = 11;
    pub const CORNER: u32 = 12;
    /// A colour's red, green, blue and alpha, 0 to 255 (f32).
    pub const COLOR: u32 = 14;
    /// How large the picture is that is drawn scaled.
    pub const FROM: u32 = 18;
    /// The first and the last half pixel there are of what is behind the
    /// glass.
    pub const HALF: u32 = 20;
    pub const LAST: u32 = 22;
    /// A shadow's shape and its hole: left, top, right, bottom, in the
    /// layer; the hole's corners' radius and table.
    pub const SHAPE: u32 = 24;
    pub const HOLE: u32 = 28;
    pub const HOLE_RADIUS: u32 = 32;
    pub const HOLE_CORNER: u32 = 34;
    /// Its darkest alpha (f32), how far it reaches, the side of its corner's
    /// square, and its table.
    pub const ALPHA: u32 = 36;
    pub const REACH: u32 = 37;
    pub const SIDE: u32 = 38;
    pub const SHADOW: u32 = 40;
    /// The pixels that glass and the blur's steps read from memory: their
    /// address, and how many make a row.
    pub const PIXELS: u32 = 42;
    pub const ROW: u32 = 5;
    /// For the blur's steps: the last column and row of the picture that is
    /// halved, or the last place where a line's weights can begin and the
    /// line's last; the last of the lines; the weights' table.
    pub const END: u32 = 44;
    pub const WEIGHTS: u32 = 46;
    pub const LAST_LINE: u32 = 48;
    /// The rectangle on the screen whose corners are round, the layer's own
    /// or its clip: its top left corner and its size.
    pub const ROUND: u32 = 49;
    pub const ROUND_SIZE: u32 = 51;
    pub const WORDS: usize = 53;
}

/// What a layer's pixels are before opacity and corners.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Color,
    Picture,
    /// A picture drawn in another size than its own.
    Scaled,
    Shadow,
}

/// Which way a pass of the blur runs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Way {
    Across,
    Down,
}

/// A pixel shader.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Paint {
    /// A layer, over what is behind it blurred where `glass` says so;
    /// `plain`: without its opacity and corners.
    Layer { kind: Kind, glass: bool, plain: bool },
    /// The average of four pixels.
    Halve,
    /// Three boxes of this radius, as one sum of weights.
    Blur(Way, u32),
}

impl Paint {
    pub fn shader(self) -> Result<Shader, Error> {
        let pen = Pen::new(Stage::Pixel);
        match self {
            Paint::Layer { kind, glass, plain } => layer(&pen, kind, glass, plain),
            Paint::Halve => halve(&pen),
            Paint::Blur(way, radius) => blur(&pen, way, radius),
        }
        pen.finish()
    }
}

/// All of them, as `radius` needs them.
pub fn all(radius: u32) -> Vec<Paint> {
    let kinds = [Kind::Color, Kind::Picture, Kind::Scaled, Kind::Shadow];
    let layers = kinds.into_iter().flat_map(|kind| [(false, true), (false, false), (true, true), (true, false)].map(|(glass, plain)| Paint::Layer { kind, glass, plain }));
    layers.chain([Paint::Halve, Paint::Blur(Way::Across, radius), Paint::Blur(Way::Down, radius)]).collect()
}

/// The corners of the root's rectangle, as a strip of two triangles.
pub fn vertex() -> Result<Shader, Error> {
    let pen = Pen::new(Stage::Vertex);
    {
        let id = pen.vertex();
        let [left, top, right, bottom] = [0, 1, 2, 3].map(|i| pen.root_f(root::RECT + i));
        let on = |bit| id.and(pen.i(bit)).eq(pen.i(0));
        pen.position([on(1).select(left, right), on(2).select(top, bottom), pen.f(0.0), pen.f(1.0)]);
    }
    pen.finish()
}

/// Two neighbouring words of the root.
fn pair(pen: &Pen, word: u32) -> [E<'_>; 2] {
    [pen.root(word), pen.root(word + 1)]
}

/// A colour of 0 to 255 as the target takes it.
fn give(pen: &Pen, rgba: [E; 4]) {
    let unit = pen.f(1.0 / 255.0);
    pen.color(rgba.map(|c| c * unit));
}

/// A texel's channels, 0 to 255.
fn channels<'p>(pen: &'p Pen, word: u32, x: E<'p>, y: E<'p>) -> [E<'p>; 4] {
    let most = pen.f(255.0);
    pen.texel(word, x, y).map(|c| (c * most).round())
}

/// The channels of a pixel in memory, 0 to 255: red, green, blue and alpha.
/// It has to be there also for the pixels beside a rectangle's edges, which
/// are shaded in fours: a texture has an edge, memory a fault.
fn unpacked<'p>(pen: &'p Pen, x: E<'p>, y: E<'p>) -> [E<'p>; 4] {
    let p = pen.whole(root::PIXELS, y * pen.root(root::ROW) + x);
    [16, 8, 0, 24].map(|shift| p.shr(shift).and(pen.i(0xFF)))
}

/// `a b / 255`, rounded (`opos_gfx::pixel::div255`; there are no ties).
fn times<'p>(pen: &'p Pen, a: E<'p>, b: E<'p>) -> E<'p> {
    (a * b * pen.f(1.0 / 255.0)).round()
}

/// How much of a pixel lies in a rectangle with round corners, 0 to 255:
/// `at` counts from its top left corner.
fn cover<'p>(pen: &'p Pen, at: [E<'p>; 2], size: [E<'p>; 2], radius: E<'p>, table: u32) -> E<'p> {
    let one = pen.i(1);
    // From the nearer edge.
    let [i, j] = [0, 1].map(|n| at[n].min(size[n] - one - at[n]));
    // The number after the corner's is 255. (Pixels outside, which only
    // help their neighbours, must not read outside the table either.)
    let rest = radius * radius;
    let corner = i.max(j).lt(radius).select(j * radius + i, rest);
    pen.table(table, pen.i(0).le(i.min(j)).select(corner, rest))
}

fn layer(pen: &Pen, kind: Kind, glass: bool, plain: bool) {
    let [x, y] = pen.pixel();
    let [left, top] = pair(pen, root::PLACE);
    let (at, size) = ([x - left, y - top], pair(pen, root::SIZE));
    let mut c = match kind {
        Kind::Color => [0, 1, 2, 3].map(|i| pen.root_f(root::COLOR + i)),
        Kind::Picture => channels(pen, root::PICTURE, at[0], at[1]),
        Kind::Scaled => scaled(pen, at, size),
        Kind::Shadow => {
            let zero = pen.f(0.0);
            [zero, zero, zero, shadow(pen, at)]
        }
    };
    let most = pen.f(255.0);
    if glass {
        let (behind, through) = (behind(pen, x, y), most - c[3]);
        c = [0, 1, 2, 3].map(|i| (c[i] + times(pen, behind[i], through)).min(most));
    }
    if plain {
        return give(pen, c);
    }
    let [left, top] = pair(pen, root::ROUND);
    let k = times(pen, pen.root_f(root::OPACITY), cover(pen, [x - left, y - top], pair(pen, root::ROUND_SIZE), pen.root(root::RADIUS), root::CORNER));
    give(pen, c.map(|c| times(pen, c, k)));
}

/// Between two pixels: `f` 256ths of the second (`opos_gfx::pixel::lerp`).
fn lerp<'p>(pen: &'p Pen, a: [E<'p>; 4], b: [E<'p>; 4], f: E<'p>) -> [E<'p>; 4] {
    let first = pen.f(256.0) - f;
    [0, 1, 2, 3].map(|i| ((a[i] * first + b[i] * f) * pen.f(1.0 / 256.0) + pen.f(0.5)).floor())
}

/// The picture in the layer's size (`opos_gfx::scene::sample_at`).
fn scaled<'p>(pen: &'p Pen, at: [E<'p>; 2], size: [E<'p>; 2]) -> [E<'p>; 4] {
    let (zero, one, from) = (pen.i(0), pen.i(1), pair(pen, root::FROM));
    let [(x0, x1, fx), (y0, y1, fy)] = [0, 1].map(|n| {
        // (2 at + 1) from / size - 1, halved, in 65536ths. The quotient is
        // taken in two steps, as the product does not fit 32 bits.
        let [whole, rest] = ((at[n].shl(1) + one) * from[n]).div_rem(size[n]);
        let u = whole.shl(15) + rest.shl(15).div_rem(size[n])[0] - pen.i(32768);
        let last = from[n] - one;
        let u = u.clamp(zero, last.shl(16));
        let a = u.shr(16);
        (a, (a + one).min(last), u.shr(8).and(pen.i(255)).float())
    });
    let row = |y| lerp(pen, channels(pen, root::PICTURE, x0, y), channels(pen, root::PICTURE, x1, y), fx);
    let (upper, lower) = (row(y0), row(y1));
    lerp(pen, upper, lower, fy)
}

/// What is behind the glass, blurred: between the four nearest half pixels.
fn behind<'p>(pen: &'p Pen, x: E<'p>, y: E<'p>) -> [E<'p>; 4] {
    let (one, last, first) = (pen.i(1), pair(pen, root::LAST), pair(pen, root::HALF));
    // The half pixel it lies in weighs 3 of 4, the one it lies towards 1.
    let [(x3, x1), (y3, y1)] = [(x, 0), (y, 1)].map(|(at, n)| {
        let near = at.shr(1);
        let far = near + at.and(one).shl(1) - one;
        (near.clamp(first[n], last[n]) - first[n], far.clamp(first[n], last[n]) - first[n])
    });
    let [a, b, c, d] = [(x3, y3), (x1, y3), (x3, y1), (x1, y1)].map(|(x, y)| unpacked(pen, x, y));
    let mut out = [0, 1, 2, 3].map(|i| (a[i] * pen.i(9) + (b[i] + c[i]) * pen.i(3) + d[i] + pen.i(8)).shr(4).float());
    out[3] = pen.f(255.0);
    out
}

/// A shadow's alpha (`opos_gfx::shadow`), from its tables as `tables.rs`
/// lays them out.
fn shadow<'p>(pen: &'p Pen, at: [E<'p>; 2]) -> E<'p> {
    let (zero, one) = (pen.i(0), pen.i(1));
    let (reach, side) = (pen.root(root::REACH), pen.root(root::SIDE));
    let shape = [0, 1, 2, 3].map(|i| pen.root(root::SHAPE + i));
    // The kernel's sum up to t; the table begins at t = -reach - 1.
    let sum = |t: E<'p>| pen.table(root::SHADOW, t.clamp(-reach - one, reach) + reach + one);
    let across = |n: usize| sum(at[n] - shape[n]) - sum(at[n] - shape[n + 2]);
    let whole = across(0) * across(1);
    // What the four round corners take away.
    let (sums, none) = (reach.shl(1) + one + one, side * side);
    let from = |n: usize| [at[n] - shape[n] + reach, shape[n + 2] - one - at[n] + reach];
    let ([l, r], [t, b]) = (from(0), from(1));
    let corner = |x: E<'p>, y: E<'p>| {
        let inside = x.min(y).lt(zero).select(side, x.max(y)).lt(side);
        pen.table(root::SHADOW, sums + inside.select(y * side + x, none))
    };
    let less = corner(l, t) + corner(r, t) + corner(l, b) + corner(r, b);
    let alpha = ((whole - less) * pen.root_f(root::ALPHA) + pen.f(0.5)).floor();
    // The hole.
    let hole = [0, 1, 2, 3].map(|i| pen.root(root::HOLE + i));
    let place = [at[0] - hole[0], at[1] - hole[1]];
    let size = [hole[2] - hole[0], hole[3] - hole[1]];
    let inside = [0, 1].map(|n| place[n].min(size[n] - one - place[n]));
    let covered = cover(pen, place, size, pen.root(root::HOLE_RADIUS), root::HOLE_CORNER);
    let covered = zero.le(inside[0].min(inside[1])).select(covered, pen.f(0.0));
    times(pen, alpha, pen.f(255.0) - covered)
}

/// The rounded average of a half pixel's four pixels; those past the
/// screen's edge are the edge's.
fn halve(pen: &Pen) {
    let ([x, y], one, end) = (pen.pixel(), pen.i(1), pair(pen, root::END));
    let (x0, y0) = (x.shl(1).min(end[0]), y.shl(1).min(end[1]));
    let (x1, y1) = ((x0 + one).min(end[0]), (y0 + one).min(end[1]));
    let four = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| unpacked(pen, x, y));
    give(pen, [0, 1, 2, 3].map(|i| (four[0][i] + four[1][i] + four[2][i] + four[3][i] + pen.i(2)).shr(2).float()));
}

/// Three box sums along a line, each clamped at the line's ends, as one sum
/// of weights: `tables::weights` has a row of them for each place near an
/// end, and one for all between. In whole numbers and from memory: these are
/// a frame's most reads by far, and a texel costs more than a word.
fn blur(pen: &Pen, way: Way, radius: u32) {
    let (reach, taps) = (3 * radius as i32, 6 * radius as i32 + 1);
    let [x, y] = pen.pixel();
    // The first pixel that counts is at most `END`, the line's last the next
    // word.
    let (end, last) = (pen.root(root::END), pen.root(root::END + 1));
    let (at, line) = if way == Way::Across { (x, y) } else { (y, x) };
    let (at, line) = (at.min(last), line.min(pen.root(root::LAST_LINE)));
    let first = (at - pen.i(reach)).clamp(pen.i(0), end);
    let weights = (at - first) * pen.i(taps);
    let mut sum = [pen.i(0); 4];
    for tap in 0..taps {
        let weight = pen.whole(root::WEIGHTS, weights + pen.i(tap));
        let from = (first + pen.i(tap)).min(last);
        let c = if way == Way::Across { unpacked(pen, from, line) } else { unpacked(pen, line, from) };
        sum = [0, 1, 2, 3].map(|i| sum[i] + c[i] * weight);
    }
    let all = (2 * radius + 1).pow(3) as f32;
    give(pen, sum.map(|s| (s.float() * pen.f(1.0 / all) + pen.f(0.5)).floor()));
}
