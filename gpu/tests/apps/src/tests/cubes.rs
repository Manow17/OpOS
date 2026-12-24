//! The cubes against rays: for each pixel the nearest thing its ray meets,
//! the texture as the specification filters it, and a ray to the sun.

use super::Rig;
use crate::cubes::*;
use crate::maths::*;
use std::vec::Vec;

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] + b[k])
}

/// What a ray meets: how far, which cube (None: the floor), its face's
/// direction, u, v and the layer there.
#[derive(Clone, Copy)]
struct Hit {
    far: f32,
    out: V3,
    texture: [f32; 3],
    face: (Option<usize>, u32),
}

/// A cube where it stands now: its middle, and the sine and cosine it is
/// turned by.
struct Placed {
    middle: V3,
    turn: (f32, f32),
    layer: f32,
}

struct World {
    cubes: Vec<Placed>,
}

const NONE: Hit = Hit { far: f32::MAX, out: [0.0; 3], texture: [0.0; 3], face: (None, 9) };

impl World {
    fn at(time: f32) -> World {
        let place = |i| {
            let c = cube(i);
            let (up, angle) = motion(&c, time);
            Placed { middle: [c.x, up, c.z], turn: (angle.sin(), angle.cos()), layer: c.layer }
        };
        World { cubes: (0..COUNT).map(place).collect() }
    }

    /// The nearest thing, of those `only` allows.
    fn meets(&self, from: V3, along: V3, only: Option<(Option<usize>, u32)>) -> Option<Hit> {
        let mut near = NONE;
        let t = -from[1] / along[1];
        let floor = add(from, scaled(along, t));
        let on_floor = only.is_none_or(|o| o.0.is_none());
        if on_floor && t > 0.0 && (only.is_some() || floor[0].abs() < FLOOR && floor[2].abs() < FLOOR) {
            near = Hit { far: t, out: [0.0, 1.0, 0.0], texture: [floor[0] * FLOOR_TILES, floor[2] * FLOOR_TILES, 0.0], face: (None, 0) };
        }
        for (i, c) in self.cubes.iter().enumerate() {
            if only.is_some_and(|o| o.0 != Some(i)) {
                continue;
            }
            let to = sub(c.middle, from);
            // Farther from the ray than its corners reach.
            let side = cross(to, along);
            if dot(side, side) > 3.1 * HALF * HALF * dot(along, along) && only.is_none() {
                continue;
            }
            // Into the cube's own axes: the turn undone.
            let (s, co) = c.turn;
            let back = |v: V3| [v[0] * co - v[2] * s, v[1], v[2] * co + v[0] * s];
            let (o, d) = (scaled(back(to), -1.0), back(along));
            for face in 0..6 {
                let (axis, side) = ((face / 2) as usize, if face % 2 == 0 { 1.0 } else { -1.0 });
                if only.is_some_and(|o| o.1 != face) || d[axis] * side >= 0.0 {
                    continue;
                }
                let t = (side * HALF - o[axis]) / d[axis];
                let at = scaled(add(o, scaled(d, t)), 1.0 / HALF);
                let (u, v) = (at[(axis + 1) % 3], at[(axis + 2) % 3]);
                if t > 0.0 && t < near.far && (only.is_some() || u.abs() <= 1.0 && v.abs() <= 1.0) {
                    let mut out = [0.0; 3];
                    out[axis] = side;
                    let out = [out[0] * co + out[2] * s, out[1], out[2] * co - out[0] * s];
                    near = Hit { far: t, out, texture: [u * 0.5 + 0.5, v * 0.5 + 0.5, c.layer], face: (Some(i), face) };
                }
            }
        }
        (near.far < f32::MAX).then_some(near)
    }
}

/// The texture between its texels and mips.
fn sampled(mips: &[Vec<[u8; 4]>], u: f32, v: f32, lod: f32) -> V3 {
    let lod = lod.clamp(0.0, (MIPS - 1) as f32);
    let level = |m: u32| -> V3 {
        let side = TEXELS >> m;
        let (x, y) = (u * side as f32 - 0.5, v * side as f32 - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let texel = |dx: i32, dy: i32| {
            let at = |v: f32, d: i32| (v.floor() as i32 + d).rem_euclid(side as i32) as usize;
            let t = mips[m as usize][at(y, dy) * side as usize + at(x, dx)];
            [t[0], t[1], t[2]].map(|c| f32::from(c) / 255.0)
        };
        let row = |dy| add(scaled(texel(0, dy), 1.0 - fx), scaled(texel(1, dy), fx));
        add(scaled(row(0), 1.0 - fy), scaled(row(1), fy))
    };
    let (m, part) = (lod.floor() as u32, lod.fract());
    add(scaled(level(m), 1.0 - part), scaled(level((m + 1).min(MIPS - 1)), part))
}

#[test]
fn every_pixel_is_what_its_ray_meets() {
    let (w, h) = (480u32, 300u32);
    let rig = Rig::default();
    let mut scene = Cubes::new(&rig.device).unwrap();
    let target = rig.target(w, h);
    let textures: Vec<_> = (0..LAYERS).map(mips).collect();
    for n in [crate::STILL, 977] {
        let picture = rig.draw(&mut scene, &target, n);
        picture.keep(&std::format!("cubes-{n}.ppm"));
        let now = Moment::of(n);
        let world = World::at(now.time);
        let [right, up, ahead] = axes(now.ahead);
        let ray = |x: f32, y: f32| {
            let (x, y) = ((x / w as f32 * 2.0 - 1.0) * SLOPE * w as f32 / h as f32, (1.0 - y / h as f32 * 2.0) * SLOPE);
            add(ahead, add(scaled(right, x), scaled(up, y)))
        };
        let sun = sun();
        // Two directions across the sun's light, a texel of the map long.
        let [a, b, _] = axes(sun).map(|v| scaled(v, 2.0 * MAP_SIDE / MAP as f32));

        let step = if cfg!(debug_assertions) { 7 } else { 2 };
        let row = |y: u32| {
            let (mut sure, mut shaded, mut wrong) = (0, 0, Vec::new());
            for x in (y / step % step..w).step_by(step as usize) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let is = picture.at(x, y);
                let want = match world.meets(now.eye, ray(px, py), None) {
                    None => [SKY[0], SKY[1], SKY[2]],
                    Some(hit) => {
                        let at = add(now.eye, scaled(ray(px, py), hit.far));
                        // Near a shadow's edge the map cannot know.
                        let start = |by: V3| add(add(at, scaled(hit.out, 0.03)), by);
                        let ways = [(0.0, 0.0), (2.5, 0.0), (-2.5, 0.0), (0.0, 2.5), (0.0, -2.5), (1.8, 1.8), (-1.8, -1.8), (1.8, -1.8), (-1.8, 1.8)];
                        let faces = dot(hit.out, sun);
                        let open = ways.map(|(s, t)| world.meets(start(add(scaled(a, s), scaled(b, t))), sun, None).is_none());
                        if faces > 0.0 && open.iter().any(|o| *o != open[0]) {
                            continue;
                        }
                        // How far u and v go from pixel to pixel, on this face.
                        let beside = |x, y| world.meets(now.eye, ray(x, y), Some(hit.face)).map(|b| [b.texture[0] - hit.texture[0], b.texture[1] - hit.texture[1]]);
                        let (Some(dx), Some(dy)) = (beside(px + 1.0, py), beside(px, py + 1.0)) else { continue };
                        let long = |d: [f32; 2]| (d[0] * d[0] + d[1] * d[1]).sqrt() * TEXELS as f32;
                        let lod = long(dx).max(long(dy)).log2();
                        let base = sampled(&textures[hit.texture[2] as usize], hit.texture[0], hit.texture[1], lod);
                        let sunlight = if open[0] { faces.max(0.0) } else { 0.0 };
                        shaded += u32::from(!open[0] && faces > 0.2);
                        let half = unit(add(unit(sub(now.eye, at)), sun));
                        let polished = if hit.face.0.is_some() { SHINE } else { 0.0 };
                        let shine = dot(hit.out, half).max(0.0).powi(32) * sunlight * polished;
                        let light = AMBIENT[0] + AMBIENT[1] * hit.out[1] + SUNLIGHT * sunlight;
                        base.map(|c| c * light + shine)
                    }
                };
                sure += 1;
                if (0..3).any(|k| (want[k].min(1.0) * 255.0 - f32::from(is[k])).abs() > 6.0) {
                    wrong.push((x, y));
                }
            }
            (sure, shaded, wrong)
        };
        let rows: Vec<u32> = (0..h).step_by(step as usize).collect();
        let parts: Vec<_> = std::thread::scope(|s| {
            let row = &row;
            let threads: Vec<_> = rows.chunks(rows.len().div_ceil(8)).map(|some| s.spawn(move || some.iter().map(|&y| row(y)).collect::<Vec<_>>())).collect();
            threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        let (sure, shaded): (u32, u32) = parts.iter().fold((0, 0), |s, p| (s.0 + p.0, s.1 + p.1));
        let wrong: Vec<_> = parts.into_iter().flat_map(|p| p.2).collect();
        let all = rows.len() as u32 * w / step;
        std::println!("picture {n}: {sure} of {all} pixels compared, {shaded} in shadow, {} wrong: {:?}", wrong.len(), &wrong[..wrong.len().min(12)]);
        assert!(sure > all / 2, "most pixels are near an edge of a shadow");
        assert!(shaded > sure / 50, "there are hardly any shadows");
        // (Corners a hair beside a pixel's middle fall either way.)
        assert!(wrong.len() as u32 <= sure / 200, "{} of {sure} pixels are wrong", wrong.len());
    }
}
