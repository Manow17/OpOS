//! What a source voice's WAVEFORMATEX says, and which ones are refused.

use crate::abi::{self, E_INVALID_CALL, E_INVALIDARG, Extensible, MAX_CHANNELS, MAX_RATE, MIN_RATE, TAG_ADPCM, TAG_EXTENSIBLE, TAG_FLOAT, TAG_PCM, WaveFormat, subtype};
use crate::instance::Version;
use opos_audio::{Sample, adpcm};

/// The code for a source of xWMA, which is not built.
const E_NO_WMA: i32 = 0x8004_0000u32 as i32;
const TAG_WMA2: u16 = 0x161;
const TAG_WMA3: u16 = 0x162;

/// How a source voice's bytes become samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub channels: u32,
    /// As the program gave it (2.7 takes any).
    pub rate: u32,
    pub sample: Sample,
    /// SPEAKER_* bits, 0 when the format has none.
    pub mask: u32,
    /// Bytes of a frame, or of an ADPCM block.
    pub block: u32,
    pub adpcm: bool,
}

/// Reads a program's format.
///
/// # Safety
/// `format` points to a WAVEFORMATEX and the `extra` bytes it announces.
pub unsafe fn read(version: Version, format: *const WaveFormat) -> Result<Source, i32> {
    if format.is_null() {
        return Err(E_INVALID_CALL);
    }
    // SAFETY: the caller's contract; the tail is read only where announced.
    unsafe {
        let head = format.read_unaligned();
        let tail = format.add(1).cast::<u8>();
        let tail = core::slice::from_raw_parts(tail, if matches!(head.tag, TAG_ADPCM | TAG_EXTENSIBLE) { head.extra as usize } else { 0 });
        check(version, &head, tail)
    }
}

fn check(version: Version, head: &WaveFormat, tail: &[u8]) -> Result<Source, i32> {
    let WaveFormat { tag, channels, rate, bytes_per_second, block, bits, .. } = *head;
    let strict = version == Version::V9;
    let channels = u32::from(channels);
    if channels == 0 || strict && (channels > MAX_CHANNELS || !(MIN_RATE..=MAX_RATE).contains(&rate)) {
        return Err(E_INVALID_CALL);
    }
    if channels > MAX_CHANNELS {
        return Err(abi::E_XAPO_CREATION_FAILED);
    }
    let whole = |sample: Sample, mask| {
        let frame = sample.bytes() as u32 * channels;
        if strict && (u32::from(block) != frame || bytes_per_second != frame.wrapping_mul(rate)) {
            return Err(E_INVALID_CALL);
        }
        Ok(Source { channels, rate, sample, mask, block: frame, adpcm: false })
    };
    match tag {
        TAG_PCM => whole(integer(strict, bits)?, 0),
        TAG_FLOAT if bits == 32 || !strict => whole(Sample::F32, 0),
        TAG_EXTENSIBLE if tail.len() >= size_of::<Extensible>() => {
            // SAFETY: as many bytes as the structure has; it has no padding
            // and any bits are valid.
            let more = unsafe { tail.as_ptr().cast::<Extensible>().read_unaligned() };
            let (valid, mask, sub) = (more.valid_bits, more.mask, more.sub);
            if mask != 0 && mask.count_ones() != channels {
                return Err(if strict { E_INVALID_CALL } else { E_INVALIDARG });
            }
            let part = valid == 0 || valid == bits || valid < bits && sub == subtype(TAG_PCM) && matches!(valid, 8 | 16 | 20 | 24);
            if strict && !part {
                return Err(E_INVALID_CALL);
            }
            if sub == subtype(TAG_FLOAT) && bits == 32 {
                whole(Sample::F32, mask)
            } else if sub == subtype(TAG_PCM) || !strict {
                whole(integer(strict, bits)?, mask)
            } else {
                Err(E_INVALID_CALL)
            }
        }
        TAG_ADPCM => {
            if !(1..=2).contains(&channels) || strict && !standard_adpcm(channels as u16, block, bits, tail) || adpcm::block_frames(channels as u16, block.into()) == 0 {
                return Err(E_INVALID_CALL);
            }
            Ok(Source { channels, rate, sample: Sample::I16, mask: 0, block: block.into(), adpcm: true })
        }
        TAG_WMA2 | TAG_WMA3 => Err(E_NO_WMA),
        // 2.7 makes a voice of any tag; what it plays is the program's affair.
        _ if !strict => whole(integer(strict, bits)?, 0),
        _ => Err(E_INVALID_CALL),
    }
}

/// Integers of `bits` bits; 2.7 takes odd sizes in the next whole container.
fn integer(strict: bool, bits: u16) -> Result<Sample, i32> {
    match bits {
        8 => Ok(Sample::U8),
        16 => Ok(Sample::I16),
        24 => Ok(Sample::I24),
        32 => Ok(Sample::I32),
        1..32 if !strict => integer(true, bits.next_multiple_of(8)),
        _ => Err(E_INVALID_CALL),
    }
}

/// Whether an ADPCMWAVEFORMAT's tail is just as Windows wants it: 32, 64,
/// 128, 256 or 512 samples a block, that many as the block really holds,
/// and the seven standard predictors.
fn standard_adpcm(channels: u16, block: u16, bits: u16, tail: &[u8]) -> bool {
    let word = |at: usize| i16::from_le_bytes([tail[at], tail[at + 1]]);
    bits == 4
        && tail.len() == 4 + 4 * adpcm::COEFFICIENTS.len()
        && matches!(word(0), 32 | 64 | 128 | 256 | 512)
        && word(0) as usize == adpcm::block_frames(channels, block.into())
        && word(2) as usize == adpcm::COEFFICIENTS.len()
        && adpcm::COEFFICIENTS.iter().enumerate().all(|(i, c)| (word(4 + 4 * i), word(6 + 4 * i)) == *c)
}

#[cfg(test)]
mod tests;
