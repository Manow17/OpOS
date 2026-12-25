//! Samplers in 16 bytes, and the border colours they name.

use crate::float::{nearest, sqrt};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use opos_gputypes::{Compare, Filter, SAMPLER_BYTES, SamplerDesc, Wrap};

/// A sampler taken apart.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Sampler {
    pub min: Filter,
    pub mag: Filter,
    pub mip: Filter,
    pub anisotropy: u32,
    pub wrap: [Wrap; 3],
    pub compare: Option<Compare>,
    pub border: u32,
    pub bias: f32,
    pub min_lod: f32,
    pub max_lod: f32,
}

const WRAPS: [Wrap; 8] = {
    use Wrap::*;
    [Repeat, Mirror, Clamp, Border, MirrorOnce, Clamp, Clamp, Clamp]
};
const COMPARES: [Compare; 8] = {
    use Compare::*;
    [Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always]
};

/// A sampler as the software GPU's sampler heap holds it: the choices in the
/// first word, the bias in 256ths and the border's number, then the two ends
/// of the mips. `border` is its index in [`borders`].
pub fn pack_sampler(desc: &SamplerDesc, border: u32) -> [u8; SAMPLER_BYTES] {
    let linear = |filter| (filter == Filter::Linear) as u32;
    let mut word = linear(desc.min) | linear(desc.mag) << 1 | linear(desc.mip) << 2;
    word |= desc.anisotropy.clamp(1, 16) << 3;
    for (i, wrap) in desc.wrap.iter().enumerate() {
        word |= (WRAPS.iter().position(|w| w == wrap).unwrap_or(0) as u32) << (8 + 3 * i);
    }
    if let Some(compare) = desc.compare {
        word |= 1 << 17 | (COMPARES.iter().position(|c| *c == compare).unwrap_or(0) as u32) << 18;
    }
    // Direct3D's range.
    let bias = nearest(desc.bias.clamp(-16.0, 15.99) * 256.0) as i16;
    let mut out = [0; SAMPLER_BYTES];
    out[..4].copy_from_slice(&word.to_le_bytes());
    out[4..6].copy_from_slice(&bias.to_le_bytes());
    out[6..8].copy_from_slice(&(border as u16).to_le_bytes());
    out[8..12].copy_from_slice(&desc.min_lod.to_le_bytes());
    out[12..16].copy_from_slice(&desc.max_lod.to_le_bytes());
    out
}

impl Sampler {
    pub fn unpack(bytes: &[u8; SAMPLER_BYTES]) -> Sampler {
        let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let first = word(0);
        let filter = |bit: u32| if first >> bit & 1 != 0 { Filter::Linear } else { Filter::Point };
        Sampler {
            min: filter(0),
            mag: filter(1),
            mip: filter(2),
            anisotropy: first >> 3 & 31,
            wrap: [8, 11, 14].map(|at| WRAPS[(first >> at & 7) as usize]),
            compare: (first >> 17 & 1 != 0).then(|| COMPARES[(first >> 18 & 7) as usize]),
            border: word(4) >> 16,
            bias: word(4) as i16 as f32 / 256.0,
            min_lod: f32::from_bits(word(8)),
            max_lod: f32::from_bits(word(12)),
        }
    }

    /// With a shader's least mip of the view, which goes before both limits.
    /// WARP counts mips in 256ths of 32 bits: for what does not fit it takes
    /// mip 0 as if smaller than the texture, and for NaN as if larger.
    pub fn raise(&mut self, least: f32) {
        if least < 8_388_608.0 {
            self.min_lod = self.min_lod.max(least);
        } else {
            self.max_lod = 0.0;
            self.min_lod = if least.is_nan() { 0.0 } else { f32::MIN_POSITIVE };
        }
    }
}

const CHUNK: usize = 256;
type Chunk = [[AtomicU32; 4]; CHUNK];

/// The border colours in use, each once. They are only ever added, so reading
/// takes no lock; there is room for 65,536.
pub struct Borders {
    chunks: [AtomicPtr<Chunk>; CHUNK],
    count: AtomicU32,
    lock: AtomicBool,
}

static BORDERS: Borders = Borders {
    chunks: [const { AtomicPtr::new(core::ptr::null_mut()) }; CHUNK],
    count: AtomicU32::new(0),
    lock: AtomicBool::new(false),
};

pub fn borders() -> &'static Borders {
    &BORDERS
}

impl Borders {
    /// A colour's index, for [`pack_sampler`]. When no more fit, that of the
    /// nearest colour.
    pub fn add(&self, color: [f32; 4]) -> u32 {
        while self.lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        let count = self.count.load(Ordering::Relaxed);
        let bits = color.map(f32::to_bits);
        let found = (0..count).find(|&i| self.get(i).map(f32::to_bits) == bits);
        let index = found.unwrap_or_else(|| {
            if count as usize == CHUNK * CHUNK {
                return (0..count).min_by(|&a, &b| far(self.get(a), color).total_cmp(&far(self.get(b), color))).unwrap_or(0);
            }
            let slot = &self.chunks[count as usize / CHUNK];
            if slot.load(Ordering::Relaxed).is_null() {
                let chunk: Box<Chunk> = Box::new([const { [const { AtomicU32::new(0) }; 4] }; CHUNK]);
                slot.store(Box::into_raw(chunk), Ordering::Release);
            }
            // SAFETY: a chunk is never given back.
            let chunk = unsafe { &*slot.load(Ordering::Relaxed) };
            for (to, bits) in chunk[count as usize % CHUNK].iter().zip(bits) {
                to.store(bits, Ordering::Relaxed);
            }
            self.count.store(count + 1, Ordering::Release);
            count
        });
        self.lock.store(false, Ordering::Release);
        index
    }

    /// The colour with this index; zeros if there is none.
    #[inline]
    pub fn get(&self, index: u32) -> [f32; 4] {
        if index >= self.count.load(Ordering::Acquire) {
            return [0.0; 4];
        }
        // SAFETY: below the count, the chunk is there for good.
        let chunk = unsafe { &*self.chunks[index as usize / CHUNK].load(Ordering::Acquire) };
        chunk[index as usize % CHUNK].each_ref().map(|c| f32::from_bits(c.load(Ordering::Relaxed)))
    }
}

fn far(a: [f32; 4], b: [f32; 4]) -> f32 {
    sqrt((0..4).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum())
}
