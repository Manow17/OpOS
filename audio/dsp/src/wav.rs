//! WAV files: a RIFF file of the form WAVE, whose `fmt ` chunk says what the
//! samples in its `data` chunk are (Microsoft and IBM's "Multimedia
//! Programming Interface and Data Specifications 1.0", and
//! WAVEFORMATEXTENSIBLE as mmreg.h has it).
//!
//! Every file is taken as hostile: lengths are checked before anything is
//! read, and what does not add up is a [`WavError`].

use crate::convert::Sample;

/// A WAV file's samples, still in the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wav<'a> {
    /// 1 to 8.
    pub channels: u16,
    /// Never 0.
    pub rate: u32,
    pub format: WavFormat,
    /// Whole frames (blocks for ADPCM).
    pub data: &'a [u8],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WavFormat {
    Pcm(Sample),
    /// Microsoft's ADPCM: bytes of a block of all channels, and the frames
    /// in one. [`wav`] refuses it until piece 7 decodes it.
    Adpcm { block: u16, samples: u16 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WavError {
    /// No RIFF file of the form WAVE.
    NotWav,
    /// A chunk is longer than what is left of the file.
    Truncated,
    /// The `fmt ` or the `data` chunk is missing.
    Missing,
    /// The `fmt ` chunk contradicts itself.
    Invalid,
    /// A format that is not read (yet): a codec, more than 8 channels.
    Unsupported,
}

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
/// The end of a format's GUID in WAVEFORMATEXTENSIBLE, after its number:
/// xxxxxxxx-0000-0010-8000-00AA00389B71.
const FORMAT_GUID: [u8; 12] = [0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

/// Reads a WAV file: the first `fmt ` chunk and the first `data` chunk after
/// it. The RIFF header's own length is not trusted, only the file's; a
/// frame cut off at the end of the data is left out.
pub fn wav(file: &[u8]) -> Result<Wav<'_>, WavError> {
    if file.get(..4) != Some(b"RIFF") || file.get(8..12) != Some(b"WAVE") {
        return Err(WavError::NotWav);
    }
    let mut rest = &file[12..];
    let mut head = None;
    while let Some((id, after)) = rest.split_first_chunk::<4>() {
        let Some((length, after)) = after.split_first_chunk::<4>() else { break };
        let length = u32::from_le_bytes(*length) as usize;
        let body = after.get(..length).ok_or(WavError::Truncated)?;
        match (id, head) {
            (b"fmt ", None) => head = Some(format(body)?),
            (b"data", Some((channels, rate, kind))) => {
                let frame = usize::from(channels) * kind.bytes();
                return Ok(Wav { channels, rate, format: WavFormat::Pcm(kind), data: &body[..length - length % frame] });
            }
            _ => {}
        }
        // Chunks start at even offsets; the last one's padding may be missing.
        rest = after.get(length + length % 2..).unwrap_or(&[]);
    }
    Err(WavError::Missing)
}

/// The `fmt ` chunk (WAVEFORMAT, WAVEFORMATEX or WAVEFORMATEXTENSIBLE):
/// channels, rate and kind of sample.
fn format(b: &[u8]) -> Result<(u16, u32, Sample), WavError> {
    let short = |at: usize| b.get(at..at + 2).map(|v| u16::from_le_bytes([v[0], v[1]])).ok_or(WavError::Invalid);
    let mut tag = short(0)?;
    let channels = short(2)?;
    let rate = u32::from(short(4)?) | u32::from(short(6)?) << 16;
    let (block, bits) = (short(12)?, short(14)?);
    if tag == EXTENSIBLE {
        // The first 4 bytes of the GUID are the plain format's number.
        if short(16)? < 22 || b.len() < 40 {
            return Err(WavError::Invalid);
        }
        if short(26)? != 0 || b[28..40] != FORMAT_GUID {
            return Err(WavError::Unsupported);
        }
        tag = short(24)?;
    }
    let kind = match (tag, bits) {
        (PCM, 8) => Sample::U8,
        (PCM, 16) => Sample::I16,
        (PCM, 24) => Sample::I24,
        (PCM, 32) => Sample::I32,
        (FLOAT, 32) => Sample::F32,
        _ => return Err(WavError::Unsupported),
    };
    if channels == 0 || rate == 0 {
        return Err(WavError::Invalid);
    }
    if channels > 8 {
        return Err(WavError::Unsupported);
    }
    if usize::from(block) != usize::from(channels) * kind.bytes() {
        return Err(WavError::Invalid);
    }
    Ok((channels, rate, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut c = [id, &(body.len() as u32).to_le_bytes()[..], body].concat();
        c.resize(c.len().next_multiple_of(2), 0);
        c
    }

    fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
        chunk(b"RIFF", &[b"WAVE".to_vec(), chunks.concat()].concat())
    }

    fn fmt(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let block = channels * (bits / 8);
        let mut b = [tag.to_le_bytes(), channels.to_le_bytes()].concat();
        b.extend(rate.to_le_bytes());
        b.extend((rate * u32::from(block)).to_le_bytes());
        b.extend(block.to_le_bytes());
        b.extend(bits.to_le_bytes());
        b
    }

    fn extensible(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let mut b = fmt(EXTENSIBLE, channels, rate, bits);
        b.extend([22, 0]);
        b.extend(bits.to_le_bytes());
        b.extend(3u32.to_le_bytes());
        b.extend(u32::from(tag).to_le_bytes());
        b.extend(FORMAT_GUID);
        b
    }

    #[test]
    fn plain_files() {
        for (tag, bits, kind) in [(PCM, 8, Sample::U8), (PCM, 16, Sample::I16), (PCM, 24, Sample::I24), (PCM, 32, Sample::I32), (FLOAT, 32, Sample::F32)] {
            for head in [fmt(tag, 2, 44_100, bits), extensible(tag, 2, 44_100, bits)] {
                let data = vec![5; kind.bytes() * 2 * 3];
                // Chunks nobody asked about, one of an odd length.
                let f = riff(&[chunk(b"LIST", b"odd"), chunk(b"fmt ", &head), chunk(b"fact", &[0; 4]), chunk(b"data", &data)]);
                assert_eq!(wav(&f), Ok(Wav { channels: 2, rate: 44_100, format: WavFormat::Pcm(kind), data: &data[..] }));
            }
        }
    }

    #[test]
    fn half_frames_and_missing_padding() {
        let mut f = riff(&[chunk(b"fmt ", &fmt(PCM, 1, 8_000, 16)), chunk(b"data", &[1, 2, 3])]);
        assert_eq!(wav(&f).unwrap().data, [1, 2]);
        f.pop();
        assert_eq!(wav(&f).unwrap().data, [1, 2]);
    }

    #[test]
    fn bad_files() {
        let good = fmt(PCM, 2, 48_000, 16);
        let data = chunk(b"data", &[0; 8]);
        let with = |head: &[u8]| riff(&[chunk(b"fmt ", head), data.clone()]);
        let changed = |at: usize, v: u8| {
            let mut h = good.clone();
            h[at] = v;
            with(&h)
        };
        assert_eq!(wav(b""), Err(WavError::NotWav));
        assert_eq!(wav(b"RIFF\0\0\0\0AVI "), Err(WavError::NotWav));
        assert_eq!(wav(b"RIFF\0\0\0\0WAVE"), Err(WavError::Missing));
        assert_eq!(wav(&riff(&[data.clone(), chunk(b"fmt ", &good)])), Err(WavError::Missing));
        assert_eq!(wav(&with(&good[..14])), Err(WavError::Invalid));
        assert_eq!(wav(&changed(2, 0)), Err(WavError::Invalid), "no channels");
        assert_eq!(wav(&changed(12, 3)), Err(WavError::Invalid), "block");
        assert_eq!(wav(&with(&fmt(PCM, 2, 0, 16))), Err(WavError::Invalid));
        assert_eq!(wav(&with(&fmt(PCM, 9, 48_000, 16))), Err(WavError::Unsupported));
        assert_eq!(wav(&with(&fmt(PCM, 2, 48_000, 12))), Err(WavError::Unsupported));
        assert_eq!(wav(&with(&fmt(2, 2, 48_000, 4))), Err(WavError::Unsupported), "ADPCM");
        assert_eq!(wav(&with(&extensible(2, 2, 48_000, 16))), Err(WavError::Unsupported));
        assert_eq!(wav(&with(&extensible(PCM, 2, 48_000, 16)[..39])), Err(WavError::Invalid));
        let whole = with(&good);
        assert_eq!(wav(&whole[..whole.len() - 1]), Err(WavError::Truncated));
    }

    #[test]
    fn no_cut_or_changed_byte_panics() {
        let f = riff(&[chunk(b"fmt ", &extensible(PCM, 2, 48_000, 24)), chunk(b"data", &[7; 60])]);
        for n in 0..f.len() {
            assert!(wav(&f[..n]).is_err());
            for v in [0, 1, 0x7F, 0x80, 0xFF, f[n] ^ 1] {
                let mut m = f.clone();
                m[n] = v;
                if let Ok(w) = wav(&m) {
                    assert!(w.channels >= 1 && w.channels <= 8 && w.rate > 0 && w.data.len() <= 60);
                }
            }
        }
    }
}
