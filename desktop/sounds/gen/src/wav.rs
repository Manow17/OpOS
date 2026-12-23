//! WAV files: PCM, 16 bits, one channel, at [`RATE`], with the plain
//! 44-byte header (RIFF, `fmt `, `data` and nothing else).

use crate::RATE;

/// Bytes before the first sample.
pub const HEADER: usize = 44;
const CHANNELS: u16 = 1;
const BITS: u16 = 16;

/// The file that holds these samples.
pub fn write(samples: &[i16]) -> Vec<u8> {
    let frame = CHANNELS * BITS / 8;
    let data = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(HEADER + samples.len() * 2);
    w.extend(b"RIFF");
    w.extend((HEADER as u32 - 8 + data).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes()); // WAVE_FORMAT_PCM
    w.extend(CHANNELS.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * u32::from(frame)).to_le_bytes());
    w.extend(frame.to_le_bytes());
    w.extend(BITS.to_le_bytes());
    w.extend(b"data");
    w.extend(data.to_le_bytes());
    w.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    w
}

/// The samples of a file [`write`] made.
pub fn samples(file: &[u8]) -> Vec<i16> {
    file[HEADER..].as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_says_what_follows() {
        let cases: [&[i16]; 2] = [&[], &[0, 1, -1, i16::MIN, i16::MAX]];
        for samples in cases {
            let f = write(samples);
            let u16_at = |i: usize| u16::from_le_bytes(f[i..i + 2].try_into().unwrap());
            let u32_at = |i: usize| u32::from_le_bytes(f[i..i + 4].try_into().unwrap());
            assert_eq!((&f[0..4], &f[8..16], &f[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
            assert_eq!(u32_at(4) as usize, f.len() - 8);
            assert_eq!(u32_at(16), 16, "the size of the format");
            assert_eq!((u16_at(20), u16_at(22), u32_at(24)), (1, 1, 48_000), "PCM, mono, 48 kHz");
            assert_eq!((u32_at(28), u16_at(32), u16_at(34)), (96_000, 2, 16), "bytes a second, bytes a sample, bits");
            assert_eq!(u32_at(40) as usize, f.len() - HEADER);
            assert_eq!(super::samples(&f), samples);
        }
    }
}
