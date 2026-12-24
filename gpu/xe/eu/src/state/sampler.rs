//! SAMPLER_STATE and its border colour.

use super::surface::bits;
use crate::memory::Memory;
use opos_gputypes::{Compare, Error, Filter, SAMPLER_BYTES, SamplerDesc, Wrap};
use opos_texture::{borders, pack_sampler};

pub struct Sampler {
    /// As the software GPU's heap has it; none: it gives zeros.
    pub packed: Option<[u8; SAMPLER_BYTES]>,
    /// Colours of sRGB formats stay as they are.
    pub plain: bool,
}

/// The state's four words; `border` is what its pointer is relative to.
pub fn sampler(w: &[u32; 4], border: u64, memory: &Memory) -> Result<Sampler, Error> {
    if bits(w[0], 31, 31) == 1 {
        return Ok(Sampler { packed: None, plain: false });
    }
    // 8-bit border colours, a chroma key, gathers by force, weights returned,
    // coordinates in texels.
    if bits(w[0], 29, 29) | bits(w[1], 7, 7) | bits(w[2], 5, 5) | bits(w[2], 3, 2) | bits(w[3], 10, 10) != 0 {
        return Err(Error::Unsupported);
    }
    // A minimum or maximum of the texels, or a comparison unasked.
    if bits(w[3], 9, 9) == 1 && bits(w[3], 23, 22) != 0 {
        return Err(Error::Unsupported);
    }
    let filter = |code| match code {
        0 => Ok(Filter::Point),
        1 | 2 => Ok(Filter::Linear),
        _ => Err(Error::Invalid("a sampler's filter is reserved")),
    };
    let (min, mag) = (bits(w[0], 16, 14), bits(w[0], 19, 17));
    let fixed = |bits: u32| bits as f32 / 256.0;
    let (min_lod, max_lod) = (fixed(bits(w[1], 31, 20)), fixed(bits(w[1], 19, 8)));
    let (mip, max_lod) = match bits(w[0], 21, 20) {
        0 => (Filter::Point, min_lod),
        1 => (Filter::Point, max_lod.max(min_lod)),
        3 => (Filter::Linear, max_lod.max(min_lod)),
        _ => return Err(Error::Invalid("a sampler's mip filter is reserved")),
    };
    // Clamping first can only turn a minified texture into a magnified one or back.
    if bits(w[0], 28, 27) == 2 && min != mag && (min_lod > 0.0 || max_lod <= 0.0) {
        return Err(Error::Unsupported);
    }
    let wrap = |high| match bits(w[3], high, high - 2) {
        0 => Ok(Wrap::Repeat),
        1 => Ok(Wrap::Mirror),
        2 | 3 => Ok(Wrap::Clamp), // 3: a cube's, whose edges always meet
        4 => Ok(Wrap::Border),
        5 => Ok(Wrap::MirrorOnce),
        _ => Err(Error::Unsupported),
    };
    // The manual's functions say when a texel gives 0; the layer's, with the
    // reference first, when it gives 1.
    let compare = [
        Compare::Never,
        Compare::Always,
        Compare::LessEqual,
        Compare::NotEqual,
        Compare::Less,
        Compare::GreaterEqual,
        Compare::Equal,
        Compare::Greater,
    ][bits(w[1], 3, 1) as usize];
    let border = memory.words::<4>(border + u64::from(w[2] & !63)).map(f32::from_bits);
    let desc = SamplerDesc {
        min: filter(min)?,
        mag: filter(mag)?,
        mip,
        wrap: [wrap(8)?, wrap(5)?, wrap(2)?],
        anisotropy: if min == 2 { 2 * (bits(w[3], 21, 19) + 1) } else { 1 },
        compare: Some(compare),
        border,
        bias: ((bits(w[0], 13, 1) << 19) as i32 >> 19) as f32 / 256.0,
        min_lod,
        max_lod,
    };
    Ok(Sampler { packed: Some(pack_sampler(&desc, borders().add(border))), plain: bits(w[2], 1, 1) == 1 })
}
