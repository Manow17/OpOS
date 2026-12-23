//! Samples of every kind to `f32` and back.
//!
//! An integer of `bits` bits is `x / 2^(bits-1)` as a float: the full scale
//! is -1 up to just below 1, and everything up to 24 bits is exact both
//! ways. Eight-bit samples are offset binary, 0x80 being silence.
//!
//! Each conversion exists twice, in plain Rust and with SSE2, and both give
//! the same bits. The plain one takes what the vectors leave over.

/// How a sample is stored: little-endian, `I24` in 3 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    U8,
    I16,
    I24,
    I32,
    F32,
}

impl Sample {
    /// The bytes one sample takes.
    pub const fn bytes(self) -> usize {
        match self {
            Sample::U8 => 1,
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::I32 | Sample::F32 => 4,
        }
    }
}

/// No float leaves this module above this magnitude, 2^64: a stream can
/// hold anything, and an infinity or a NaN would spoil a whole mix.
const LIMIT: f32 = 18_446_744_073_709_551_616.0;
/// 2^31: an integer moved to the top of an `i32` is divided by this.
const TOP: f32 = 2_147_483_648.0;

/// Turns the samples in `bytes` into floats: `x / 2^(bits-1)`, for `I32`
/// rounded to nearest. Floats pass unchanged, except that NaN gives 0 and
/// anything beyond 2^64 becomes 2^64. If the lengths differ, the smaller
/// number of whole samples counts and the rest of `out` stays as it was.
pub fn to_f32(kind: Sample, bytes: &[u8], out: &mut [f32]) {
    let size = kind.bytes();
    let n = out.len().min(bytes.len() / size);
    let (bytes, out) = (&bytes[..n * size], &mut out[..n]);
    let done = simd::to_f32(kind, bytes, out);
    scalar::to_f32(kind, &bytes[done * size..], &mut out[done..]);
}

/// Turns floats into samples: scaled by `2^(bits-1)`, rounded to nearest
/// (ties to even), saturated; NaN gives silence. To `F32` nothing is
/// clipped at 1, only NaN and magnitudes beyond 2^64 are, as in [`to_f32`].
/// If the lengths differ, the smaller number of whole samples counts and
/// the rest of `out` stays as it was.
pub fn from_f32(kind: Sample, samples: &[f32], out: &mut [u8]) {
    let size = kind.bytes();
    let n = samples.len().min(out.len() / size);
    let (samples, out) = (&samples[..n], &mut out[..n * size]);
    let done = simd::from_f32(kind, samples, out);
    scalar::from_f32(kind, &samples[done..], &mut out[done * size..]);
}

/// The conversions a sample at a time.
mod scalar {
    use super::{LIMIT, Sample, TOP};

    pub fn to_f32(kind: Sample, bytes: &[u8], out: &mut [f32]) {
        match kind {
            Sample::U8 => each(bytes, out, |[a]| top([0, 0, 0, a ^ 0x80])),
            Sample::I16 => each(bytes, out, |[a, b]| top([0, 0, a, b])),
            Sample::I24 => each(bytes, out, |[a, b, c]| top([0, a, b, c])),
            Sample::I32 => each(bytes, out, top),
            Sample::F32 => each(bytes, out, |b| clean(f32::from_le_bytes(b))),
        }
    }

    pub fn from_f32(kind: Sample, samples: &[f32], out: &mut [u8]) {
        match kind {
            Sample::U8 => each_back(samples, out, |x| [round(x, 128.0) as u8 ^ 0x80]),
            Sample::I16 => each_back(samples, out, |x| (round(x, 32768.0) as i16).to_le_bytes()),
            Sample::I24 => each_back(samples, out, |x| {
                let [a, b, c, _] = round(x, 8_388_608.0).to_le_bytes();
                [a, b, c]
            }),
            Sample::I32 => each_back(samples, out, |x| round(x, TOP).to_le_bytes()),
            Sample::F32 => each_back(samples, out, |x| clean(x).to_le_bytes()),
        }
    }

    fn each<const N: usize>(bytes: &[u8], out: &mut [f32], f: impl Fn([u8; N]) -> f32) {
        for (b, x) in bytes.as_chunks::<N>().0.iter().zip(out) {
            *x = f(*b);
        }
    }

    fn each_back<const N: usize>(samples: &[f32], out: &mut [u8], f: impl Fn(f32) -> [u8; N]) {
        for (x, b) in samples.iter().zip(out.as_chunks_mut::<N>().0) {
            *b = f(*x);
        }
    }

    /// A sample whose bytes are the top ones of an `i32`.
    fn top(bytes: [u8; 4]) -> f32 {
        i32::from_le_bytes(bytes) as f32 * (1.0 / TOP)
    }

    /// `x * scale` to nearest, ties to even, within `-scale..scale`.
    fn round(x: f32, scale: f32) -> i32 {
        /// From 2^23 on a float has no fraction, so a sum that large is
        /// rounded by the addition itself.
        const WHOLE: f32 = 8_388_608.0;
        let x = (x * scale).clamp(-scale, if scale == TOP { TOP } else { scale - 1.0 });
        let whole = if x.abs() < WHOLE { (x.abs() + WHOLE - WHOLE).copysign(x) } else { x };
        whole as i32 // saturates at 2^31, and NaN gives 0
    }

    fn clean(x: f32) -> f32 {
        if x.is_nan() { 0.0 } else { x.clamp(-LIMIT, LIMIT) }
    }
}

/// The conversions four samples at a time. Both functions return how many
/// samples they did.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
mod simd {
    use super::{LIMIT, Sample, TOP};
    use core::arch::x86_64::*;

    pub fn to_f32(kind: Sample, bytes: &[u8], out: &mut [f32]) -> usize {
        // SAFETY: SSE2 is there (see the module's cfg), and nothing in this
        // block touches memory except through `load`.
        unsafe {
            let zero = _mm_setzero_si128();
            let top = |x| _mm_mul_ps(_mm_cvtepi32_ps(x), _mm_set1_ps(1.0 / TOP));
            match kind {
                Sample::U8 => each(bytes, out, |b: &[u8; 4]| {
                    let x = _mm_unpacklo_epi8(zero, _mm_cvtsi32_si128(i32::from_le_bytes(*b)));
                    top(_mm_xor_si128(_mm_unpacklo_epi16(zero, x), _mm_set1_epi32(i32::MIN)))
                }),
                Sample::I16 => each(bytes, out, |b: &[u8; 8]| {
                    top(_mm_unpacklo_epi16(zero, _mm_cvtsi64_si128(i64::from_le_bytes(*b))))
                }),
                Sample::I24 => each(bytes, out, |b: &[u8; 12]| {
                    // Each value with the byte before it, which is masked off.
                    let [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11] = *b;
                    let at = |b| i32::from_le_bytes(b);
                    let x = _mm_set_epi32(at([b8, b9, b10, b11]), at([b5, b6, b7, b8]), at([b2, b3, b4, b5]), at([0, b0, b1, b2]));
                    top(_mm_and_si128(x, _mm_set1_epi32(!0xFF)))
                }),
                Sample::I32 => each(bytes, out, |b: &[u8; 16]| top(load(b))),
                Sample::F32 => each(bytes, out, |b: &[u8; 16]| clean(_mm_castsi128_ps(load(b)))),
            }
        }
    }

    pub fn from_f32(kind: Sample, samples: &[f32], out: &mut [u8]) -> usize {
        // SAFETY: SSE2 is there (see the module's cfg), and nothing in this
        // block touches memory except through `store`.
        unsafe {
            match kind {
                Sample::U8 => each_back(samples, out, |x| {
                    let x = _mm_add_epi32(round(x, 128.0), _mm_set1_epi32(128));
                    let x = _mm_packs_epi32(x, x);
                    _mm_cvtsi128_si32(_mm_packus_epi16(x, x)).to_le_bytes()
                }),
                Sample::I16 => each_back(samples, out, |x| {
                    let x = round(x, 32768.0);
                    _mm_cvtsi128_si64(_mm_packs_epi32(x, x)).to_le_bytes()
                }),
                Sample::I24 => each_back(samples, out, |x| {
                    // Two values make 48 bits in each half, then the halves meet.
                    let x = round(x, 8_388_608.0);
                    let low = _mm_and_si128(x, _mm_set1_epi64x(0xFF_FFFF));
                    let high = _mm_srli_epi64::<8>(_mm_and_si128(x, _mm_set1_epi64x(0xFF_FFFF << 32)));
                    let pairs = _mm_or_si128(low, high);
                    let first = _mm_cvtsi128_si64(pairs) as u64;
                    let second = _mm_cvtsi128_si64(_mm_unpackhi_epi64(pairs, pairs)) as u64;
                    let [a, b, c, d, e, f, g, h] = (first | second << 48).to_le_bytes();
                    let [i, j, k, l] = ((second >> 16) as u32).to_le_bytes();
                    [a, b, c, d, e, f, g, h, i, j, k, l]
                }),
                Sample::I32 => each_back(samples, out, |x| store(round(x, TOP))),
                Sample::F32 => each_back(samples, out, |x| store(_mm_castps_si128(clean(x)))),
            }
        }
    }

    #[inline(always)]
    fn each<const N: usize>(bytes: &[u8], out: &mut [f32], f: impl Fn(&[u8; N]) -> __m128) -> usize {
        let out = out.as_chunks_mut::<4>().0;
        for (b, x) in bytes.as_chunks::<N>().0.iter().zip(out.iter_mut()) {
            // SAFETY: `x` is four floats; the store needs no alignment.
            unsafe { _mm_storeu_ps(x.as_mut_ptr(), f(b)) }
        }
        out.len() * 4
    }

    #[inline(always)]
    fn each_back<const N: usize>(samples: &[f32], out: &mut [u8], f: impl Fn(__m128) -> [u8; N]) -> usize {
        let samples = samples.as_chunks::<4>().0;
        for (x, b) in samples.iter().zip(out.as_chunks_mut::<N>().0) {
            // SAFETY: `x` is four floats; the load needs no alignment.
            *b = f(unsafe { _mm_loadu_ps(x.as_ptr()) });
        }
        samples.len() * 4
    }

    #[inline(always)]
    fn load(b: &[u8; 16]) -> __m128i {
        // SAFETY: 16 bytes are there; the load needs no alignment.
        unsafe { _mm_loadu_si128(b.as_ptr().cast()) }
    }

    #[inline(always)]
    fn store(x: __m128i) -> [u8; 16] {
        let mut b = [0; 16];
        // SAFETY: 16 bytes are there; the store needs no alignment.
        unsafe { _mm_storeu_si128(b.as_mut_ptr().cast(), x) };
        b
    }

    /// `x * scale` to nearest, ties to even, within `-scale..scale`; NaN
    /// gives 0. The conversion answers i32::MIN for 2^31, which turning
    /// every bit over makes i32::MAX.
    #[inline(always)]
    fn round(x: __m128, scale: f32) -> __m128i {
        let max = if scale == TOP { TOP } else { scale - 1.0 };
        // SAFETY: SSE2 is there (see the module's cfg); no memory is touched.
        unsafe {
            let x = _mm_mul_ps(_mm_and_ps(x, _mm_cmpord_ps(x, x)), _mm_set1_ps(scale));
            let x = _mm_min_ps(_mm_max_ps(x, _mm_set1_ps(-scale)), _mm_set1_ps(max));
            _mm_xor_si128(_mm_cvtps_epi32(x), _mm_castps_si128(_mm_cmpge_ps(x, _mm_set1_ps(TOP))))
        }
    }

    #[inline(always)]
    fn clean(x: __m128) -> __m128 {
        // SAFETY: SSE2 is there (see the module's cfg); no memory is touched.
        unsafe {
            let x = _mm_and_ps(x, _mm_cmpord_ps(x, x));
            _mm_min_ps(_mm_max_ps(x, _mm_set1_ps(-LIMIT)), _mm_set1_ps(LIMIT))
        }
    }
}

/// Without SSE2 the plain conversions do everything.
#[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
mod simd {
    pub fn to_f32(_: super::Sample, _: &[u8], _: &mut [f32]) -> usize {
        0
    }

    pub fn from_f32(_: super::Sample, _: &[f32], _: &mut [u8]) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;
    use std::{assert_eq, vec};

    const KINDS: [Sample; 5] = [Sample::U8, Sample::I16, Sample::I24, Sample::I32, Sample::F32];

    /// Floats that conversions trip over, in every kind's scale.
    fn hard() -> Vec<f32> {
        let mut v = vec![0.0, -0.0, f32::NAN, -f32::NAN, f32::from_bits(0x7F80_0001), f32::INFINITY, f32::NEG_INFINITY];
        v.extend([f32::MAX, f32::MIN, f32::MIN_POSITIVE, f32::from_bits(1), f32::from_bits(0x8000_0001), LIMIT, -LIMIT]);
        v.extend([LIMIT.next_up(), -LIMIT.next_up(), 1.0, -1.0, 1f32.next_down(), 1f32.next_up(), -1f32.next_up()]);
        for scale in [128.0, 32768.0, 8_388_608.0, TOP] {
            for x in [0.5, 1.5, 2.5, 3.5, scale / 2.0 + 0.5, scale - 1.5, scale - 1.0, scale - 0.5, scale, scale + 0.5, scale + 1.0] {
                v.extend([x / scale, -x / scale, (x / scale).next_up(), (-x / scale).next_down()]);
            }
        }
        v
    }

    fn random(state: &mut u32) -> u32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        *state
    }

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    /// Bytes to floats and back must give the same bytes.
    fn round_trip(kind: Sample, bytes: &[u8]) {
        let mut floats = vec![0.0; bytes.len() / kind.bytes()];
        let mut back = vec![0; bytes.len()];
        to_f32(kind, bytes, &mut floats);
        from_f32(kind, &floats, &mut back);
        assert!(back == bytes, "{kind:?}");
    }

    #[test]
    fn integers_survive_the_round_trip() {
        round_trip(Sample::U8, &(0..=255).collect::<Vec<u8>>());
        round_trip(Sample::I16, &(0..=u16::MAX).flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
        for block in 0..256u32 {
            let values = (block << 16)..(block + 1) << 16;
            round_trip(Sample::I24, &values.flat_map(|x| [x as u8, (x >> 8) as u8, (x >> 16) as u8]).collect::<Vec<u8>>());
        }
        // Of the 32-bit ones, those with at most 24 significant bits.
        let mut state = 7;
        let mut values = vec![i32::MIN, i32::MAX - 127, 0, 1, -1, 0xFF_FFFF, -0xFF_FFFF, 1 << 30];
        values.extend((0..100_000).map(|_| {
            let shift = random(&mut state) % 9;
            (random(&mut state) as i32 >> 8) << shift
        }));
        round_trip(Sample::I32, &values.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>());
    }

    #[test]
    fn integers_have_the_right_values() {
        let one = |kind, bytes: &[u8]| {
            let mut out = [9.0];
            to_f32(kind, bytes, &mut out);
            out[0]
        };
        for x in 0..=255u8 {
            assert_eq!(one(Sample::U8, &[x]), (f32::from(x) - 128.0) / 128.0);
        }
        for x in i16::MIN..=i16::MAX {
            assert_eq!(one(Sample::I16, &x.to_le_bytes()), f32::from(x) / 32768.0);
        }
        assert_eq!(one(Sample::I24, &[0xFF, 0xFF, 0x7F]), 8_388_607.0 / 8_388_608.0);
        assert_eq!(one(Sample::I24, &[0, 0, 0x80]), -1.0);
        assert_eq!(one(Sample::I24, &[0xFF, 0xFF, 0xFF]), -1.0 / 8_388_608.0);
        assert_eq!(one(Sample::I32, &i32::MAX.to_le_bytes()), 1.0);
        assert_eq!(one(Sample::I32, &0x0100_0001i32.to_le_bytes()), 16_777_216.0 / TOP); // a tie, to even
        assert_eq!(one(Sample::I32, &0x0100_0003i32.to_le_bytes()), 16_777_220.0 / TOP);
        assert_eq!(one(Sample::F32, &f32::NAN.to_le_bytes()).to_bits(), 0);
        assert_eq!(one(Sample::F32, &f32::NEG_INFINITY.to_le_bytes()), -LIMIT);
        assert_eq!(one(Sample::F32, &(-0.0f32).to_le_bytes()).to_bits(), (-0.0f32).to_bits());
        assert_eq!(one(Sample::F32, &3.5f32.to_le_bytes()), 3.5);
    }

    #[test]
    fn floats_round_to_even_and_saturate() {
        let one = |kind: Sample, x: f32| {
            let mut out = [0; 4];
            from_f32(kind, &[x], &mut out[..kind.bytes()]);
            i32::from_le_bytes(out)
        };
        for (x, want) in [(0.5, 0), (1.5, 2), (2.5, 2), (-0.5, 0), (-1.5, -2), (32766.5, 32766), (32767.5, 32767), (-32769.0, -32768)] {
            assert_eq!(one(Sample::I16, x / 32768.0) as i16, want, "{x}");
        }
        let halves = [(0.5 / 128.0, 0x80), (1.5 / 128.0, 0x82)];
        for (x, want) in [(0.0, 0x80), (1.0, 255), (-1.0, 0), (9.0, 255), (-9.0, 0), (f32::NAN, 0x80)].into_iter().chain(halves) {
            assert_eq!(one(Sample::U8, x), want, "{x}");
        }
        assert_eq!(one(Sample::I24, 1.0), 0x7F_FFFF);
        assert_eq!(one(Sample::I24, f32::NEG_INFINITY), 0x80_0000);
        assert_eq!(one(Sample::I32, 1.0), i32::MAX);
        assert_eq!(one(Sample::I32, 1f32.next_down()), i32::MAX - 127);
        assert_eq!(one(Sample::I32, f32::INFINITY), i32::MAX);
        assert_eq!(one(Sample::I32, -1.0), i32::MIN);
        assert_eq!(one(Sample::I32, f32::MIN), i32::MIN);
        assert_eq!(one(Sample::I32, f32::NAN), 0);
        assert_eq!(f32::from_bits(one(Sample::F32, 7.25) as u32), 7.25);
        assert_eq!(f32::from_bits(one(Sample::F32, f32::INFINITY) as u32), LIMIT);
        assert_eq!(one(Sample::F32, f32::NAN), 0);
    }

    #[test]
    fn plain_and_sse2_agree() {
        let mut state = 0x1234_5678;
        let hard = hard();
        for kind in KINDS {
            let size = kind.bytes();
            for round in 0..40 {
                for n in 0..70 {
                    // Random bits, or floats near where the integers end.
                    let floats: Vec<f32> = (0..n)
                        .map(|_| match (round + random(&mut state)) % 3 {
                            0 => hard[random(&mut state) as usize % hard.len()],
                            1 => f32::from_bits(random(&mut state)),
                            _ => random(&mut state) as i32 as f32 / TOP * 1.1,
                        })
                        .collect();
                    let start = round as usize % 5;
                    let mut fast = vec![0xAA; start + n * size];
                    let mut plain = fast.clone();
                    from_f32(kind, &floats, &mut fast[start..]);
                    scalar::from_f32(kind, &floats, &mut plain[start..]);
                    assert_eq!(fast, plain, "{kind:?} {floats:?}");

                    let mut bytes: Vec<u8> = (0..start + n * size).map(|_| random(&mut state) as u8).collect();
                    if kind == Sample::F32 && round % 2 == 0 {
                        for (b, x) in bytes[start..].as_chunks_mut::<4>().0.iter_mut().zip(&floats) {
                            *b = x.to_le_bytes();
                        }
                    }
                    let (mut fast, mut plain) = (vec![9.0; n], vec![9.0; n]);
                    to_f32(kind, &bytes[start..], &mut fast);
                    scalar::to_f32(kind, &bytes[start..], &mut plain);
                    assert_eq!(bits(&fast), bits(&plain), "{kind:?} {bytes:?}");
                    assert!(fast.iter().all(|x| x.abs() <= LIMIT));
                }
            }
            #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
            assert_eq!(simd::to_f32(kind, &vec![0; 70 * size], &mut [0.0; 70]), 68);
        }
    }

    #[test]
    fn lengths_that_do_not_match() {
        for kind in KINDS {
            let size = kind.bytes();
            let mut out = [5.0; 9];
            to_f32(kind, &vec![0; 7 * size + size - 1], &mut out);
            assert!(out[..7].iter().all(|x| *x != 5.0) && out[7..] == [5.0; 2]);
            to_f32(kind, &[], &mut out);
            to_f32(kind, &[0; 40], &mut []);

            let mut bytes = vec![0xAA; 6 * size + size - 1];
            from_f32(kind, &[0.0; 20], &mut bytes);
            assert!(bytes[6 * size..].iter().all(|b| *b == 0xAA));
            let mut bytes = vec![0xAA; 9 * size];
            from_f32(kind, &[0.0; 5], &mut bytes);
            assert!(bytes[4 * size..5 * size] != vec![0xAA; size] && bytes[5 * size..].iter().all(|b| *b == 0xAA));
            from_f32(kind, &[], &mut bytes);
            from_f32(kind, &[0.0; 5], &mut []);
        }
    }
}
