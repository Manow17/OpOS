//! Cubes: which face a direction meets, and the texels beyond a face's edge.

use crate::float::abs;

/// Each face's directions to the right, down and out of it, as an axis and
/// its sign: +x, -x, +y, -y, +z, -z.
const FACES: [[(usize, i32); 3]; 6] = [
    [(2, -1), (1, -1), (0, 1)],
    [(2, 1), (1, -1), (0, -1)],
    [(0, 1), (2, 1), (1, 1)],
    [(0, 1), (2, -1), (1, -1)],
    [(0, 1), (1, -1), (2, 1)],
    [(0, -1), (1, -1), (2, -1)],
];

/// The face `d` points to: the longest axis, x before y before z as WARP has
/// it (the specification has it the other way round).
#[inline]
fn face(size: [f32; 3], negative: [bool; 3]) -> usize {
    let axis = if size[0] >= size[1] && size[0] >= size[2] {
        0
    } else if size[1] >= size[2] {
        1
    } else {
        2
    };
    2 * axis + negative[axis] as usize
}

/// A point on a face, 0 to 1 each way.
pub struct Point {
    pub face: u32,
    pub at: [f32; 2],
}

#[inline]
pub fn point(d: [f32; 3]) -> Point {
    let face = face(d.map(abs), d.map(|v| v < 0.0));
    let [right, down, out] = FACES[face].map(|(axis, sign)| d[axis] * sign as f32);
    // Beside a NaN the face may not be the longest axis's.
    let at = [right, down].map(|v| ((v / out + 1.0) * 0.5).clamp(0.0, 1.0));
    Point { face: face as u32, at }
}

/// How fast the point moves over its face when the direction `d` changes by
/// `by`: the derivative of the quotient.
#[inline]
pub fn slope(d: [f32; 3], by: [f32; 3]) -> [f32; 2] {
    let face = face(d.map(abs), d.map(|v| v < 0.0));
    let [right, down, out] = FACES[face].map(|(axis, sign)| (d[axis] * sign as f32, by[axis] * sign as f32));
    [right, down].map(|(v, by)| (by - v / out.0 * out.1) / out.0 * 0.5)
}

/// The texel at `x`, `y` of a face of `n` texels a side, where one of the two
/// may be -1 or `n`: then it is the neighbour's. None beyond a corner.
#[inline]
pub fn texel(face: u32, [x, y]: [i32; 2], n: u32) -> Option<(u32, [u32; 2])> {
    let inside = |v: i32| (0..n as i32).contains(&v);
    match (inside(x), inside(y)) {
        (true, true) => return Some((face, [x as u32, y as u32])),
        (false, false) => return None,
        _ => {}
    }
    // The texel's middle as a direction, `n` out of the face.
    let n = n as i32;
    let mut d = [0; 3];
    for ((axis, sign), v) in FACES[face as usize].into_iter().zip([2 * x + 1 - n, 2 * y + 1 - n, n]) {
        d[axis] = v * sign;
    }
    // The one of n + 1 is the longest now.
    let axis = d.iter().position(|v| v.abs() > n).unwrap_or(0);
    let face = 2 * axis + (d[axis] < 0) as usize;
    let [right, down, out] = FACES[face].map(|(axis, sign)| (d[axis] * sign) as i64);
    let back = |v: i64| ((v + out) * n as i64 / (2 * out)) as u32;
    Some((face as u32, [back(right), back(down)]))
}
