//! Premultiplied BGRA pixels and "source over".
//!
//! A pixel is a `u32` read from memory in little-endian order: byte 0 blue,
//! 1 green, 2 red, 3 alpha, so `0xAARRGGBB`. Colour channels are
//! premultiplied by alpha (a channel is at most the alpha of its pixel in
//! valid content; content that breaks the rule is still handled without
//! overflow, by saturating).
//!
//! The operations, per channel `c` with source `s` and destination `d`:
//!
//! * `scale(p, k)`: `div255(p.c * k)` for all four channels;
//! * `over(s, d)`: `min(255, s.c + div255(d.c * (255 - s.a)))`;
//!
//! where `div255(x) = (x + 128 + ((x + 128) >> 8)) >> 8`, which is `x / 255`
//! rounded to the nearest integer for every `x` in `0..=65025` (a tie
//! cannot happen). The scalar code does two channels at a time in one
//! 32-bit integer; [`sse2`] does eight at a time. The host tests check both
//! against [`reference`] bit for bit.

/// `x / 255` rounded to nearest, for `x <= 65025`.
#[inline(always)]
pub const fn div255(x: u32) -> u32 {
    let t = x + 128;
    (t + (t >> 8)) >> 8
}

/// Two 8-bit channels (in bits 0-7 and 16-23) times `k`, divided by 255.
#[inline(always)]
const fn mul_pair(x: u32, k: u32) -> u32 {
    let t = x * k + 0x0080_0080;
    ((t + ((t >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
}

/// Saturating sum of two pairs of channels (each channel 0-255).
#[inline(always)]
const fn add_sat_pair(a: u32, b: u32) -> u32 {
    let t = a + b; // each lane < 512
    let over = t & 0x0100_0100;
    (t | (over - (over >> 8))) & 0x00FF_00FF
}

/// All four channels of `p` times `k / 255`.
#[inline(always)]
pub const fn scale(p: u32, k: u32) -> u32 {
    mul_pair(p & 0x00FF_00FF, k) | (mul_pair((p >> 8) & 0x00FF_00FF, k) << 8)
}

/// `s` over `d`.
#[inline(always)]
pub const fn over(s: u32, d: u32) -> u32 {
    let ia = 255 - (s >> 24);
    let rb = add_sat_pair(s & 0x00FF_00FF, mul_pair(d & 0x00FF_00FF, ia));
    let ag = add_sat_pair((s >> 8) & 0x00FF_00FF, mul_pair((d >> 8) & 0x00FF_00FF, ia));
    rb | (ag << 8)
}

/// Premultiplies a straight (non-premultiplied) `0xAARRGGBB` colour.
pub const fn premultiply(argb: u32) -> u32 {
    let a = argb >> 24;
    (a << 24) | (scale(argb, a) & 0x00FF_FFFF)
}

/// The plain per-channel definitions, for the tests.
pub mod reference {
    use super::div255;

    fn ch(p: u32, i: u32) -> u32 {
        (p >> (8 * i)) & 0xFF
    }

    pub fn scale(p: u32, k: u32) -> u32 {
        (0..4).map(|i| div255(ch(p, i) * k) << (8 * i)).sum()
    }

    pub fn over(s: u32, d: u32) -> u32 {
        let ia = 255 - ch(s, 3);
        (0..4).map(|i| (ch(s, i) + div255(ch(d, i) * ia)).min(255) << (8 * i)).sum()
    }
}

// ------------------------------------------------------------ rows ----

/// `dst[i] = color` for the whole row.
#[inline]
pub fn fill(dst: &mut [u32], color: u32) {
    dst.fill(color);
}

/// `dst[i] = src[i]` (the slices are the same length). An SSE2 loop
/// rather than `memcpy`, whose `rep movs` an emulator may run a few bytes
/// at a time.
#[inline]
pub fn copy(dst: &mut [u32], src: &[u32]) {
    assert_eq!(dst.len(), src.len());
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of x86-64.
        unsafe { sse2::copy(dst, src) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    dst.copy_from_slice(src);
}

/// `dst[i] = src[i] | fill`, from memory another program may write
/// meanwhile: each pixel is read once, and any value is one.
///
/// # Safety
/// `src` is valid for reading as many pixels as `dst` has.
#[inline]
pub unsafe fn read(dst: &mut [u32], src: *const u32, fill: u32) {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of x86-64; the caller answers for `src`.
        unsafe { sse2::read(dst, src, fill) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    for (i, d) in dst.iter_mut().enumerate() {
        // SAFETY: the caller answers for `src`.
        *d = unsafe { src.add(i).read_volatile() } | fill;
    }
}

/// `dst[i] = color over dst[i]`.
pub fn blend_solid(dst: &mut [u32], color: u32) {
    match color >> 24 {
        255 => return fill(dst, color),
        0 if color == 0 => return,
        _ => {}
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of x86-64.
        unsafe { sse2::blend_solid(dst, color) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    for d in dst {
        *d = over(color, *d);
    }
}

/// `dst[i] = src[i] over dst[i]`.
pub fn blend(dst: &mut [u32], src: &[u32]) {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of x86-64.
        unsafe { sse2::blend(dst, src) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = over(s, *d);
    }
}

/// `dst[i] = scale(src[i], k) over dst[i]`.
pub fn blend_scaled(dst: &mut [u32], src: &[u32], k: u32) {
    match k {
        255 => return blend(dst, src),
        0 => return,
        _ => {}
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of x86-64.
        unsafe { sse2::blend_scaled(dst, src, k) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = over(scale(s, k), *d);
    }
}

/// Bilinear blend of two pixels, `f` in 256ths of the way to `b`, each
/// channel `(a (256 - f) + b f + 128) >> 8`.
#[inline(always)]
pub fn lerp(a: u32, b: u32, f: u32) -> u32 {
    let g = 256 - f;
    let rb = (((a & 0x00FF_00FF) * g + (b & 0x00FF_00FF) * f + 0x0080_0080) >> 8) & 0x00FF_00FF;
    let ag = ((((a >> 8) & 0x00FF_00FF) * g + ((b >> 8) & 0x00FF_00FF) * f + 0x0080_0080) >> 8) & 0x00FF_00FF;
    rb | (ag << 8)
}

/// `dst[i] = lerp(a[i], b[i], f)`.
pub fn lerp_rows(dst: &mut [u32], a: &[u32], b: &[u32], f: u32) {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of x86-64.
        unsafe { sse2::lerp_rows(dst, a, b, f) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    scalar::lerp_rows(dst, a, b, f);
}

/// The scalar forms of the row operations (the SSE2 code falls back to
/// them for the last pixels of a row; the tests compare against them).
pub mod scalar {
    use super::{over, scale};

    pub fn blend_solid(dst: &mut [u32], color: u32) {
        for d in dst {
            *d = over(color, *d);
        }
    }

    pub fn blend(dst: &mut [u32], src: &[u32]) {
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = over(s, *d);
        }
    }

    pub fn blend_scaled(dst: &mut [u32], src: &[u32], k: u32) {
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = over(scale(s, k), *d);
        }
    }

    pub fn lerp_rows(dst: &mut [u32], a: &[u32], b: &[u32], f: u32) {
        for ((d, &a), &b) in dst.iter_mut().zip(a).zip(b) {
            *d = super::lerp(a, b, f);
        }
    }
}

/// Four pixels at a time with SSE2 (part of every x86-64 processor).
#[cfg(target_arch = "x86_64")]
pub mod sse2 {
    use core::arch::x86_64::*;

    /// `div255` on eight 16-bit lanes holding products up to 65025.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn div255_16(x: __m128i) -> __m128i {
        let t = _mm_add_epi16(x, _mm_set1_epi16(128));
        _mm_srli_epi16(_mm_add_epi16(t, _mm_srli_epi16(t, 8)), 8)
    }

    /// The alpha of each of the two pixels in `p16` (16-bit lanes
    /// b g r a b g r a), copied into all four lanes of its pixel.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn alphas(p16: __m128i) -> __m128i {
        _mm_shufflehi_epi16(_mm_shufflelo_epi16(p16, 0xFF), 0xFF)
    }

    /// `s over d` for four pixels.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn over4(s: __m128i, d: __m128i) -> __m128i {
        let z = _mm_setzero_si128();
        let full = _mm_set1_epi16(255);
        let ia_lo = _mm_sub_epi16(full, alphas(_mm_unpacklo_epi8(s, z)));
        let ia_hi = _mm_sub_epi16(full, alphas(_mm_unpackhi_epi8(s, z)));
        let lo = div255_16(_mm_mullo_epi16(_mm_unpacklo_epi8(d, z), ia_lo));
        let hi = div255_16(_mm_mullo_epi16(_mm_unpackhi_epi8(d, z), ia_hi));
        _mm_adds_epu8(s, _mm_packus_epi16(lo, hi))
    }

    /// Four pixels times `k / 255` (`k` in all eight lanes).
    #[inline]
    #[target_feature(enable = "sse2")]
    fn scale4(s: __m128i, k: __m128i) -> __m128i {
        let z = _mm_setzero_si128();
        let lo = div255_16(_mm_mullo_epi16(_mm_unpacklo_epi8(s, z), k));
        let hi = div255_16(_mm_mullo_epi16(_mm_unpackhi_epi8(s, z), k));
        _mm_packus_epi16(lo, hi)
    }

    /// # Safety
    /// The processor must have SSE2 (every x86-64 one does).
    #[target_feature(enable = "sse2")]
    pub unsafe fn blend_solid(dst: &mut [u32], color: u32) {
        let n = dst.len() / 4 * 4;
        // SAFETY: unaligned loads and stores within `dst`.
        unsafe {
            let s = _mm_set1_epi32(color as i32);
            let p = dst.as_mut_ptr();
            let mut i = 0;
            while i < n {
                let d = _mm_loadu_si128(p.add(i) as *const __m128i);
                _mm_storeu_si128(p.add(i) as *mut __m128i, over4(s, d));
                i += 4;
            }
        }
        super::scalar::blend_solid(&mut dst[n..], color);
    }

    /// # Safety
    /// As [`blend_solid`].
    #[target_feature(enable = "sse2")]
    pub unsafe fn blend(dst: &mut [u32], src: &[u32]) {
        let len = dst.len().min(src.len());
        let n = len / 4 * 4;
        // SAFETY: unaligned loads and stores within both slices.
        unsafe {
            let (pd, ps) = (dst.as_mut_ptr(), src.as_ptr());
            let mut i = 0;
            while i < n {
                let s = _mm_loadu_si128(ps.add(i) as *const __m128i);
                // Four opaque pixels replace, four clear ones change nothing.
                let a = _mm_movemask_epi8(_mm_cmpeq_epi32(_mm_srli_epi32(s, 24), _mm_set1_epi32(255)));
                if a == 0xFFFF {
                    _mm_storeu_si128(pd.add(i) as *mut __m128i, s);
                } else if _mm_movemask_epi8(_mm_cmpeq_epi32(s, _mm_setzero_si128())) != 0xFFFF {
                    let d = _mm_loadu_si128(pd.add(i) as *const __m128i);
                    _mm_storeu_si128(pd.add(i) as *mut __m128i, over4(s, d));
                }
                i += 4;
            }
        }
        super::scalar::blend(&mut dst[n..len], &src[n..len]);
    }

    /// # Safety
    /// As [`blend_solid`].
    #[target_feature(enable = "sse2")]
    pub unsafe fn blend_scaled(dst: &mut [u32], src: &[u32], k: u32) {
        let len = dst.len().min(src.len());
        let n = len / 4 * 4;
        // SAFETY: unaligned loads and stores within both slices.
        unsafe {
            let kk = _mm_set1_epi16(k as i16);
            let (pd, ps) = (dst.as_mut_ptr(), src.as_ptr());
            let mut i = 0;
            while i < n {
                let s = _mm_loadu_si128(ps.add(i) as *const __m128i);
                // Four clear pixels change nothing.
                if _mm_movemask_epi8(_mm_cmpeq_epi32(s, _mm_setzero_si128())) != 0xFFFF {
                    let d = _mm_loadu_si128(pd.add(i) as *const __m128i);
                    _mm_storeu_si128(pd.add(i) as *mut __m128i, over4(scale4(s, kk), d));
                }
                i += 4;
            }
        }
        super::scalar::blend_scaled(&mut dst[n..len], &src[n..len], k);
    }

    /// # Safety
    /// As [`blend_solid`].
    #[target_feature(enable = "sse2")]
    pub unsafe fn copy(dst: &mut [u32], src: &[u32]) {
        let len = dst.len().min(src.len());
        let n = len / 4 * 4;
        // SAFETY: unaligned loads and stores within both slices.
        unsafe {
            let (pd, ps) = (dst.as_mut_ptr(), src.as_ptr());
            let mut i = 0;
            while i < n {
                _mm_storeu_si128(pd.add(i) as *mut __m128i, _mm_loadu_si128(ps.add(i) as *const __m128i));
                i += 4;
            }
        }
        for i in n..len {
            dst[i] = src[i];
        }
    }

    /// # Safety
    /// As [`blend_solid`], and `src` is valid for reading `dst.len()` pixels.
    #[target_feature(enable = "sse2")]
    pub unsafe fn read(dst: &mut [u32], src: *const u32, fill: u32) {
        let n = dst.len() / 4 * 4;
        // SAFETY: unaligned loads and stores within `dst` and as much of
        // `src`.
        unsafe {
            let or = _mm_set1_epi32(fill as i32);
            for i in (0..n).step_by(4) {
                _mm_storeu_si128(dst.as_mut_ptr().add(i).cast(), _mm_or_si128(_mm_loadu_si128(src.add(i).cast()), or));
            }
            for (i, d) in dst.iter_mut().enumerate().skip(n) {
                *d = src.add(i).read_unaligned() | fill;
            }
        }
    }

    /// # Safety
    /// As [`blend_solid`].
    #[target_feature(enable = "sse2")]
    pub unsafe fn lerp_rows(dst: &mut [u32], a: &[u32], b: &[u32], f: u32) {
        let len = dst.len().min(a.len()).min(b.len());
        let n = len / 4 * 4;
        // SAFETY: unaligned loads and stores within the slices. Each lane's
        // sum is at most 255 * 256 + 128: no 16-bit lane overflows.
        unsafe {
            let z = _mm_setzero_si128();
            let (wf, wg) = (_mm_set1_epi16(f as i16), _mm_set1_epi16((256 - f) as i16));
            let half = _mm_set1_epi16(128);
            let (pd, pa, pb) = (dst.as_mut_ptr(), a.as_ptr(), b.as_ptr());
            let mut i = 0;
            while i < n {
                let va = _mm_loadu_si128(pa.add(i) as *const __m128i);
                let vb = _mm_loadu_si128(pb.add(i) as *const __m128i);
                let mix = |a: __m128i, b: __m128i| _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(a, wg), _mm_mullo_epi16(b, wf)), half), 8);
                let lo = mix(_mm_unpacklo_epi8(va, z), _mm_unpacklo_epi8(vb, z));
                let hi = mix(_mm_unpackhi_epi8(va, z), _mm_unpackhi_epi8(vb, z));
                _mm_storeu_si128(pd.add(i) as *mut __m128i, _mm_packus_epi16(lo, hi));
                i += 4;
            }
        }
        super::scalar::lerp_rows(&mut dst[n..len], &a[n..len], &b[n..len], f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::tests::Rng;
    use std::vec::Vec;

    #[test]
    fn reading_fills_and_stays_inside() {
        let src: Vec<u32> = (0..40).map(|i| i * 0x0101_0101).collect();
        for (at, n) in [(0, 0), (1, 1), (3, 7), (2, 8), (5, 35)] {
            for fill in [0, 0xFF00_0000] {
                let mut dst = std::vec![0xABAB_ABAB; n];
                // SAFETY: `at + n` pixels are there.
                unsafe { read(&mut dst, src[at..at + n].as_ptr(), fill) };
                assert!(dst.iter().zip(&src[at..]).all(|(d, s)| *d == s | fill));
            }
        }
    }

    #[test]
    fn div255_rounds_to_nearest() {
        for x in 0..=65025u32 {
            assert_eq!(div255(x), (x as f64 / 255.0).round() as u32, "{x}");
        }
    }

    #[test]
    fn scalar_matches_reference_exhaustively_per_channel() {
        // Every (source channel, source alpha, destination channel), with
        // the other channels varied so that pairs and saturation are hit.
        for sa in 0..=255u32 {
            for sc in (0..=255u32).step_by(3) {
                for dc in (0..=255u32).step_by(5) {
                    let s = (sa << 24) | (sc << 16) | ((255 - sc) << 8) | sc.min(sa);
                    let d = (dc << 24) | (dc << 16) | ((dc * 7) & 0xFF) << 8 | (255 - dc);
                    assert_eq!(over(s, d), reference::over(s, d), "over {s:08x} {d:08x}");
                    assert_eq!(scale(s, dc), reference::scale(s, dc), "scale {s:08x} {dc}");
                }
            }
        }
    }

    #[test]
    fn premultiplied_over_never_overflows_and_opaque_replaces() {
        let mut g = Rng::new(11);
        for _ in 0..200_000 {
            let a = g.below(256) as u32;
            let s = (a << 24) | ((g.below(a as u64 + 1) as u32) << 16) | ((g.below(a as u64 + 1) as u32) << 8) | g.below(a as u64 + 1) as u32;
            let d = g.next() as u32;
            let r = over(s, d);
            assert_eq!(r, reference::over(s, d));
            if a == 255 {
                assert_eq!(r, s);
            }
            if s == 0 {
                assert_eq!(r, d);
            }
        }
    }

    fn rand_row(g: &mut Rng, n: usize) -> Vec<u32> {
        (0..n)
            .map(|_| match g.below(4) {
                0 => 0,
                1 => 0xFF00_0000 | (g.next() as u32 & 0xFF_FFFF),
                2 => g.next() as u32, // not premultiplied: must still match
                _ => {
                    let a = g.below(256) as u32;
                    (a << 24) | ((g.below(a as u64 + 1) as u32) << 16) | ((g.below(a as u64 + 1) as u32) << 8) | g.below(a as u64 + 1) as u32
                }
            })
            .collect()
    }

    #[test]
    fn sse2_rows_match_scalar_bit_for_bit() {
        let mut g = Rng::new(5);
        for len in 0..70 {
            for _ in 0..60 {
                let src = rand_row(&mut g, len);
                let dst = rand_row(&mut g, len);
                let k = g.below(256) as u32;
                let color = rand_row(&mut g, 1)[0];

                let (mut a, mut b) = (dst.clone(), dst.clone());
                blend(&mut a, &src);
                scalar::blend(&mut b, &src);
                assert_eq!(a, b, "blend, len {len}");

                let (mut a, mut b) = (dst.clone(), dst.clone());
                blend_scaled(&mut a, &src, k);
                scalar::blend_scaled(&mut b, &src, k);
                assert_eq!(a, b, "blend_scaled k={k}, len {len}");

                let (mut a, mut b) = (dst.clone(), dst.clone());
                lerp_rows(&mut a, &src, &dst, k + 1);
                scalar::lerp_rows(&mut b, &src, &dst, k + 1);
                assert_eq!(a, b, "lerp_rows f={}, len {len}", k + 1);
                for i in 0..len {
                    let want = (0..4).map(|c| (((src[i] >> (8 * c)) & 0xFF) * (255 - k) + ((dst[i] >> (8 * c)) & 0xFF) * (k + 1) + 128) >> 8 << (8 * c)).sum::<u32>();
                    assert_eq!(b[i], want);
                }

                let (mut a, mut b) = (dst.clone(), dst.clone());
                blend_solid(&mut a, color);
                scalar::blend_solid(&mut b, color);
                assert_eq!(a, b, "blend_solid {color:08x}, len {len}");
                for (i, &d) in dst.iter().enumerate() {
                    assert_eq!(b[i], reference::over(color, d));
                }
            }
        }
    }
}
