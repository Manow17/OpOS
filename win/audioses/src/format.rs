//! What a program's samples look like: WAVEFORMATEX, WAVEFORMATEXTENSIBLE
//! and the mix's own format.
//!
//! Measured on Windows 11 (`wasfmt.c`, `wasinit.c`). A header that
//! contradicts itself is E_INVALIDARG, one that is sound but not taken
//! AUDCLNT_E_UNSUPPORTED_FORMAT. A plain header is for one or two channels.
//! Taken are integers of 8, 16, 24 and 32 bits (24 or 20 valid ones in 32
//! too) and floats of 32, of the mix's rate and channels; others only with
//! AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM or, for the rate,
//! AUDCLNT_STREAMFLAGS_RATEADJUST. What IsFormatSupported says of the rest
//! changed on one PC from one hour to the next: here it proposes the mix's
//! format whenever Initialize would refuse a header it can read.

use crate::hr;
use core::ffi::c_void;
use opos_audio::Sample;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, Guid, S_FALSE, S_OK, guid};
use opos_winabi::audio::{MAX_CHANNELS, RATE, SAMPLE_F32, SAMPLE_I16, SAMPLE_I24, SAMPLE_I32, SAMPLE_U8};

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
const SUB_PCM: Guid = guid("00000001-0000-0010-8000-00AA00389B71");
const SUB_FLOAT: Guid = guid("00000003-0000-0010-8000-00AA00389B71");
/// The bytes a WAVEFORMATEXTENSIBLE has after its WAVEFORMATEX.
const MORE: u16 = 22;

/// The mix's channels: front left and front right.
pub const MIX_CHANNELS: u32 = 2;
const MIX_MASK: u32 = 3;

/// The rates the kernel takes. (Windows: up to 384,000.)
const RATES: core::ops::RangeInclusive<u32> = 1_000..=200_000;
/// Every SPEAKER_* bit the kernel knows.
const SPEAKERS: u32 = 0x3_FFFF;

pub const RATEADJUST: u32 = 0x0010_0000;
pub const AUTOCONVERTPCM: u32 = 0x8000_0000;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Wave {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_a_second: u32,
    block: u16,
    bits: u16,
    more: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Extensible {
    wave: Wave,
    valid: u16,
    mask: u32,
    sub: Guid,
}

/// The mix's format, as GetMixFormat gives it.
static MIX: Extensible = Extensible {
    wave: Wave {
        tag: EXTENSIBLE,
        channels: MIX_CHANNELS as u16,
        rate: RATE,
        bytes_a_second: RATE * MIX_CHANNELS * 4,
        block: MIX_CHANNELS as u16 * 4,
        bits: 32,
        more: MORE,
    },
    valid: 32,
    mask: MIX_MASK,
    sub: SUB_FLOAT,
};

/// Gives a program the mix's format, to be freed with CoTaskMemFree.
///
/// # Safety
/// `out` can be written.
pub unsafe fn give_mix(out: *mut *mut c_void) -> i32 {
    let p = opos_com::alloc(size_of::<Extensible>());
    // SAFETY: the caller's `out`, and new memory as large as that.
    unsafe {
        out.write(p);
        if p.is_null() {
            return E_OUTOFMEMORY;
        }
        (p as *mut Extensible).write_unaligned(MIX);
    }
    S_OK
}

/// A header as a program gave it.
pub struct Header {
    wave: Wave,
    /// Of an extensible one, if it is long enough to be one.
    extensible: Option<Extensible>,
}

/// Samples a stream can have.
#[derive(Clone, Copy)]
pub struct Format {
    pub rate: u32,
    pub channels: u32,
    /// SPEAKER_* bits, 0 for the usual ones.
    pub mask: u32,
    pub sample: Sample,
    /// Bytes of a frame.
    pub block: u32,
}

impl Header {
    /// # Safety
    /// `p` points to a WAVEFORMATEX and as many bytes more as it says.
    pub unsafe fn read(p: *const c_void) -> Header {
        // SAFETY: the caller's word; a header may lie anywhere.
        unsafe {
            let wave = (p as *const Wave).read_unaligned();
            let long = wave.tag == EXTENSIBLE && wave.more >= MORE;
            Header { wave, extensible: long.then(|| (p as *const Extensible).read_unaligned()) }
        }
    }

    /// The samples it describes, or why there are none like that.
    pub fn format(&self) -> Result<Format, i32> {
        let Wave { tag, channels, rate, bytes_a_second, block, bits, more } = self.wave;
        let (float, valid, mask) = match (tag, &self.extensible) {
            (PCM | FLOAT, _) => {
                if more != 0 || u32::from(channels) > MIX_CHANNELS || (tag == FLOAT && bits != 32 && bits != 64) {
                    return Err(E_INVALIDARG);
                }
                (tag == FLOAT, bits, 0)
            }
            (EXTENSIBLE, None) => return Err(E_INVALIDARG),
            (EXTENSIBLE, Some(x)) => {
                let (sub, valid, mask) = (x.sub, x.valid, x.mask);
                if sub != SUB_PCM && sub != SUB_FLOAT {
                    return Err(hr::UNSUPPORTED_FORMAT);
                }
                (sub == SUB_FLOAT, valid, mask)
            }
            _ => return Err(hr::UNSUPPORTED_FORMAT),
        };
        let sound = channels != 0
            && rate != 0
            && bits != 0
            && bits % 8 == 0
            && (float || bits <= 32)
            && (1..=bits).contains(&valid)
            && u32::from(block) == u32::from(channels) * u32::from(bits / 8)
            && u64::from(bytes_a_second) == u64::from(rate) * u64::from(block);
        if !sound {
            return Err(E_INVALIDARG);
        }
        let sample = match (float, bits, valid) {
            (false, 8, 8) => Sample::U8,
            (false, 16, 16) => Sample::I16,
            (false, 24, 24) => Sample::I24,
            // The valid bits are the upper ones, so the value is the same.
            (false, 32, 32 | 24 | 20) => Sample::I32,
            (true, 32, 32) => Sample::F32,
            _ => return Err(hr::UNSUPPORTED_FORMAT),
        };
        Ok(Format { rate, channels: u32::from(channels), mask, sample, block: u32::from(block) })
    }

    /// The samples, if a stream with these AUDCLNT_STREAMFLAGS_* takes them.
    pub fn taken(&self, flags: u32) -> Result<Format, i32> {
        let f = self.format()?;
        let rate = if flags & (AUTOCONVERTPCM | RATEADJUST) != 0 { RATES.contains(&f.rate) } else { f.rate == RATE };
        let channels = if flags & AUTOCONVERTPCM != 0 { f.channels <= MAX_CHANNELS as u32 } else { f.channels == MIX_CHANNELS };
        if rate && channels { Ok(f) } else { Err(hr::UNSUPPORTED_FORMAT) }
    }

    /// Whether the rate and the channels are the mix's.
    pub fn is_paced_as_mix(&self) -> bool {
        self.wave.rate == RATE && u32::from(self.wave.channels) == MIX_CHANNELS
    }

    /// IsFormatSupported: S_OK, S_FALSE (the mix's format is close) or why
    /// not even that.
    pub fn supported(&self) -> i32 {
        let Wave { tag, channels, .. } = self.wave;
        match self.taken(0) {
            Ok(_) => S_OK,
            Err(_) if channels == 0 || (tag == EXTENSIBLE && self.extensible.is_none()) => E_INVALIDARG,
            Err(_) if tag != EXTENSIBLE && u32::from(channels) > MIX_CHANNELS => hr::UNSUPPORTED_FORMAT,
            Err(_) => S_FALSE,
        }
    }
}

impl Format {
    /// The kernel's SAMPLE_*.
    pub fn kind(&self) -> u32 {
        match self.sample {
            Sample::U8 => SAMPLE_U8,
            Sample::I16 => SAMPLE_I16,
            Sample::I24 => SAMPLE_I24,
            Sample::I32 => SAMPLE_I32,
            Sample::F32 => SAMPLE_F32,
        }
    }

    /// The speakers, or 0 (the usual ones) if they do not fit the channels:
    /// Windows takes any mask.
    pub fn speakers(&self) -> u32 {
        if self.mask & !SPEAKERS == 0 && self.mask.count_ones() == self.channels { self.mask } else { 0 }
    }

    /// The byte that silence is made of.
    pub fn silence(&self) -> u8 {
        if self.sample == Sample::U8 { 0x80 } else { 0 }
    }
}
