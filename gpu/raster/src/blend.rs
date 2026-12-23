//! What happens to a colour on its way into a target: clamping, blending or
//! a logic operation, the channel mask. Four pixels at a time, channel by
//! channel.

use crate::Plane;
use crate::math::Four;
use crate::texel::{self, Kind, Packed};
use opos_gputypes::{Blend, BlendOp, Factor, Format, Target};

/// How a draw writes one of its targets.
#[derive(Clone, Copy)]
pub struct Writer {
    pub plane: Plane,
    pub bytes: usize,
    kind: Kind,
    what: What,
    constant: [f32; 4],
    /// The bits of a texel that may change; none: all of them.
    mask: Option<u128>,
    /// Four pixels are loaded and stored at once.
    packed: Option<Packed>,
}

#[derive(Clone, Copy)]
enum What {
    Replace,
    Blend(Blend),
    Logic(u8),
}

/// Direct3D 12's logic operations by number.
fn logic(op: u8, s: u128, d: u128) -> u128 {
    match op {
        0 => 0,
        1 => u128::MAX,
        2 => s,
        3 => !s,
        4 => d,
        5 => !d,
        6 => s & d,
        7 => !(s & d),
        8 => s | d,
        9 => !(s | d),
        10 => s ^ d,
        11 => !(s ^ d),
        12 => s & !d,
        13 => !s & d,
        14 => s | !d,
        _ => !s | d,
    }
}

/// The channels of four pixels, as bits or whole numbers.
pub type Words = [[u32; 4]; 4];

/// What a blend works on: channels of four pixels.
struct Sides {
    src: [Four; 4],
    src1: [Four; 4],
    dst: [Four; 4],
    constant: [f32; 4],
}

/// The factor of channel `c`.
#[inline(always)]
fn factor(f: Factor, c: usize, v: &Sides) -> Four {
    let one = Four::all(1.0);
    match f {
        Factor::Zero => Four::all(0.0),
        Factor::One => one,
        Factor::Src => v.src[c],
        Factor::InvSrc => one - v.src[c],
        Factor::SrcAlpha => v.src[3],
        Factor::InvSrcAlpha => one - v.src[3],
        Factor::Dst => v.dst[c],
        Factor::InvDst => one - v.dst[c],
        Factor::DstAlpha => v.dst[3],
        Factor::InvDstAlpha => one - v.dst[3],
        Factor::SrcAlphaSat if c == 3 => one,
        Factor::SrcAlphaSat => v.src[3].min(one - v.dst[3]),
        Factor::Constant => Four::all(v.constant[c]),
        Factor::InvConstant => Four::all(1.0 - v.constant[c]),
        Factor::Src1 => v.src1[c],
        Factor::InvSrc1 => one - v.src1[c],
        Factor::Src1Alpha => v.src1[3],
        Factor::InvSrc1Alpha => one - v.src1[3],
    }
}

/// Channel `c`; the product with `Zero` is 0 whatever the other side holds.
#[inline(always)]
fn mix(op: BlendOp, fs: Factor, fd: Factor, c: usize, v: &Sides) -> Four {
    let times = |f: Factor, of: Four| {
        let by = factor(f, c, v);
        if f == Factor::Zero { by } else { of * by }
    };
    let (s, d) = (v.src[c], v.dst[c]);
    match op {
        BlendOp::Add => times(fs, s) + times(fd, d),
        BlendOp::Sub => times(fs, s) - times(fd, d),
        BlendOp::RevSub => times(fd, d) - times(fs, s),
        BlendOp::Min => s.min(d),
        BlendOp::Max => s.max(d),
    }
}

/// Brings numbers into the range the format can hold, before they are
/// blended; not-a-number becomes 0.
#[inline(always)]
fn limit(kind: Kind, v: Four) -> Four {
    match kind {
        Kind::Unorm => v.clamp(0.0, 1.0),
        Kind::Snorm => v.numbers().clamp(-1.0, 1.0),
        _ => v,
    }
}

/// Whether a blend looks at the shader's second colour.
fn dual(b: &Blend) -> bool {
    [b.src, b.dst, b.src_alpha, b.dst_alpha].iter().any(|f| matches!(f, Factor::Src1 | Factor::InvSrc1 | Factor::Src1Alpha | Factor::InvSrc1Alpha))
}

impl Writer {
    /// None: the target takes nothing.
    pub fn new(target: &Target, plane: &Plane, constant: [f32; 4]) -> Option<Writer> {
        let format = plane.format;
        let bits = texel::channels(format);
        let (mut mask, mut all) = (0, 0);
        for (i, b) in bits.iter().enumerate() {
            all |= b;
            if target.mask & 1 << i != 0 {
                mask |= b;
            }
        }
        if mask == 0 {
            return None;
        }
        let kind = texel::kind(format);
        let what = match (target.logic, target.blend) {
            (Some(op), _) => What::Logic(op),
            (None, Some(b)) if kind != Kind::Integer => What::Blend(b),
            _ => What::Replace,
        };
        // Bits no channel has (the X of BGRX) are written as they come.
        let mask = (mask != all).then_some(mask);
        Some(Writer { plane: *plane, bytes: texel::bytes(format), kind, what, constant: limit(kind, Four::new(constant)).to_bits().map(f32::from_bits), mask, packed: Packed::of(format) })
    }

    fn format(&self) -> Format {
        self.plane.format
    }

    /// Whether it needs the shader's second colour.
    pub fn dual(&self) -> bool {
        matches!(&self.what, What::Blend(b) if dual(b))
    }

    /// Writes one sample of the pixels `lanes` out of four: `src` as the
    /// shader put them out, `src1` its second colours, channel by channel.
    ///
    /// # Safety
    /// `at` are samples of the plane for these pixels, and no other thread
    /// uses them.
    #[inline]
    pub unsafe fn write(&self, at: [*mut u8; 4], lanes: u32, src: &Words, src1: &Words) {
        let lit = |l: &usize| lanes >> l & 1 != 0;
        let n = self.bytes;
        let mut new = *src;
        if let What::Blend(b) = &self.what {
            let mut old = [[0; 4]; 4];
            // SAFETY: texels of the plane.
            unsafe {
                if let Some(packed) = self.packed {
                    old = packed.load(core::array::from_fn(|l| if lit(&l) { at[l].cast::<u32>().read_unaligned() } else { 0 }));
                } else {
                    for l in (0..4).filter(lit) {
                        let texel = texel::load(self.format(), core::slice::from_raw_parts(at[l], n));
                        (0..4).for_each(|c| old[c][l] = texel[c]);
                    }
                }
            }
            let floats = |v: &Words| v.each_ref().map(|c| limit(self.kind, Four::from_bits(c)));
            let sides = Sides { src: floats(src), src1: floats(src1), dst: old.each_ref().map(Four::from_bits), constant: self.constant };
            for c in 0..3 {
                new[c] = mix(b.op, b.src, b.dst, c, &sides).to_bits();
            }
            new[3] = mix(b.op_alpha, b.src_alpha, b.dst_alpha, 3, &sides).to_bits();
        }
        let whole = self.mask.is_none() && !matches!(self.what, What::Logic(_));
        if let (true, Some(packed)) = (whole, self.packed) {
            let texels = packed.store(&new);
            for l in (0..4).filter(lit) {
                // SAFETY: as above.
                unsafe { at[l].cast::<u32>().write_unaligned(texels[l]) };
            }
            return;
        }
        for l in (0..4).filter(lit) {
            // SAFETY: as above.
            let place = unsafe { core::slice::from_raw_parts_mut(at[l], n) };
            let colour = core::array::from_fn(|c| new[c][l]);
            if whole {
                texel::store(self.format(), colour, place);
                continue;
            }
            let (mut value, mut old) = ([0u8; 16], [0u8; 16]);
            texel::store(self.format(), colour, &mut value[..n]);
            old[..n].copy_from_slice(place);
            let (mut value, old) = (u128::from_le_bytes(value), u128::from_le_bytes(old));
            if let What::Logic(op) = self.what {
                value = logic(op, value, old);
            }
            let mask = self.mask.unwrap_or(u128::MAX);
            place.copy_from_slice(&(old & !mask | value & mask).to_le_bytes()[..n]);
        }
    }
}
