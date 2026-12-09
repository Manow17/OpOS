//! The few floating-point functions `core` lacks without `std`.

/// The largest integer not above `x` (|x| < 2^52).
#[inline]
pub fn floor(x: f64) -> f64 {
    let t = x as i64 as f64;
    if t > x { t - 1.0 } else { t }
}

/// The smallest integer not below `x` (|x| < 2^52).
#[inline]
pub fn ceil(x: f64) -> f64 {
    let t = x as i64 as f64;
    if t < x { t + 1.0 } else { t }
}

/// `x` rounded to the nearest integer, halves up (towards +infinity), as
/// TrueType rasterizers round coordinates.
#[inline]
pub fn round(x: f64) -> f64 {
    floor(x + 0.5)
}

#[inline]
pub fn abs(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

/// The square root (x >= 0), with SSE2's correctly rounded instruction.
#[inline]
pub fn sqrt(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    // SAFETY: SSE2 is part of x86-64.
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvtsd_f64(_mm_sqrt_sd(_mm_set_sd(x), _mm_set_sd(x)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding() {
        for (x, f, c, r) in [(1.5, 1.0, 2.0, 2.0), (-1.5, -2.0, -1.0, -1.0), (2.0, 2.0, 2.0, 2.0), (-0.25, -1.0, 0.0, 0.0), (0.49, 0.0, 1.0, 0.0)] {
            assert_eq!((floor(x), ceil(x), round(x)), (f, c, r), "{x}");
        }
        assert_eq!(sqrt(2.0), std::f64::consts::SQRT_2);
        assert_eq!(sqrt(0.0), 0.0);
    }
}
