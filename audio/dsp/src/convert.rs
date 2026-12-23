//! Integer and `f32` samples: `x / 2^(bits-1)` one way, scaled, rounded and
//! saturated the other, so that whatever fits an `f32` (up to 24 bits)
//! comes back as it was.

/// How a sample lies in memory: little-endian, [`Sample::I24`] in 3 bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sample {
    /// Unsigned, 128 is silence.
    U8,
    I16,
    I24,
    I32,
    F32,
}

impl Sample {
    /// Bytes of one sample.
    pub const fn bytes(self) -> usize {
        match self {
            Sample::U8 => 1,
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::I32 | Sample::F32 => 4,
        }
    }
}

const I16: f32 = 32_768.0;
const I24: f32 = 8_388_608.0;
const I32: f32 = 2_147_483_648.0;

/// Reads `bytes` as samples of `kind` into `out`. Both hold the same
/// samples; if one is shorter, it decides. `f32` samples keep their value
/// even beyond 1 (only [`from_f32`] to integers saturates); NaN gives 0.
pub fn to_f32(kind: Sample, bytes: &[u8], out: &mut [f32]) {
    match kind {
        Sample::U8 => read(bytes, out, |[b]: [u8; 1]| (f32::from(b) - 128.0) / 128.0),
        Sample::I16 => read(bytes, out, |b| f32::from(i16::from_le_bytes(b)) / I16),
        // In the upper three bytes of an i32, so that the sign comes along.
        Sample::I24 => read(bytes, out, |[a, b, c]| (i32::from_le_bytes([0, a, b, c]) >> 8) as f32 / I24),
        Sample::I32 => read(bytes, out, |b| i32::from_le_bytes(b) as f32 / I32),
        Sample::F32 => read(bytes, out, |b| number(f32::from_le_bytes(b))),
    }
}

/// Writes `samples` as samples of `kind` into `out`: scaled, rounded to the
/// nearest (ties to even), saturated; NaN gives 0. The lengths are as in
/// [`to_f32`].
pub fn from_f32(kind: Sample, samples: &[f32], out: &mut [u8]) {
    match kind {
        Sample::U8 => write(samples, out, |x| [(integer(x, 8) + 128) as u8]),
        Sample::I16 => write(samples, out, |x| (integer(x, 16) as i16).to_le_bytes()),
        Sample::I24 => write(samples, out, |x| {
            let [a, b, c, _] = integer(x, 24).to_le_bytes();
            [a, b, c]
        }),
        Sample::I32 => write(samples, out, |x| integer(x, 32).to_le_bytes()),
        Sample::F32 => write(samples, out, |x| number(x).to_le_bytes()),
    }
}

fn read<const N: usize>(bytes: &[u8], out: &mut [f32], f: impl Fn([u8; N]) -> f32) {
    for (o, b) in out.iter_mut().zip(bytes.as_chunks::<N>().0) {
        *o = f(*b);
    }
}

fn write<const N: usize>(samples: &[f32], out: &mut [u8], f: impl Fn(f32) -> [u8; N]) {
    for (o, x) in out.as_chunks_mut::<N>().0.iter_mut().zip(samples) {
        *o = f(*x);
    }
}

fn number(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x }
}

/// `x * 2^(bits-1)` as an integer of `bits` bits. An `f64` holds the product
/// and what truncation leaves of it exactly, so the ties are true ones.
fn integer(x: f32, bits: u32) -> i32 {
    let limit = 1i64 << (bits - 1);
    let scaled = f64::from(x) * limit as f64;
    let whole = scaled as i64; // towards 0, saturated, NaN: 0
    let rest = (scaled - whole as f64).abs();
    let up = rest > 0.5 || (rest == 0.5 && whole & 1 == 1);
    let rounded = if up { whole.saturating_add(if scaled < 0.0 { -1 } else { 1 }) } else { whole };
    rounded.clamp(-limit, limit - 1) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(kind: Sample, bytes: &[u8]) -> Vec<u8> {
        let mut f = vec![0.0; bytes.len() / kind.bytes()];
        to_f32(kind, bytes, &mut f);
        let mut back = vec![0; bytes.len()];
        from_f32(kind, &f, &mut back);
        back
    }

    fn i16_of(x: f32) -> i16 {
        let mut b = [0; 2];
        from_f32(Sample::I16, &[x], &mut b);
        i16::from_le_bytes(b)
    }

    #[test]
    fn every_8_and_16_bit_sample_comes_back() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(there_and_back(Sample::U8, &all), all);
        let all: Vec<u8> = (i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
        assert_eq!(there_and_back(Sample::I16, &all), all);
    }

    #[test]
    fn wide_samples_come_back() {
        let some = [-8_388_608, -8_388_607, -65_537, -1, 0, 1, 255, 8_388_606, 8_388_607];
        let b: Vec<u8> = some.iter().flat_map(|v: &i32| v.to_le_bytes()[..3].to_vec()).collect();
        assert_eq!(there_and_back(Sample::I24, &b), b);
        // An f32 holds 24 bits of an i32.
        let b: Vec<u8> = some.iter().flat_map(|v: &i32| (v << 8).to_le_bytes()).collect();
        assert_eq!(there_and_back(Sample::I32, &b), b);
    }

    #[test]
    fn known_values() {
        let mut f = [9.0; 3];
        to_f32(Sample::U8, &[0, 128, 192], &mut f);
        assert_eq!(f, [-1.0, 0.0, 0.5]);
        to_f32(Sample::I24, &[0, 0, 0x80, 0, 0, 0x40, 0xFF, 0xFF, 0xFF], &mut f);
        assert_eq!(f, [-1.0, 0.5, -1.0 / 8_388_608.0]);
    }

    #[test]
    fn rounds_ties_to_even() {
        for (x, want) in [(0.5, 0), (1.5, 2), (2.5, 2), (-0.5, 0), (-1.5, -2), (-2.5, -2), (2.500_1, 3), (0.499_9, 0), (-0.75, -1)] {
            assert_eq!(i16_of(x / 32_768.0), want, "{x}");
        }
    }

    #[test]
    fn saturates_and_nan_is_silence() {
        for (x, want) in [(1.0, 32_767), (-1.0, -32_768), (7.0, 32_767), (-7.0, -32_768), (f32::INFINITY, 32_767), (f32::NEG_INFINITY, -32_768), (f32::NAN, 0)] {
            assert_eq!(i16_of(x), want, "{x}");
        }
        for kind in [Sample::U8, Sample::I24, Sample::I32, Sample::F32] {
            let mut b = [0xAA; 4];
            from_f32(kind, &[f32::NAN], &mut b);
            assert_eq!(b[..kind.bytes()], [if kind == Sample::U8 { 128 } else { 0 }; 4][..kind.bytes()]);
        }
        let mut b = [0; 8];
        from_f32(Sample::I32, &[1.0, -1.0], &mut b);
        assert_eq!(b, [0xFF, 0xFF, 0xFF, 0x7F, 0, 0, 0, 0x80]);
        let mut f = [1.0; 2];
        to_f32(Sample::F32, &[f32::NAN.to_le_bytes(), 3.0f32.to_le_bytes()].concat(), &mut f);
        assert_eq!(f, [0.0, 3.0]);
    }

    #[test]
    fn the_shorter_side_decides() {
        let mut f = [9.0; 3];
        to_f32(Sample::I16, &[0, 0x40, 0, 0x40, 1], &mut f);
        assert_eq!(f, [0.5, 0.5, 9.0]);
        let mut b = [7; 3];
        from_f32(Sample::I16, &[0.5, 0.5], &mut b);
        assert_eq!(b, [0, 0x40, 7]);
    }
}
