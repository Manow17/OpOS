//! Which formats an effect takes, and what it proposes instead: the answers
//! of IsInputFormatSupported, IsOutputFormatSupported and LockForProcess,
//! measured with some 1,300 pairs of formats on Windows.

use crate::abi::{E_INVALIDARG, Extensible, MAX_CHANNELS, MAX_RATE, MIN_RATE, S_OK, TAG_ADPCM, TAG_EXTENSIBLE, TAG_FLOAT, TAG_PCM, WaveFormat, subtype};
use opos_com::{E_OUTOFMEMORY, alloc};

/// XAPO_E_FORMAT_UNSUPPORTED.
pub const E_FORMAT_UNSUPPORTED: i32 = 0x8897_0001u32 as i32;

const TAG_WMA2: u16 = 0x161;
const TAG_WMA3: u16 = 0x162;
const TAG_XMA: u16 = 0x165;
const TAG_XMA2: u16 = 0x166;

/// Which channel counts an effect takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Channels {
    /// As many out as in.
    Same,
    /// One or two, as many out as in; it proposes one for more.
    Few,
    /// One or two in; as many or 5.1 out, or 7.1 if `wide`.
    Spread { wide: bool },
}

/// What an effect takes.
pub struct Rules {
    pub channels: Channels,
    pub rates: (u32, u32),
    /// The speakers of a proposed 5.1 (2.7 has them at the back).
    pub surround: u32,
}

/// A valid format, as far as effects care.
#[derive(Clone, Copy)]
struct Asked {
    /// 32-bit floating point.
    float: bool,
    channels: u16,
    rate: u32,
    mask: u32,
}

/// Reads a format; None if it contradicts itself.
unsafe fn read(format: *const WaveFormat, surround: u32) -> Option<Asked> {
    if format.is_null() {
        return None;
    }
    // SAFETY: the caller's format; one marked extensible has the extension.
    let (f, extension) = unsafe {
        let f = format.read_unaligned();
        (f, (f.tag == TAG_EXTENSIBLE && f.extra >= 22).then(|| format.add(1).cast::<Extensible>().read_unaligned()))
    };
    if f.channels == 0 || f.rate == 0 {
        return None;
    }
    let even = u32::from(f.block) == u32::from(f.channels) * u32::from(f.bits) / 8 && f.bytes_per_second == f.rate.wrapping_mul(u32::from(f.block));
    let whole = matches!(f.bits, 8 | 16 | 24 | 32) && even;
    let speakers = [4, 3, 0xB, 0x33, 0x3B, surround, 0x70F, 0x63F].get(usize::from(f.channels) - 1).copied().unwrap_or(0);
    let mut asked = Asked { float: false, channels: f.channels, rate: f.rate, mask: speakers };
    let valid = match f.tag {
        TAG_PCM => whole,
        TAG_FLOAT => {
            asked.float = true;
            f.bits == 32 && even
        }
        TAG_WMA2 | TAG_WMA3 => f.bits == 16 && f.bytes_per_second != 0,
        // They have rules of their own, which no effect's caller meets.
        TAG_ADPCM | TAG_XMA | TAG_XMA2 => false,
        TAG_EXTENSIBLE => {
            let Extensible { valid_bits, mask, sub } = extension?;
            asked.mask = mask;
            asked.float = sub == subtype(TAG_FLOAT) && valid_bits == 32;
            let speakers = mask == 0 || mask.count_ones() == u32::from(f.channels);
            speakers
                && if sub == subtype(TAG_PCM) {
                    whole && matches!(valid_bits, 0 | 8 | 16 | 20 | 24 | 32) && valid_bits <= f.bits
                } else if sub == subtype(TAG_FLOAT) {
                    f.bits == 32 && even && matches!(valid_bits, 0 | 32)
                } else {
                    true
                }
        }
        _ => true,
    };
    valid.then_some(asked)
}

impl Rules {
    /// The nearest channels and rate the effect has at all.
    fn nearest(&self, asked: &Asked) -> (u16, u32) {
        let channels = if self.channels == Channels::Few && asked.channels > 2 { 1 } else { asked.channels.min(MAX_CHANNELS as u16) };
        (channels, asked.rate.clamp(self.rates.0, self.rates.1))
    }

    /// What to take instead of `asked` beside a format of `other`, if anything.
    fn instead(&self, other: &Asked, asked: &Asked) -> Result<Option<(u16, u32)>, i32> {
        let had = (asked.channels, asked.rate);
        if !other.float || self.nearest(other) != (other.channels, other.rate) {
            return Err(E_INVALIDARG);
        }
        let Channels::Spread { wide } = self.channels else {
            let near = self.nearest(asked);
            let wanted = if !asked.float || near != had { near } else { (other.channels, other.rate) };
            return Ok((!asked.float || wanted != had).then_some(wanted));
        };
        if other.channels > 2 {
            return Err(E_INVALIDARG);
        }
        // The reverb corrects one thing at a time.
        let near = self.nearest(asked);
        if !asked.float || near != had {
            return Ok(Some(near));
        }
        if asked.rate != other.rate {
            return Ok(Some((asked.channels, other.rate)));
        }
        let spread = asked.channels == other.channels || asked.channels == 6 || (wide && asked.channels == 8);
        let wanted = (if spread { asked.channels } else { other.channels }, asked.rate.clamp(REVERB_RATES.0, REVERB_RATES.1));
        Ok((wanted != had).then_some(wanted))
    }

    /// Whether the effect takes `asked` beside `other`; if not, a format
    /// it would take goes to `out` (the caller frees it), whose block size
    /// and bytes per second are, as on Windows, still those asked for.
    ///
    /// # Safety
    /// The formats are null or readable, `out` null or writable.
    pub unsafe fn supported(&self, other: *const WaveFormat, asked: *const WaveFormat, out: *mut *mut WaveFormat) -> i32 {
        // SAFETY: the caller's contract.
        let (Some(other), Some(wish)) = (unsafe { (read(other, self.surround), read(asked, self.surround)) }) else {
            return E_INVALIDARG;
        };
        let (channels, rate) = match self.instead(&other, &wish) {
            Err(code) => return code,
            Ok(None) => return S_OK,
            Ok(Some(instead)) => instead,
        };
        if !out.is_null() {
            let made = alloc(size_of::<WaveFormat>() + size_of::<Extensible>()).cast::<WaveFormat>();
            if made.is_null() {
                return E_OUTOFMEMORY;
            }
            // SAFETY: a fresh block of the size of both; `asked` was read before.
            unsafe {
                made.write_unaligned(WaveFormat { tag: TAG_EXTENSIBLE, channels, rate, bits: 32, extra: size_of::<Extensible>() as u16, ..asked.read_unaligned() });
                made.add(1).cast::<Extensible>().write_unaligned(Extensible { valid_bits: 32, mask: wish.mask, sub: subtype(TAG_FLOAT) });
                out.write_unaligned(made);
            }
        }
        E_FORMAT_UNSUPPORTED
    }
}

/// XAUDIO2FX_REVERB_MIN_FRAMERATE and _MAX_FRAMERATE.
pub const REVERB_RATES: (u32, u32) = (20_000, 48_000);
/// Every rate of XAudio2.
pub const RATES: (u32, u32) = (MIN_RATE, MAX_RATE);

/// Whether samples are floating point as LockForProcess of the meter sees
/// it, which looks at nothing else.
///
/// # Safety
/// `format` is readable, with its extension if it says it has one.
pub unsafe fn is_float(format: *const WaveFormat) -> bool {
    // SAFETY: the caller's contract.
    unsafe {
        match format.read_unaligned().tag {
            TAG_EXTENSIBLE => {
                let Extensible { sub, .. } = format.add(1).cast::<Extensible>().read_unaligned();
                sub == subtype(TAG_FLOAT)
            }
            tag => tag == TAG_FLOAT,
        }
    }
}
