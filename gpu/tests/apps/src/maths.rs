//! Vectors, matrices and an angle's sine, for `no_std`.

use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
use core::f32::consts::{FRAC_PI_2, PI, TAU};

pub type V3 = [f32; 3];
/// Rows; a point is a column.
pub type Matrix = [[f32; 4]; 4];

pub fn sub(a: V3, b: V3) -> V3 {
    core::array::from_fn(|k| a[k] - b[k])
}

pub fn scaled(a: V3, by: f32) -> V3 {
    a.map(|v| v * by)
}

pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn sqrt(v: f32) -> f32 {
    // SAFETY: every x86-64 processor has SSE.
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(v))) }
}

pub fn unit(a: V3) -> V3 {
    scaled(a, 1.0 / sqrt(dot(a, a)))
}

/// Within 0.00001.
pub fn sin(angle: f32) -> f32 {
    let mut a = angle - (angle / TAU) as i32 as f32 * TAU;
    if a > PI {
        a -= TAU;
    } else if a < -PI {
        a += TAU;
    }
    if a > FRAC_PI_2 {
        a = PI - a;
    } else if a < -FRAC_PI_2 {
        a = -PI - a;
    }
    let s = a * a;
    a * (1.0 + s * (-1.0 / 6.0 + s * (1.0 / 120.0 + s * (-1.0 / 5040.0 + s / 362_880.0))))
}

pub fn cos(angle: f32) -> f32 {
    sin(angle + FRAC_PI_2)
}

pub fn times(a: &Matrix, b: &Matrix) -> Matrix {
    core::array::from_fn(|r| core::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

/// The axes of someone at `eye` who looks along `ahead`: right, up, ahead.
pub fn axes(ahead: V3) -> [V3; 3] {
    let ahead = unit(ahead);
    let right = unit(cross([0.0, 1.0, 0.0], ahead));
    [right, cross(ahead, right), ahead]
}

/// From the world to what the eye sees: x right, y up, z ahead.
pub fn view(eye: V3, ahead: V3) -> Matrix {
    let [x, y, z] = axes(ahead).map(|a| [a[0], a[1], a[2], -dot(a, eye)]);
    [x, y, z, [0.0, 0.0, 0.0, 1.0]]
}

/// `slope`: half the height seen at distance 1; `aspect`: width by height.
pub fn perspective(slope: f32, aspect: f32, near: f32, far: f32) -> Matrix {
    let k = far / (far - near);
    [[1.0 / (slope * aspect), 0.0, 0.0, 0.0], [0.0, 1.0 / slope, 0.0, 0.0], [0.0, 0.0, k, -near * k], [0.0, 0.0, 1.0, 0.0]]
}

/// A box around the eye's line of sight: `side` to each side, `depth` ahead.
pub fn parallel(side: f32, depth: f32) -> Matrix {
    [[1.0 / side, 0.0, 0.0, 0.0], [0.0, 1.0 / side, 0.0, 0.0], [0.0, 0.0, 1.0 / depth, 0.0], [0.0, 0.0, 0.0, 1.0]]
}
