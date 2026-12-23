//! The WAV reader (RIFF/WAVE), for files nobody checked: it borrows from
//! the file, allocates nothing and walks each chunk once.
//!
//! Written from Microsoft's public descriptions of RIFF and WAVEFORMATEX;
//! doubtful files were tried on Windows (winmm's `mmioDescend`, its ADPCM
//! codec):
//!
//! * the first `fmt ` counts, and the first `data` behind it, as there;
//!   `data` before `fmt ` is an error;
//! * a chunk of odd length has a byte of padding, also when a writer
//!   forgot it (Windows loses its way in such a file too);
//! * `data` longer than the file, or of length 0xFFFFFFFF, ends with the
//!   file; Windows does the first and refuses the second. A length of 0
//!   means no samples, as on Windows;
//! * the length of the whole RIFF is not looked at. Recorders that were
//!   killed leave 0 or 0xFFFFFFFF there, which Windows refuses.

use crate::adpcm::{self, COEFFICIENTS};
use crate::convert::Sample;

/// The most channels of PCM and float: what the mixer can fold.
pub const MAX_CHANNELS: u16 = 8;
/// The highest rate, above everything sold.
pub const MAX_RATE: u32 = 768_000;

/// A WAV file's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wav<'a> {
    /// 1 to [`MAX_CHANNELS`]; 1 or 2 for ADPCM.
    pub channels: u16,
    /// 1 to [`MAX_RATE`].
    pub rate: u32,
    pub format: WavFormat,
    /// Whole frames. For ADPCM whole blocks, of which the last may be
    /// short, but never shorter than its header.
    pub data: &'a [u8],
}

/// How the samples are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    Pcm(Sample),
    /// MS ADPCM with the standard predictors: bytes and frames a block.
    Adpcm { block: u16, samples: u16 },
}

/// Why a file is not played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavError {
    /// It does not start as a RIFF file of WAVE.
    NotWave,
    /// No `fmt ` chunk before the samples.
    NoFormat,
    /// No `data` chunk.
    NoData,
    /// The format is cut short or contradicts itself.
    BadFormat,
    /// A format this reader does not know.
    Unsupported,
}

impl core::fmt::Display for WavError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            WavError::NotWave => "not a WAV file",
            WavError::NoFormat => "the samples' format is missing",
            WavError::NoData => "the file has no samples",
            WavError::BadFormat => "the samples' format is damaged",
            WavError::Unsupported => "a sample format that is not supported",
        })
    }
}

impl core::error::Error for WavError {}

impl Wav<'_> {
    /// The frames in the file.
    pub fn frames(&self) -> usize {
        let (len, ch) = (self.data.len(), usize::from(self.channels));
        match self.format {
            WavFormat::Pcm(kind) => len.checked_div(ch * kind.bytes()).unwrap_or(0),
            WavFormat::Adpcm { block, samples } => {
                let block = usize::from(block);
                let Some(whole) = len.checked_div(block) else { return 0 };
                whole.saturating_mul(samples.into()).saturating_add(adpcm::block_frames(self.channels, len % block))
            }
        }
    }
}

const PCM: u16 = 1;
const ADPCM: u16 = 2;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
/// What follows the tag in the subformats that stand for a tag
/// (KSDATAFORMAT_SUBTYPE_*).
const SUBFORMAT: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

/// Reads a WAV file: 8, 16, 24 and 32-bit PCM, 32-bit float and MS ADPCM,
/// each plain or as WAVE_FORMAT_EXTENSIBLE.
pub fn wav(file: &[u8]) -> Result<Wav<'_>, WavError> {
    if !file.starts_with(b"RIFF") || file.get(8..12) != Some(b"WAVE") {
        return Err(WavError::NotWave);
    }
    let mut rest = &file[12..];
    let mut format = None;
    while let (Some(id), Some(len)) = (rest.first_chunk::<4>(), u32_at(rest, 4)) {
        let len = len as usize;
        let body = &rest[8..];
        let chunk = &body[..len.min(body.len())];
        match id {
            b"fmt " if format.is_none() => format = Some(parse_format(chunk)?),
            b"data" => {
                let (channels, rate, format) = format.ok_or(WavError::NoFormat)?;
                return Ok(Wav { channels, rate, format, data: whole(channels, format, chunk) });
            }
            _ => {}
        }
        rest = body.get(len.saturating_add(len & 1)..).unwrap_or(&[]);
    }
    Err(if format.is_some() { WavError::NoData } else { WavError::NoFormat })
}

/// `data` without a last frame or ADPCM header that is cut.
fn whole(channels: u16, format: WavFormat, data: &[u8]) -> &[u8] {
    let extra = match format {
        WavFormat::Pcm(kind) => data.len() % (usize::from(channels) * kind.bytes()),
        WavFormat::Adpcm { block, .. } => {
            let last = data.len() % usize::from(block);
            if adpcm::block_frames(channels, last) == 0 { last } else { 0 }
        }
    };
    &data[..data.len() - extra]
}

/// Channels, rate and format from a `fmt ` chunk: WAVEFORMATEX, at least
/// its first 16 bytes.
fn parse_format(f: &[u8]) -> Result<(u16, u32, WavFormat), WavError> {
    let short = WavError::BadFormat;
    let word = |at| u16_at(f, at).ok_or(short);
    let (mut tag, channels, rate) = (word(0)?, word(2)?, u32_at(f, 4).ok_or(short)?);
    let (align, bits) = (word(12)?, word(14)?);
    // The extension's bytes (cbSize), which must be there.
    let extension = |least: usize| f.get(18..).filter(|e| e.len() >= least && word(16).is_ok_and(|n| usize::from(n) >= least)).ok_or(short);
    let mut extensible = None;
    if tag == EXTENSIBLE {
        let e = extension(22)?;
        if e[8..22] != SUBFORMAT {
            return Err(WavError::Unsupported);
        }
        tag = word(24)?;
        extensible = Some(word(18)?);
    }
    if !matches!(tag, PCM | ADPCM | FLOAT) {
        return Err(WavError::Unsupported);
    }
    if channels == 0 || rate == 0 {
        return Err(WavError::BadFormat);
    }
    if channels > MAX_CHANNELS || rate > MAX_RATE {
        return Err(WavError::Unsupported);
    }
    if tag == ADPCM {
        // An extensible format has the frames a block, but no predictors.
        let samples = match extensible {
            Some(samples) => samples,
            None => {
                let e = extension(4 + 4 * COEFFICIENTS.len())?;
                let pairs = e[4..].as_chunks().0.iter().map(|&[a, b, c, d]| (i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])));
                if word(20)? != COEFFICIENTS.len() as u16 || !pairs.take(COEFFICIENTS.len()).eq(COEFFICIENTS) {
                    return Err(WavError::Unsupported);
                }
                word(18)?
            }
        };
        let frames = adpcm::block_frames(channels, align.into());
        if bits != 4 || frames == 0 || frames != usize::from(samples) {
            return Err(WavError::BadFormat);
        }
        return Ok((channels, rate, WavFormat::Adpcm { block: align, samples }));
    }
    let kind = match (tag, bits) {
        (PCM, 8) => Sample::U8,
        (PCM, 16) => Sample::I16,
        (PCM, 24) => Sample::I24,
        (PCM, 32) => Sample::I32,
        (FLOAT, 32) => Sample::F32,
        _ => return Err(WavError::Unsupported),
    };
    // The bits in use are the high ones, so fewer of them change nothing.
    if usize::from(align) != usize::from(channels) * kind.bytes() || extensible.is_some_and(|valid| valid > bits) {
        return Err(WavError::BadFormat);
    }
    Ok((channels, rate, WavFormat::Pcm(kind)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;
    use std::vec;
    use std::vec::Vec;

    fn words(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// The 16 bytes every format starts with.
    fn base(tag: u16, channels: u16, rate: u32, align: u16, bits: u16) -> Vec<u8> {
        let mut f = words(&[tag, channels]);
        f.extend(rate.to_le_bytes());
        f.extend(rate.wrapping_mul(align.into()).to_le_bytes());
        f.extend(words(&[align, bits]));
        f
    }

    fn adpcm_format(channels: u16, block: u16, samples: u16) -> Vec<u8> {
        let mut f = base(ADPCM, channels, 22050, block, 4);
        f.extend(words(&[32, samples, 7]));
        f.extend(COEFFICIENTS.iter().flat_map(|c| [c.0, c.1]).flat_map(i16::to_le_bytes));
        f
    }

    fn extensible(tag: u16, channels: u16, align: u16, bits: u16, valid: u16) -> Vec<u8> {
        let mut f = base(EXTENSIBLE, channels, 48000, align, bits);
        f.extend(words(&[22, valid, 3, 0, tag]));
        f.extend(SUBFORMAT);
        f
    }

    /// A chunk that claims `len` bytes.
    fn claim(id: &[u8; 4], len: u32, body: &[u8]) -> Vec<u8> {
        [&id[..], &len.to_le_bytes(), body].concat()
    }

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut c = claim(id, body.len() as u32, body);
        c.resize(c.len().next_multiple_of(2), 0);
        c
    }

    fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
        let body = chunks.concat();
        [b"RIFF", &(body.len() as u32 + 4).to_le_bytes()[..], b"WAVE", &body].concat()
    }

    fn simple(format: &[u8], data: &[u8]) -> Vec<u8> {
        riff(&[chunk(b"fmt ", format), chunk(b"data", data)])
    }

    fn error(format: &[u8]) -> WavError {
        wav(&simple(format, &[0; 64])).unwrap_err()
    }

    #[test]
    fn pcm_and_float_in_all_three_forms() {
        let data: Vec<u8> = (0..96).collect();
        for (tag, bits, kind) in [(PCM, 8, Sample::U8), (PCM, 16, Sample::I16), (PCM, 24, Sample::I24), (PCM, 32, Sample::I32), (FLOAT, 32, Sample::F32)] {
            for channels in [1u16, 2, 4, 8] {
                let align = channels * bits / 8;
                let short = base(tag, channels, 48000, align, bits);
                let ex = [&short[..], &[0, 0]].concat();
                for f in [short, ex, extensible(tag, channels, align, bits, bits), extensible(tag, channels, align, bits, bits - 4)] {
                    let file = simple(&f, &data);
                    let w = wav(&file).unwrap();
                    assert_eq!(w, Wav { channels, rate: 48000, format: WavFormat::Pcm(kind), data: &data });
                    assert_eq!(w.frames(), 96 / usize::from(align));
                }
            }
        }
    }

    #[test]
    fn adpcm_with_whole_and_short_blocks() {
        let mut ext = extensible(ADPCM, 2, 64, 4, 52);
        ext[4..8].copy_from_slice(&22050u32.to_le_bytes());
        for (f, channels, block) in [(adpcm_format(1, 32, 52), 1, 32), (adpcm_format(2, 64, 52), 2, 64), (ext, 2, 64)] {
            let header = 7 * usize::from(channels);
            for len in 0..=200 {
                let data = vec![0; len];
                let file = simple(&f, &data);
                let w = wav(&file).unwrap();
                assert_eq!((w.channels, w.rate, w.format), (channels, 22050, WavFormat::Adpcm { block: block as u16, samples: 52 }));
                let last = len % block;
                assert_eq!(w.data.len(), if last < header { len - last } else { len });
                assert_eq!(w.frames(), w.data.chunks(block).map(|b| adpcm::block_frames(channels, b.len())).sum::<usize>());
            }
        }
    }

    #[test]
    fn adpcm_that_contradicts_itself() {
        use WavError::{BadFormat, Unsupported};
        assert_eq!(error(&adpcm_format(1, 256, 499)), BadFormat);
        assert_eq!(error(&adpcm_format(2, 512, 0)), BadFormat);
        assert_eq!(error(&adpcm_format(1, 6, 0)), BadFormat);
        assert_eq!(error(&adpcm_format(0, 256, 500)), BadFormat);
        assert_eq!(error(&adpcm_format(3, 768, 500)), BadFormat);
        // 79,988 frames a block do not fit the field.
        assert_eq!(error(&adpcm_format(1, 40000, 79988u32 as u16)), BadFormat);
        let good = adpcm_format(1, 256, 500);
        let with = |at: usize, v: u16| {
            let mut f = good.clone();
            f[at..at + 2].copy_from_slice(&v.to_le_bytes());
            error(&f)
        };
        assert_eq!(with(14, 8), BadFormat); // bits
        assert_eq!(with(16, 30), BadFormat); // cbSize
        assert_eq!(with(20, 6), Unsupported); // predictors
        assert_eq!(with(20, 8), Unsupported);
        assert_eq!(with(46, 393), Unsupported);
        for n in 0..good.len() {
            assert_eq!(error(&good[..n]), BadFormat, "{n} bytes");
        }
    }

    #[test]
    fn formats_that_are_refused() {
        use WavError::{BadFormat, Unsupported};
        assert_eq!(error(&base(PCM, 0, 48000, 0, 16)), BadFormat);
        assert_eq!(error(&base(PCM, 9, 48000, 18, 16)), Unsupported);
        assert_eq!(error(&base(PCM, 2, 0, 4, 16)), BadFormat);
        assert_eq!(error(&base(PCM, 2, MAX_RATE + 1, 4, 16)), Unsupported);
        assert_eq!(error(&base(PCM, 2, 48000, 2, 16)), BadFormat);
        assert_eq!(error(&base(PCM, 2, 48000, 8, 24)), BadFormat);
        assert_eq!(error(&base(PCM, 2, 48000, 3, 12)), Unsupported);
        assert_eq!(error(&base(PCM, 2, 48000, 0, 0)), Unsupported);
        assert_eq!(error(&base(FLOAT, 2, 48000, 16, 64)), Unsupported);
        assert_eq!(error(&base(0x11, 1, 48000, 256, 4)), Unsupported);
        assert_eq!(error(&base(EXTENSIBLE, 2, 48000, 4, 16)), BadFormat);
        assert_eq!(error(&extensible(PCM, 2, 4, 16, 17)), BadFormat);
        assert_eq!(error(&extensible(EXTENSIBLE, 2, 4, 16, 16)), Unsupported);
        let mut other = extensible(PCM, 2, 4, 16, 16);
        other[39] ^= 1;
        assert_eq!(error(&other), Unsupported);
        assert_eq!(error(&other[..39]), BadFormat);
        assert_eq!(error(&base(PCM, 2, 48000, 4, 16)[..15]), BadFormat);
        assert!(wav(&simple(&base(PCM, 2, MAX_RATE, 4, 16), &[])).is_ok());
    }

    #[test]
    fn chunks_in_any_order() {
        let (fmt, data) = (chunk(b"fmt ", &base(PCM, 1, 8000, 2, 16)), chunk(b"data", &[1, 2, 3, 4]));
        let (odd, other) = (chunk(b"LIST", &[9; 5]), chunk(b"fmt ", &base(PCM, 2, 9000, 2, 8)));
        for chunks in [vec![odd.clone(), fmt.clone(), odd.clone(), data.clone(), odd.clone()], vec![fmt.clone(), other, data.clone(), chunk(b"data", &[5; 8])]] {
            let file = riff(&chunks);
            let w = wav(&file).unwrap();
            assert_eq!((w.channels, w.rate, w.data), (1, 8000, &[1u8, 2, 3, 4][..]));
        }
        assert_eq!(wav(&riff(&[data.clone(), fmt.clone()])), Err(WavError::NoFormat));
        assert_eq!(wav(&riff(&[])), Err(WavError::NoFormat));
        assert_eq!(wav(&riff(&[fmt.clone(), odd])), Err(WavError::NoData));
        // A chunk that claims more than the file hides what is behind it.
        for len in [u32::MAX, u32::MAX - 1, 0x8000_0000, 100] {
            assert_eq!(wav(&riff(&[fmt.clone(), claim(b"LIST", len, &[]), data.clone()])), Err(WavError::NoData));
        }
    }

    #[test]
    fn wrong_lengths() {
        let fmt = chunk(b"fmt ", &base(PCM, 2, 8000, 4, 16));
        for (len, taken) in [(0, 0), (3, 0), (7, 4), (10, 8), (11, 8), (1000, 8), (0x8000_0000, 8), (u32::MAX, 8)] {
            let mut file = riff(&[fmt.clone(), claim(b"data", len, &[7; 11])]);
            for riff_len in [0, 8, 47, u32::MAX] {
                file[4..8].copy_from_slice(&riff_len.to_le_bytes());
                assert_eq!(wav(&file).unwrap().data, &[7; 8][..taken], "data {len}, riff {riff_len}");
            }
        }
    }

    #[test]
    fn not_a_wave_file() {
        let good = simple(&base(PCM, 2, 8000, 4, 16), &[0; 8]);
        for (at, id) in [(0, b"RIFX"), (0, b"RF64"), (8, b"AVI ")] {
            let mut f = good.clone();
            f[at..at + 4].copy_from_slice(id);
            assert_eq!(wav(&f), Err(WavError::NotWave));
        }
        for n in 0..good.len() {
            let r = wav(&good[..n]);
            match n {
                0..12 => assert_eq!(r, Err(WavError::NotWave)),
                12..20 => assert_eq!(r, Err(WavError::NoFormat)),
                20..36 => assert_eq!(r, Err(WavError::BadFormat)),
                36..44 => assert_eq!(r, Err(WavError::NoData)),
                _ => assert_eq!(r.unwrap().frames(), (n - 44) / 4),
            }
        }
        assert_eq!(WavError::NotWave.to_string(), "not a WAV file");
    }

    /// Every byte of a file set to every value, and what comes out is
    /// always whole and inside the limits.
    #[test]
    fn damaged_files_never_panic() {
        for f in [base(PCM, 2, 8000, 4, 16), extensible(PCM, 1, 3, 24, 24), adpcm_format(2, 32, 20)] {
            let good = riff(&[chunk(b"LIST", &[0; 3]), chunk(b"fmt ", &f), chunk(b"data", &[1; 70])]);
            for at in 0..good.len() {
                let mut file = good.clone();
                for v in 0..=255 {
                    file[at] = v;
                    let Ok(w) = wav(&file) else { continue };
                    assert!((1..=MAX_CHANNELS).contains(&w.channels) && (1..=MAX_RATE).contains(&w.rate));
                    match w.format {
                        WavFormat::Pcm(kind) => assert_eq!(w.data.len(), w.frames() * usize::from(w.channels) * kind.bytes()),
                        WavFormat::Adpcm { block, samples } => {
                            assert_eq!(adpcm::block_frames(w.channels, block.into()), samples.into());
                            assert_eq!(w.frames(), w.data.chunks(block.into()).map(|b| adpcm::block_frames(w.channels, b.len())).sum::<usize>());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn frames_of_a_wav_made_by_hand() {
        let w = |channels, format| Wav { channels, rate: 1, format, data: &[0; 64] }.frames();
        assert_eq!(w(0, WavFormat::Pcm(Sample::I16)), 0);
        assert_eq!(w(1, WavFormat::Adpcm { block: 0, samples: 9 }), 0);
        assert_eq!(w(2, WavFormat::Pcm(Sample::F32)), 8);
    }
}
