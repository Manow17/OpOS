//! Adding a stream to a mix: channels through a matrix, a volume that may
//! ramp.
//!
//! The mixer runs this for every stream of every period, so there is an
//! SSE2 version next to the plain one. Both compute each output sample in
//! the same order and give the same bits; the plain one takes the frames
//! the vectors leave over.

/// The most channels a stream has.
const MAX: usize = 8;

/// How the channels of a stream reach the channels of a mix: `gains[to][from]`.
/// Rows beyond `to` and columns beyond `from` count for nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    pub from: usize,
    pub to: usize,
    pub gains: [[f32; MAX]; 2],
}

/// A gain that moves in a straight line over the frames of one call. The
/// last frame has `to` exactly and the first is one step after `from`, so
/// the next call goes on from `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub from: f32,
    pub to: f32,
}

/// The mask bit of the low frequency (subwoofer) channel.
const LFE: usize = 3;
/// What a layout has without a mask, by its channels: mono, stereo, 3.0,
/// quad, 5.0, 5.1, 6.1 and 7.1.
const LAYOUTS: [u32; MAX] = [0x4, 0x3, 0x7, 0x33, 0x37, 0x3F, 0x13F, 0x63F];
/// A gain of 1 in [`SPEAKERS`].
const UNIT: u32 = 10_000_000;
/// How much of each speaker goes left and right, in the order of the mask's
/// bits: front left and right, centre, low frequency, back left and right,
/// left and right of centre, back centre, side left and right. All but the
/// low one keep their power, cos and sin of an angle: 45 degrees for the
/// centres, 31.5 for the back, 22.5 beside the centre, 24 for the sides.
const SPEAKERS: [[u32; 2]; 11] = [
    [UNIT, 0],
    [0, UNIT],
    [7_071_068, 7_071_068],
    [1_000_000, 1_000_000],
    [8_526_402, 5_224_986],
    [5_224_986, 8_526_402],
    [9_238_795, 3_826_834],
    [3_826_834, 9_238_795],
    [7_071_068, 7_071_068],
    [9_135_455, 4_067_366],
    [4_067_366, 9_135_455],
];

impl Matrix {
    /// Windows's folding of 1 to 8 channels to 1 or 2. `mask` says which
    /// speakers the channels are for (the SPEAKER_* bits of
    /// WAVEFORMATEXTENSIBLE, lowest first); 0 means the usual layout.
    ///
    /// Measured on Windows 11 (build 26300) with the Audio Resampler DSP
    /// (resampledmo.dll), the converter documented for shared streams, by
    /// feeding it impulses; the rule below gives its gains exactly for
    /// every mask of the eleven speakers it knows:
    ///
    /// * To stereo each speaker has a share left and right ([`SPEAKERS`]).
    ///   To mono all count alike, the low frequency channel a fifth.
    /// * Speakers above the listener (bits 11 and up) are silent.
    /// * All gains are divided by the louder side's sum, so nothing can
    ///   clip, and rounded to thousandths.
    /// * One channel goes to both sides at 1 and two make mono at a half
    ///   each, whatever their mask.
    ///
    /// Windows refuses a mask with more or fewer speakers than channels;
    /// here such a stream gets the usual layout. Counts out of range give a
    /// matrix that adds nothing.
    pub fn standard(channels: usize, mask: u32, to: usize) -> Matrix {
        let mut matrix = Matrix { from: channels, to, gains: [[0.0; MAX]; 2] };
        if !matrix.valid() {
            return matrix;
        }
        match (channels, to) {
            (1, 2) => matrix.gains = [[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]; 2],
            (2, 1) => matrix.gains[0][..2].fill(0.5),
            _ => {
                let mask = if mask.count_ones() as usize == channels { mask } else { LAYOUTS[channels - 1] };
                let mut shares = [[0; MAX]; 2];
                for (channel, speaker) in (0..32).filter(|bit| mask >> bit & 1 != 0).enumerate() {
                    let share = match SPEAKERS.get(speaker) {
                        Some(share) if to == 2 => *share,
                        Some(_) if speaker == LFE => [UNIT / 5, 0],
                        Some(_) => [UNIT, 0],
                        None => [0, 0],
                    };
                    (shares[0][channel], shares[1][channel]) = (share[0], share[1]);
                }
                let sum = shares.iter().map(|side| side.iter().sum()).fold(1, u32::max);
                for (gain, share) in matrix.gains.as_flattened_mut().iter_mut().zip(shares.as_flattened()) {
                    let thousandths = (2000 * u64::from(*share) + u64::from(sum)) / (2 * u64::from(sum));
                    *gain = thousandths as f32 / 1000.0;
                }
            }
        }
        matrix
    }

    /// Adds `input` to `out` through the matrix, times the gain. Both are
    /// interleaved; if they differ in length, the smaller number of whole
    /// frames counts. A stream alone at gain 1, straight through into
    /// silence, comes out as it went in.
    pub fn mix(&self, gain: Ramp, input: &[f32], out: &mut [f32]) {
        if !self.valid() {
            return;
        }
        let n = (input.len() / self.from).min(out.len() / self.to);
        if n == 0 {
            return;
        }
        let (input, out) = (&input[..n * self.from], &mut out[..n * self.to]);
        let line = Line { to: gain.to, step: (gain.to - gain.from) / n as f32 };
        let done = simd::mix(self, line, input, out);
        self.mix_plain(line, &input[done * self.from..], &mut out[done * self.to..]);
    }

    fn valid(&self) -> bool {
        (1..=MAX).contains(&self.from) && (1..=2).contains(&self.to)
    }

    /// The last frames of a mix, one at a time.
    fn mix_plain(&self, line: Line, input: &[f32], out: &mut [f32]) {
        let left = (0..input.len() / self.from).rev();
        for ((x, y), left) in input.chunks_exact(self.from).zip(out.chunks_exact_mut(self.to)).zip(left) {
            let gain = line.to - line.step * left as f32;
            for (y, gains) in y.iter_mut().zip(&self.gains) {
                let mut sum = x[0] * gains[0];
                for (x, g) in x.iter().zip(gains).skip(1) {
                    sum += x * g;
                }
                *y += sum * gain;
            }
        }
    }
}

/// A [`Ramp`] over a known number of frames: a frame with `left` more after
/// it has the gain `to - step * left`.
#[derive(Clone, Copy)]
struct Line {
    to: f32,
    step: f32,
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
mod simd {
    use super::{Line, MAX, Matrix};
    use core::arch::x86_64::*;

    /// Mixes what fills whole vectors and returns how many frames it did.
    pub fn mix(matrix: &Matrix, line: Line, input: &[f32], out: &mut [f32]) -> usize {
        // The frames left are counted in 32 bits.
        if out.len() > i32::MAX as usize {
            return 0;
        }
        macro_rules! pick {
            ($($from:literal)*) => {
                match (matrix.from, matrix.to) {
                    $(($from, 1) => run::<$from, 1>(&matrix.gains, line, input, out),
                      ($from, _) => run::<$from, 2>(&matrix.gains, line, input, out),)*
                    _ => 0,
                }
            };
        }
        pick!(1 2 3 4 5 6 7 8)
    }

    /// Four output samples at a time: two stereo frames or four mono ones.
    /// Lane `l` is output channel `l % TO` of the vector's frame `l / TO`.
    fn run<const FROM: usize, const TO: usize>(gains: &[[f32; MAX]; 2], line: Line, input: &[f32], out: &mut [f32]) -> usize {
        let frames = 4 / TO;
        let total = out.len() / TO;
        let out = out.as_chunks_mut::<4>().0;
        // SAFETY: SSE2 is there (see the module's cfg); the only memory the
        // intrinsics touch is `y`, four floats, without needing alignment.
        unsafe {
            let columns: [__m128; FROM] =
                core::array::from_fn(|j| _mm_set_ps(gains[3 % TO][j], gains[2 % TO][j], gains[1 % TO][j], gains[0][j]));
            let (to, step) = (_mm_set1_ps(line.to), _mm_set1_ps(line.step));
            let last = total as i32 - 1;
            let mut left = _mm_set_epi32(last - (3 / TO) as i32, last - (2 / TO) as i32, last - (1 / TO) as i32, last);
            for (x, y) in input.chunks_exact(FROM * frames).zip(out.iter_mut()) {
                let channel = |j: usize| _mm_set_ps(x[3 / TO * FROM + j], x[2 / TO * FROM + j], x[1 / TO * FROM + j], x[j]);
                let mut sum = _mm_mul_ps(channel(0), columns[0]);
                for (j, column) in columns.iter().enumerate().skip(1) {
                    sum = _mm_add_ps(sum, _mm_mul_ps(channel(j), *column));
                }
                let gain = _mm_sub_ps(to, _mm_mul_ps(step, _mm_cvtepi32_ps(left)));
                _mm_storeu_ps(y.as_mut_ptr(), _mm_add_ps(_mm_loadu_ps(y.as_ptr()), _mm_mul_ps(sum, gain)));
                left = _mm_sub_epi32(left, _mm_set1_epi32(frames as i32));
            }
        }
        out.len() * frames
    }
}

/// Without SSE2 the plain version does everything.
#[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
mod simd {
    pub fn mix(_: &super::Matrix, _: super::Line, _: &[f32], _: &mut [f32]) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{Sample, from_f32, to_f32};
    use std::vec::Vec;
    use std::{assert_eq, vec};

    const ONE: Ramp = Ramp { from: 1.0, to: 1.0 };

    /// Channels, mask, the gains to the left, to the right, and to mono.
    type Case = (usize, u32, &'static [u32], &'static [u32], &'static [u32]);

    /// What the Audio Resampler DSP gave, in thousandths.
    #[rustfmt::skip]
    const MEASURED: &[Case] = &[
        (1, 0x0, &[1000], &[1000], &[1000]), // no mask
        (1, 0x4, &[1000], &[1000], &[1000]), // mono FC
        (1, 0x1, &[1000], &[1000], &[1000]), // 1 FL
        (1, 0x8, &[1000], &[1000], &[1000]), // 1 LFE
        (1, 0x10, &[1000], &[1000], &[1000]), // 1 BL
        (1, 0x800, &[1000], &[1000], &[0]), // 1 TC
        (2, 0x0, &[1000, 0], &[0, 1000], &[500, 500]), // no mask
        (2, 0x3, &[1000, 0], &[0, 1000], &[500, 500]), // stereo
        (2, 0xc, &[876, 124], &[876, 124], &[500, 500]), // FC LFE
        (2, 0x30, &[620, 380], &[380, 620], &[500, 500]), // BL BR
        (2, 0x600, &[692, 308], &[308, 692], &[500, 500]), // SL SR
        (2, 0xc0, &[707, 293], &[293, 707], &[500, 500]), // FLC FRC
        (2, 0x5, &[586, 414], &[0, 414], &[500, 500]), // FL FC
        (2, 0x110, &[547, 453], &[335, 453], &[500, 500]), // BL BC
        (3, 0x0, &[586, 0, 414], &[0, 586, 414], &[333, 333, 333]), // no mask
        (3, 0x7, &[586, 0, 414], &[0, 586, 414], &[333, 333, 333]), // 3.0
        (3, 0xb, &[909, 0, 91], &[0, 909, 91], &[455, 455, 91]), // 2.1
        (3, 0x103, &[586, 0, 414], &[0, 586, 414], &[333, 333, 333]), // FL FR BC
        (4, 0x0, &[421, 0, 359, 220], &[0, 421, 220, 359], &[250, 250, 250, 250]), // no mask
        (4, 0x33, &[421, 0, 359, 220], &[0, 421, 220, 359], &[250, 250, 250, 250]), // quad back
        (4, 0x603, &[431, 0, 394, 175], &[0, 431, 175, 394], &[250, 250, 250, 250]), // quad side
        (4, 0x107, &[414, 0, 293, 293], &[0, 414, 293, 293], &[250, 250, 250, 250]), // 4.0 surround
        (4, 0xf, &[553, 0, 391, 55], &[0, 553, 391, 55], &[313, 313, 313, 63]), // 3.1
        (4, 0xc3, &[434, 0, 401, 166], &[0, 434, 166, 401], &[250, 250, 250, 250]), // FL FR FLC FRC
        (5, 0x0, &[324, 0, 229, 277, 170], &[0, 324, 229, 170, 277], &[200, 200, 200, 200, 200]), // no mask
        (5, 0x37, &[324, 0, 229, 277, 170], &[0, 324, 229, 170, 277], &[200, 200, 200, 200, 200]), // 5.0 back
        (5, 0x607, &[330, 0, 234, 302, 134], &[0, 330, 234, 134, 302], &[200, 200, 200, 200, 200]), // 5.0 side
        (5, 0x10f, &[398, 0, 281, 40, 281], &[0, 398, 281, 40, 281], &[238, 238, 238, 48, 238]), // 4.1
        (5, 0x3b, &[404, 0, 40, 344, 211], &[0, 404, 40, 211, 344], &[238, 238, 48, 238, 238]), // quad+LFE
        (6, 0x0, &[314, 0, 222, 31, 268, 164], &[0, 314, 222, 31, 164, 268], &[192, 192, 192, 38, 192, 192]), // no mask
        (6, 0x3f, &[314, 0, 222, 31, 268, 164], &[0, 314, 222, 31, 164, 268], &[192, 192, 192, 38, 192, 192]), // 5.1 back
        (6, 0x60f, &[320, 0, 226, 32, 292, 130], &[0, 320, 226, 32, 130, 292], &[192, 192, 192, 38, 192, 192]), // 5.1 side
        (6, 0x137, &[264, 0, 187, 225, 138, 187], &[0, 264, 187, 138, 225, 187], &[167, 167, 167, 167, 167, 167]), // 6.0
        (6, 0x633, &[271, 0, 231, 141, 247, 110], &[0, 271, 141, 231, 110, 247], &[167, 167, 167, 167, 167, 167]), // BL BR SL SR FL FR
        (7, 0x0, &[257, 0, 182, 26, 219, 134, 182], &[0, 257, 182, 26, 134, 219, 182], &[161, 161, 161, 32, 161, 161, 161]), // no mask
        (7, 0x13f, &[257, 0, 182, 26, 219, 134, 182], &[0, 257, 182, 26, 134, 219, 182], &[161, 161, 161, 32, 161, 161, 161]), // 6.1 back
        (7, 0x70f, &[261, 0, 184, 26, 184, 238, 106], &[0, 261, 184, 26, 184, 106, 238], &[161, 161, 161, 32, 161, 161, 161]), // 6.1 side
        (7, 0x637, &[227, 0, 161, 194, 119, 208, 92], &[0, 227, 161, 119, 194, 92, 208], &[143, 143, 143, 143, 143, 143, 143]), // 7.0
        (7, 0xf7, &[228, 0, 161, 194, 119, 211, 87], &[0, 228, 161, 119, 194, 87, 211], &[143, 143, 143, 143, 143, 143, 143]), // 7.0 wide
        (8, 0x0, &[222, 0, 157, 22, 189, 116, 203, 90], &[0, 222, 157, 22, 116, 189, 90, 203], &[139, 139, 139, 28, 139, 139, 139, 139]), // no mask
        (8, 0x63f, &[222, 0, 157, 22, 189, 116, 203, 90], &[0, 222, 157, 22, 116, 189, 90, 203], &[139, 139, 139, 28, 139, 139, 139, 139]), // 7.1 side
        (8, 0xff, &[223, 0, 158, 22, 190, 116, 206, 85], &[0, 223, 158, 22, 116, 190, 85, 206], &[139, 139, 139, 28, 139, 139, 139, 139]), // 7.1 wide
        (8, 0x6cf, &[226, 0, 159, 23, 208, 86, 206, 92], &[0, 226, 159, 23, 86, 208, 92, 206], &[139, 139, 139, 28, 139, 139, 139, 139]), // 5.1 side + wide
        (8, 0x73b, &[222, 0, 22, 189, 116, 157, 203, 90], &[0, 222, 22, 116, 189, 157, 90, 203], &[139, 139, 28, 139, 139, 139, 139, 139]), // FL FR LFE BL BR BC SL SR
    ];

    fn thousandths(row: &[f32]) -> Vec<u32> {
        row.iter().map(|g| (g * 1000.0).round() as u32).collect()
    }

    #[test]
    fn folds_as_windows_does() {
        for (channels, mask, left, right, mono) in MEASURED {
            let (stereo, one) = (Matrix::standard(*channels, *mask, 2), Matrix::standard(*channels, *mask, 1));
            assert_eq!(thousandths(&stereo.gains[0][..*channels]), *left, "{channels} {mask:#x} left");
            assert_eq!(thousandths(&stereo.gains[1][..*channels]), *right, "{channels} {mask:#x} right");
            assert_eq!(thousandths(&one.gains[0][..*channels]), *mono, "{channels} {mask:#x} mono");
        }
    }

    /// The same for all 1,980 masks of up to eight of the eleven speakers,
    /// to mono and stereo: an FNV-1a hash of the measured thousandths.
    #[test]
    fn folds_every_mask_as_windows_does() {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for mask in 1..0x800u32 {
            let channels = mask.count_ones() as usize;
            for to in 1..=2 {
                if channels <= MAX {
                    let matrix = Matrix::standard(channels, mask, to);
                    for gain in matrix.gains[..to].iter().flat_map(|row| thousandths(&row[..channels])) {
                        hash = (hash ^ u64::from(gain)).wrapping_mul(0x100_0000_01b3);
                    }
                }
            }
        }
        assert_eq!(hash, 0xaa7c_1659_9220_d4d4);
    }

    #[test]
    fn odd_layouts() {
        for (channels, mask) in [(2, 0x7), (6, 0x3), (6, 0x63F), (8, u32::MAX), (3, 0x8000_0000)] {
            for to in 1..=2 {
                assert_eq!(Matrix::standard(channels, mask, to), Matrix::standard(channels, 0, to));
            }
        }
        // A speaker Windows has no name for counts and is silent.
        assert_eq!(Matrix::standard(3, 0x8_0003, 2).gains[0][..3], [1.0, 0.0, 0.0]);
        for (channels, to) in [(0, 2), (9, 2), (usize::MAX, 1), (2, 0), (2, 3), (0, 0)] {
            let matrix = Matrix::standard(channels, 3, to);
            assert_eq!(matrix.gains, [[0.0; MAX]; 2]);
            let mut out = [1.0; 32];
            matrix.mix(ONE, &[1.0; 32], &mut out);
            assert_eq!(out, [1.0; 32]);
        }
    }

    #[test]
    fn a_stream_alone_is_passed_on_exactly() {
        let bytes: Vec<u8> = (0..=u16::MAX).flat_map(u16::to_le_bytes).collect();
        let mut floats = vec![0.0; 65536];
        to_f32(Sample::I16, &bytes, &mut floats);
        for channels in 1..=2 {
            let mut mix = vec![0.0; 65536];
            Matrix::standard(channels, 0, channels).mix(ONE, &floats, &mut mix);
            assert_eq!(mix, floats);
            let mut back = vec![0; bytes.len()];
            from_f32(Sample::I16, &mix, &mut back);
            assert!(back == bytes);
        }
    }

    #[test]
    fn ramps_end_where_the_next_begins() {
        let mono = Matrix::standard(1, 0, 1);
        let mut out = [0.0; 8];
        mono.mix(Ramp { from: 0.0, to: 1.0 }, &[1.0; 8], &mut out);
        assert_eq!(out, [0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0]);
        // Whatever the numbers, the last frame has the gain asked for, and
        // a gain that does not move is exact everywhere.
        for n in 1..40 {
            let mut out = vec![0.0; n];
            mono.mix(Ramp { from: 0.123, to: 0.7 }, &vec![1.0; n], &mut out);
            assert_eq!(out[n - 1], 0.7);
            assert!(out.is_sorted() && out[0] > 0.123);
            let mut out = vec![0.0; n];
            mono.mix(Ramp { from: 0.7, to: 0.7 }, &vec![1.0; n], &mut out);
            assert_eq!(out, vec![0.7; n]);
        }
    }

    #[test]
    fn adds_and_ignores_loose_ends() {
        let mut out = [1.0; 7];
        Matrix::standard(2, 0, 2).mix(Ramp { from: 0.5, to: 0.5 }, &[2.0, 4.0, 6.0, 8.0, 10.0], &mut out);
        assert_eq!(out, [2.0, 3.0, 4.0, 5.0, 1.0, 1.0, 1.0]);
        Matrix::standard(1, 0, 2).mix(ONE, &[1.0; 9], &mut out);
        assert_eq!(out, [3.0, 4.0, 5.0, 6.0, 2.0, 2.0, 1.0]);
        Matrix::standard(6, 0, 2).mix(ONE, &[1.0; 5], &mut out);
        Matrix::standard(6, 0, 2).mix(ONE, &[], &mut []);
        assert_eq!(out, [3.0, 4.0, 5.0, 6.0, 2.0, 2.0, 1.0]);
    }

    /// Bit for bit, except that one NaN is as good as another.
    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| if x.is_nan() { f32::NAN.to_bits() } else { x.to_bits() }).collect()
    }

    #[test]
    fn plain_and_sse2_agree() {
        let mut state = 99u32;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for from in 1..=MAX {
            for to in 1..=2 {
                for n in 0..70 {
                    for hostile in [false, true] {
                        let mut value = || match hostile {
                            true => f32::from_bits(random()),
                            false => random() as i32 as f32 / 2_147_483_648.0,
                        };
                        let mut gains = [[0.0; MAX]; 2];
                        gains.as_flattened_mut().fill_with(&mut value);
                        let (input, before): (Vec<f32>, Vec<f32>) =
                            ((0..n * from).map(|_| value()).collect(), (0..n * to).map(|_| value()).collect());
                        let start = value();
                        for ramp in [Ramp { from: start, to: value() }, Ramp { from: start, to: start }] {
                            let matrix = Matrix { from, to, gains };
                            let (mut fast, mut plain) = (before.clone(), before.clone());
                            matrix.mix(ramp, &input, &mut fast);
                            let line = Line { to: ramp.to, step: (ramp.to - ramp.from) / n as f32 };
                            matrix.mix_plain(line, &input, &mut plain);
                            assert_eq!(bits(&fast), bits(&plain), "{from} to {to}, {n} frames");
                        }
                    }
                }
            }
        }
    }
}
