//! The few functions of floats that `core` lacks, and four of them at once.

use core::arch::x86_64::*;
use core::ops::{Add, Div, Mul, Sub};
use opos_gputypes::Compare;

/// The nearest integer, the even one of two (SSE2, always there on x86-64;
/// its rounding mode is never changed). What does not fit gives `i32::MIN`.
#[inline(always)]
pub fn round32(v: f32) -> i32 {
    // SAFETY: SSE2 is part of x86-64.
    unsafe { _mm_cvtss_si32(_mm_set_ss(v)) }
}

/// The same for 64 bits.
#[inline(always)]
pub fn round64(v: f64) -> i64 {
    // SAFETY: SSE2 is part of x86-64.
    unsafe { _mm_cvtsd_si64(_mm_set_sd(v)) }
}

/// The largest integer not above, for values that fit an `i32`; others
/// saturate, not-a-number gives 0.
#[inline(always)]
pub fn floor32(v: f32) -> i32 {
    let t = v as i32;
    t.saturating_sub((t as f32 > v) as i32)
}

/// `v` between `lo` and `hi`; not-a-number gives `lo`.
#[inline(always)]
pub fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    // SAFETY: SSE is part of x86-64. `max` gives its second operand if one is
    // not a number.
    unsafe { _mm_cvtss_f32(_mm_min_ss(_mm_max_ss(_mm_set_ss(v), _mm_set_ss(lo)), _mm_set_ss(hi))) }
}

/// The square root (SSE, always there).
#[inline(always)]
pub fn root(v: f32) -> f32 {
    // SAFETY: SSE is part of x86-64.
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(v))) }
}

/// Four floats side by side: SSE, always there.
#[derive(Clone, Copy)]
pub struct Four(__m128);

impl Four {
    #[inline(always)]
    pub fn all(v: f32) -> Four {
        // SAFETY: SSE is part of x86-64, here and below.
        Four(unsafe { _mm_set1_ps(v) })
    }

    #[inline(always)]
    pub fn new([a, b, c, d]: [f32; 4]) -> Four {
        // SAFETY: as above.
        Four(unsafe { _mm_setr_ps(a, b, c, d) })
    }

    #[inline(always)]
    pub fn whole([a, b, c, d]: [i32; 4]) -> Four {
        // SAFETY: as above.
        Four(unsafe { _mm_cvtepi32_ps(_mm_setr_epi32(a, b, c, d)) })
    }

    #[inline(always)]
    pub fn from_bits(v: &[u32; 4]) -> Four {
        // SAFETY: 16 bytes.
        Four(unsafe { _mm_loadu_ps(v.as_ptr().cast()) })
    }

    #[inline(always)]
    pub fn to_bits(self) -> [u32; 4] {
        let mut out = [0; 4];
        // SAFETY: 16 bytes.
        unsafe { _mm_storeu_ps(out.as_mut_ptr().cast(), self.0) };
        out
    }

    #[inline(always)]
    pub fn min(self, other: Four) -> Four {
        // SAFETY: as above.
        Four(unsafe { _mm_min_ps(self.0, other.0) })
    }

    #[inline(always)]
    pub fn max(self, other: Four) -> Four {
        // SAFETY: as above.
        Four(unsafe { _mm_max_ps(self.0, other.0) })
    }

    /// Between `lo` and `hi`; not-a-number gives `lo`.
    #[inline(always)]
    pub fn clamp(self, lo: f32, hi: f32) -> Four {
        // SAFETY: as above. `max` gives its second operand for not-a-number.
        Four(unsafe { _mm_min_ps(_mm_max_ps(self.0, _mm_set1_ps(lo)), _mm_set1_ps(hi)) })
    }

    /// Not-a-number becomes 0.
    #[inline(always)]
    pub fn numbers(self) -> Four {
        // SAFETY: as above.
        Four(unsafe { _mm_and_ps(self.0, _mm_cmpord_ps(self.0, self.0)) })
    }

    /// A bit for each lane where `c` holds.
    #[inline(always)]
    pub fn compare(self, c: Compare, other: Four) -> u32 {
        let (a, b) = (self.0, other.0);
        // SAFETY: as above.
        unsafe {
            _mm_movemask_ps(match c {
                Compare::Never => return 0,
                Compare::Always => return 15,
                Compare::Less => _mm_cmplt_ps(a, b),
                Compare::Equal => _mm_cmpeq_ps(a, b),
                Compare::LessEqual => _mm_cmple_ps(a, b),
                Compare::Greater => _mm_cmplt_ps(b, a),
                Compare::NotEqual => _mm_cmpneq_ps(a, b),
                Compare::GreaterEqual => _mm_cmple_ps(b, a),
            }) as u32
        }
    }

    /// The nearest integers, the even one of two.
    #[inline(always)]
    pub fn round(self) -> [i32; 4] {
        let mut out = [0; 4];
        // SAFETY: 16 bytes.
        unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), _mm_cvtps_epi32(self.0)) };
        out
    }
}

macro_rules! operator {
    ($($name:ident $method:ident $do:ident),*) => {$(
        impl $name for Four {
            type Output = Four;
            #[inline(always)]
            fn $method(self, other: Four) -> Four {
                // SAFETY: SSE is part of x86-64.
                Four(unsafe { $do(self.0, other.0) })
            }
        }
    )*};
}
operator!(Add add _mm_add_ps, Sub sub _mm_sub_ps, Mul mul _mm_mul_ps, Div div _mm_div_ps);
