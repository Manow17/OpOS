//! Which WAVEFORMATEXs a wave device plays, and the errors for the others
//! (`mmwavefmt.c`).
//!
//! Windows looks twice. waveOutOpen's query glances at a few fields; an
//! open then checks the whole format. So some formats pass a query and
//! still cannot be opened, and programs get the same answers here.

use crate::errors::{MMSYSERR_INVALPARAM, MMSYSERR_NOERROR, WAVERR_BADFORMAT};
use opos_winabi::audio::{MAX_CHANNELS, SAMPLE_F32, SAMPLE_I16, SAMPLE_I24, SAMPLE_I32, SAMPLE_U8, StreamFormat};

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// Sizes of PCMWAVEFORMAT, WAVEFORMATEX and WAVEFORMATEXTENSIBLE.
const PCM_BYTES: usize = 16;
const PLAIN_BYTES: usize = 18;
const EXTENSIBLE_BYTES: usize = 40;
/// WAVEFORMATEXTENSIBLE's cbSize.
const EXTRA: u16 = 22;

/// What follows the tag in a SubFormat GUID that stands for a tag.
const TAG_GUID: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

/// The rates a stream can have.
const RATES: core::ops::RangeInclusive<u32> = 1_000..=200_000;

/// Why a format is refused.
pub struct Refusal {
    /// What WAVE_FORMAT_QUERY answers (perhaps that all is well).
    pub query: u32,
    /// What opening the device itself, not the mapper, answers.
    pub open: u32,
}

/// The first glance finds fields that make no sense.
const SENSELESS: Refusal = Refusal { query: WAVERR_BADFORMAT, open: MMSYSERR_INVALPARAM };
/// Fields that contradict each other, seen only by an open.
const CONTRADICTORY: Refusal = Refusal { query: MMSYSERR_NOERROR, open: MMSYSERR_INVALPARAM };
/// A sound format, seen only by an open to be one the device lacks.
const LACKING: Refusal = Refusal { query: MMSYSERR_NOERROR, open: WAVERR_BADFORMAT };
/// A format the device does not know at all.
const UNKNOWN: Refusal = Refusal { query: WAVERR_BADFORMAT, open: WAVERR_BADFORMAT };
/// Not even a whole structure.
const CUT_SHORT: Refusal = Refusal { query: MMSYSERR_INVALPARAM, open: MMSYSERR_INVALPARAM };

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    match bytes.get(at..at + 2) {
        Some(&[a, b]) => u16::from_le_bytes([a, b]),
        _ => 0,
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16_at(bytes, at)) | u32::from(u16_at(bytes, at + 2)) << 16
}

/// A WAVEFORMATEX's bytes as a stream's format (its `ring` is 0 until the
/// stream is opened).
pub fn judge(bytes: &[u8]) -> Result<StreamFormat, Refusal> {
    if bytes.len() < PCM_BYTES {
        return Err(CUT_SHORT);
    }
    let tag = u16_at(bytes, 0);
    if tag != WAVE_FORMAT_PCM && bytes.len() < PLAIN_BYTES {
        return Err(CUT_SHORT);
    }
    let (channels, rate) = (u32::from(u16_at(bytes, 2)), u32_at(bytes, 4));
    let (per_second, frame) = (u32_at(bytes, 8), u32::from(u16_at(bytes, 12)));
    let (bits, extra) = (u32::from(u16_at(bytes, 14)), u16_at(bytes, 16));
    let sensible = channels != 0 && rate != 0 && bits != 0 && bits.is_multiple_of(8);
    let frame_fits = frame == channels * (bits / 8);
    let speed_fits = u64::from(per_second) == u64::from(rate) * u64::from(frame);

    let (float, mask) = match tag {
        WAVE_FORMAT_PCM => {
            if !sensible || channels > 2 {
                return Err(SENSELESS);
            }
            // (nAvgBytesPerSec and cbSize may be anything.)
            if !frame_fits || bits > 32 {
                return Err(CONTRADICTORY);
            }
            (false, 0)
        }
        WAVE_FORMAT_IEEE_FLOAT => {
            if !sensible || channels > 2 || !speed_fits {
                return Err(SENSELESS);
            }
            if !frame_fits || extra != 0 || (bits != 32 && bits != 64) {
                return Err(CONTRADICTORY);
            }
            if bits == 64 {
                return Err(LACKING);
            }
            (true, 0)
        }
        WAVE_FORMAT_EXTENSIBLE => {
            if extra < EXTRA || bytes.len() < EXTENSIBLE_BYTES {
                return Err(CUT_SHORT);
            }
            let (valid, mask, sub) = (u32::from(u16_at(bytes, 18)), u32_at(bytes, 20), u16_at(bytes, 24));
            let float = sub == WAVE_FORMAT_IEEE_FLOAT;
            if bytes[26..EXTENSIBLE_BYTES] != TAG_GUID || !(float || sub == WAVE_FORMAT_PCM) {
                return Err(UNKNOWN);
            }
            if !sensible || valid == 0 || valid > bits {
                return Err(SENSELESS);
            }
            if !frame_fits || !speed_fits || (float && bits != 32 && bits != 64) || (!float && bits > 32) {
                return Err(CONTRADICTORY);
            }
            // 24 or 20 bits may lie in 32; every other size is full.
            let padded = !float && bits == 32 && (valid == 24 || valid == 20);
            if (float && bits == 64) || (valid != bits && !padded) {
                return Err(LACKING);
            }
            if channels as usize > MAX_CHANNELS {
                return Err(UNKNOWN);
            }
            // A mask that does not fit the channels is ignored. (Windows
            // refuses some with some devices, and not with others.)
            const SPEAKERS: u32 = 0x3_FFFF;
            let fits = mask & !SPEAKERS == 0 && mask.count_ones() == channels;
            (float, if fits { mask } else { 0 })
        }
        _ if channels == 0 || rate == 0 || frame == 0 => return Err(SENSELESS),
        _ => return Err(UNKNOWN),
    };
    if !RATES.contains(&rate) {
        return Err(UNKNOWN);
    }
    let sample = match bits {
        8 => SAMPLE_U8,
        16 => SAMPLE_I16,
        24 => SAMPLE_I24,
        _ if float => SAMPLE_F32,
        _ => SAMPLE_I32,
    };
    Ok(StreamFormat { rate, channels, mask, sample, ring: 0, flags: 0, session: [0; 16] })
}

/// A WAVEFORMATEX (its bytes as they lie in a file or in memory) as a
/// stream's format; `Err`: the MMRESULT.
pub fn stream_format(bytes: &[u8]) -> Result<StreamFormat, u32> {
    judge(bytes).map_err(|refusal| refusal.open)
}

/// The bytes of a program's WAVEFORMATEX that matter, and how many. Only
/// what its tag and cbSize promise is read.
///
/// # Safety
/// `p` points to a PCMWAVEFORMAT or, if its tag is not PCM, to a
/// WAVEFORMATEX with cbSize bytes after it.
pub unsafe fn read(p: *const u8) -> ([u8; EXTENSIBLE_BYTES], usize) {
    let mut bytes = [0; EXTENSIBLE_BYTES];
    // SAFETY: at most as many bytes as the caller promises.
    unsafe {
        core::ptr::copy_nonoverlapping(p, bytes.as_mut_ptr(), PCM_BYTES);
        let tag = u16_at(&bytes, 0);
        if tag == WAVE_FORMAT_PCM {
            return (bytes, PCM_BYTES);
        }
        core::ptr::copy_nonoverlapping(p, bytes.as_mut_ptr(), PLAIN_BYTES);
        if tag != WAVE_FORMAT_EXTENSIBLE || u16_at(&bytes, 16) < EXTRA {
            return (bytes, PLAIN_BYTES);
        }
        core::ptr::copy_nonoverlapping(p, bytes.as_mut_ptr(), EXTENSIBLE_BYTES);
    }
    (bytes, EXTENSIBLE_BYTES)
}

/// Bits of a speaker mask that lie to the listener's left and right.
const LEFT: u32 = 0x9251;
const RIGHT: u32 = 0x2_44A2;

/// waveOutSetVolume's value (left in the low word, right in the high one)
/// as a factor for each channel; speakers in the middle get the mean.
pub fn channel_volumes(volume: u32, format: &StreamFormat) -> [f32; MAX_CHANNELS] {
    let left = (volume & 0xFFFF) as f32 / 65535.0;
    let right = (volume >> 16) as f32 / 65535.0;
    // The speakers of 1 to 8 channels without a mask.
    const USUAL: [u32; MAX_CHANNELS] = [0x4, 0x3, 0x7, 0x33, 0x37, 0x3F, 0x13F, 0x63F];
    let mut mask = match format.mask {
        0 => USUAL.get((format.channels as usize).wrapping_sub(1)).copied().unwrap_or(0),
        mask => mask,
    };
    core::array::from_fn(|_| {
        let speaker = mask & mask.wrapping_neg();
        mask ^= speaker;
        if speaker & LEFT != 0 {
            left
        } else if speaker & RIGHT != 0 {
            right
        } else {
            (left + right) / 2.0
        }
    })
}
