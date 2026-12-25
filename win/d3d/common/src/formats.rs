//! DXGI's formats, all of them, as the runtimes ask about them.
//!
//! The layer has no typeless formats: a texture is made in one format of its
//! family ([`stored`]) and seen in any other. What an adapter can do is asked
//! once, and gives Direct3D 11's and 12's answers ([`Formats`]).

use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::d3d12::*;
use opos_gpu::Device;
use opos_gputypes::{Dimension, Format, TextureDesc, usage};

/// Formats that share their bits, by the number of the typeless one, or their
/// own where there is none.
struct Family {
    number: u8,
    /// Of a texel or block, as Direct3D 11 maps it: depth and stencil together.
    bytes: u8,
    block: u8,
    /// What a texture is made in.
    color: Format,
    /// The same with depth.
    depth: Option<Format>,
    members: &'static [Format],
}

const fn family(number: u8, bytes: u8, block: u8, members: &'static [Format], depth: Option<Format>) -> Family {
    Family { number, bytes, block, color: members[0], depth, members }
}

/// The first of each is the one that a texture of colour is made in: it can
/// do all that the others can.
const FAMILIES: [Family; 28] = {
    use Format::*;
    [
        family(1, 16, 1, &[Rgba32Float, Rgba32Uint, Rgba32Sint], None),
        family(5, 12, 1, &[Rgb32Float, Rgb32Uint, Rgb32Sint], None),
        family(9, 8, 1, &[Rgba16Float, Rgba16Unorm, Rgba16Uint, Rgba16Snorm, Rgba16Sint], None),
        family(15, 8, 1, &[Rg32Float, Rg32Uint, Rg32Sint], None),
        family(19, 8, 1, &[D32FloatS8, R32FloatX8, X32G8Uint], Some(D32FloatS8)),
        family(23, 4, 1, &[Rgb10a2Unorm, Rgb10a2Uint], None),
        family(26, 4, 1, &[R11g11b10Float], None),
        family(27, 4, 1, &[Rgba8Unorm, Rgba8Srgb, Rgba8Uint, Rgba8Snorm, Rgba8Sint], None),
        family(33, 4, 1, &[Rg16Float, Rg16Unorm, Rg16Uint, Rg16Snorm, Rg16Sint], None),
        family(39, 4, 1, &[R32Float, D32Float, R32Uint, R32Sint], Some(D32Float)),
        family(44, 4, 1, &[D24UnormS8, R24UnormX8, X24G8Uint], Some(D24UnormS8)),
        family(48, 2, 1, &[Rg8Unorm, Rg8Uint, Rg8Snorm, Rg8Sint], None),
        family(53, 2, 1, &[R16Float, D16Unorm, R16Unorm, R16Uint, R16Snorm, R16Sint], Some(D16Unorm)),
        family(60, 1, 1, &[R8Unorm, R8Uint, R8Snorm, R8Sint], None),
        family(65, 1, 1, &[A8Unorm], None),
        family(67, 4, 1, &[Rgb9e5], None),
        family(70, 8, 4, &[Bc1Unorm, Bc1Srgb], None),
        family(73, 16, 4, &[Bc2Unorm, Bc2Srgb], None),
        family(76, 16, 4, &[Bc3Unorm, Bc3Srgb], None),
        family(79, 8, 4, &[Bc4Unorm, Bc4Snorm], None),
        family(82, 16, 4, &[Bc5Unorm, Bc5Snorm], None),
        family(85, 2, 1, &[B5g6r5Unorm], None),
        family(86, 2, 1, &[B5g5r5a1Unorm], None),
        family(90, 4, 1, &[Bgra8Unorm, Bgra8Srgb], None),
        family(92, 4, 1, &[Bgrx8Unorm, Bgrx8Srgb], None),
        family(94, 16, 4, &[Bc6hUf16, Bc6hSf16], None),
        family(97, 16, 4, &[Bc7Unorm, Bc7Srgb], None),
        family(115, 2, 1, &[Bgra4Unorm], None),
    ]
};

fn family_of(number: u32) -> Option<&'static Family> {
    FAMILIES.iter().find(|f| u32::from(f.number) == number || f.members.iter().any(|&m| m as u32 == number))
}

/// What a format is made of; the same on every adapter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    /// The same for all formats that a texture may be seen as.
    pub family: u32,
    pub typeless: bool,
    /// Of a texel, or of a block; of depth and stencil together where a texel
    /// has both (8 for D32_FLOAT_S8X24_UINT).
    pub bytes: u32,
    /// Texels on a side of a block: 1, or 4.
    pub block: u32,
    /// 2: depth and stencil.
    pub planes: u32,
}

/// None: no format that the layer has.
pub fn shape(number: u32) -> Option<Shape> {
    let f = family_of(number)?;
    let planes = 1 + u32::from(matches!(f.number, 19 | 44));
    Some(Shape { family: f.number.into(), typeless: format(number).is_none(), bytes: f.bytes.into(), block: f.block.into(), planes })
}

/// The layer's format of this number, if it is one that has a type.
pub fn format(number: u32) -> Option<Format> {
    FAMILIES.iter().flat_map(|f| f.members).copied().find(|&m| m as u32 == number)
}

/// What a texture of this format, typeless or not, is made in; `depth`: to be
/// a target of depth. Targets, views and clears name their own format.
pub fn stored(number: u32, depth: bool) -> Option<Format> {
    let f = family_of(number)?;
    if depth { f.depth } else { Some(f.color) }
}

/// Whether a texture of format `texture` may have a view of format `view`: as
/// Direct3D 12 has it, where the types do not matter. `write`: a view for
/// unordered access, which may also be one number of 32 bits.
pub fn sees(texture: u32, view: u32, write: bool) -> bool {
    let (Some(t), Some(v), Some(_)) = (family_of(texture), family_of(view), format(view)) else { return false };
    let one = matches!(view, 41..=43);
    t.number == v.number || write && one && t.bytes == 4 && t.block == 1 && t.depth.is_none()
}

/// The same by Direct3D 11's rule: a texture that has a type is seen in it.
/// (Back buffers are another matter.)
pub fn casts(texture: u32, view: u32, write: bool) -> bool {
    if format(texture).is_some() { texture == view } else { sees(texture, view, write) }
}

/// What the answers are made of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Numbers {
    /// It can be filtered and blended.
    Real,
    Unsigned,
    Signed,
}

fn numbers(format: Format) -> Numbers {
    use Format::*;
    match format {
        Rgba32Uint | Rgb32Uint | Rgba16Uint | Rg32Uint | X32G8Uint | Rgb10a2Uint | Rgba8Uint | Rg16Uint | R32Uint | X24G8Uint | Rg8Uint | R16Uint | R8Uint => Numbers::Unsigned,
        Rgba32Sint | Rgb32Sint | Rgba16Sint | Rg32Sint | Rgba8Sint | Rg16Sint | R32Sint | Rg8Sint | R16Sint | R8Sint => Numbers::Signed,
        _ => Numbers::Real,
    }
}

/// What an adapter can do with each format.
pub struct Formats {
    /// `usage` bits by DXGI's number.
    uses: [u8; 116],
}

impl Formats {
    pub(crate) fn of(device: &Device) -> Formats {
        let can = |format, usage| device.layout(&TextureDesc { dimension: Dimension::D2, format, width: 64, height: 64, depth: 1, layers: 1, mips: 1, samples: 1, usage }).is_ok();
        let mut uses = [0; 116];
        for &format in FAMILIES.iter().flat_map(|f| f.members) {
            uses[format as usize] = [usage::SAMPLED, usage::STORAGE, usage::TARGET, usage::DEPTH].into_iter().filter(|&bit| can(format, bit)).sum::<u32>() as u8;
        }
        // Nothing in Direct3D writes there: the fourth channel is nobody's.
        uses[Format::Bgrx8Unorm as usize] &= !(usage::STORAGE as u8);
        Formats { uses }
    }

    /// `usage` bits of a format that has a type; 0 for others.
    pub fn uses(&self, number: u32) -> u32 {
        self.uses.get(number as usize).copied().unwrap_or(0).into()
    }

    /// Whether a texture of this format can have so many samples. (There is
    /// one quality level of each count.)
    pub fn samples(&self, number: u32, count: u32) -> bool {
        const TARGETS: u32 = usage::TARGET | usage::DEPTH;
        match count {
            1 => family_of(number).is_some(),
            2 | 4 | 8 if format(number).is_some() => self.uses(number) & TARGETS != 0,
            2 | 4 | 8 => family_of(number).is_some_and(|f| f.members.iter().any(|&m| self.uses(m as u32) & TARGETS != 0)),
            _ => false,
        }
    }

    /// Direct3D 11's D3D11_FORMAT_SUPPORT and _SUPPORT2 at level 11_0; both 0
    /// for a format there is none of.
    pub fn support11(&self, number: u32) -> [u32; 2] {
        if number == 0 {
            return [D3D11_FORMAT_SUPPORT_BUFFER | D3D11_FORMAT_SUPPORT_CPU_LOCKABLE, 0];
        }
        let [mut one, two] = self.support12(number);
        if one != 0 {
            one |= D3D11_FORMAT_SUPPORT_CPU_LOCKABLE;
        }
        const MADE: u32 = D3D11_FORMAT_SUPPORT_SHADER_SAMPLE | D3D11_FORMAT_SUPPORT_RENDER_TARGET;
        if one & MADE == MADE {
            one |= D3D11_FORMAT_SUPPORT_MIP_AUTOGEN;
        }
        [one, two]
    }

    /// Direct3D 12's D3D12_FORMAT_SUPPORT1 and 2, as `support11`. (No tiles,
    /// overlays or sampler feedback.)
    pub fn support12(&self, number: u32) -> [u32; 2] {
        if number == 0 {
            return [D3D12_FORMAT_SUPPORT1_BUFFER, 0];
        }
        let Some(f) = family_of(number) else { return [0; 2] };
        let two_planes = matches!(f.number, 19 | 44);
        let depth = self.uses(number) & usage::DEPTH != 0;
        let mut one = D3D12_FORMAT_SUPPORT1_TEXTURE2D | D3D12_FORMAT_SUPPORT1_TEXTURECUBE | D3D12_FORMAT_SUPPORT1_MIP;
        let mut two = 0;
        let mut add = |when: bool, bits| one |= if when { bits } else { 0 };
        add(f.block == 1, D3D12_FORMAT_SUPPORT1_TEXTURE1D);
        add(!two_planes && !depth, D3D12_FORMAT_SUPPORT1_TEXTURE3D);
        add(f.members.len() > 1, D3D12_FORMAT_SUPPORT1_CAST_WITHIN_BIT_LAYOUT);
        add(depth, D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RENDERTARGET);
        // A format of depth is read through others of its family.
        let uses = if depth { 0 } else { self.uses(number) };
        let Some(format) = format(number).filter(|_| uses != 0) else { return [one, two] };
        use Format::*;
        let (real, target, reads) = (numbers(format) == Numbers::Real, uses & usage::TARGET != 0, uses & usage::SAMPLED != 0);
        let srgb = matches!(format, Rgba8Srgb | Bgra8Srgb | Bgrx8Srgb);
        let buffer = reads && f.block == 1 && !two_planes && !srgb && format != A8Unorm;
        let vertex = buffer && !matches!(format, Rgb9e5 | B5g6r5Unorm | B5g5r5a1Unorm | Bgra4Unorm);
        let compares = reads && matches!(format, R32Float | R16Unorm | R24UnormX8 | R32FloatX8);
        add(buffer, D3D12_FORMAT_SUPPORT1_BUFFER);
        add(vertex, D3D12_FORMAT_SUPPORT1_IA_VERTEX_BUFFER);
        add(matches!(format, R16Uint | R32Uint), D3D12_FORMAT_SUPPORT1_IA_INDEX_BUFFER);
        add(matches!(f.number, 1 | 5 | 15 | 39), D3D12_FORMAT_SUPPORT1_SO_BUFFER);
        add(reads, D3D12_FORMAT_SUPPORT1_SHADER_LOAD);
        add(reads && real, D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE | D3D12_FORMAT_SUPPORT1_SHADER_GATHER);
        add(compares, D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE_COMPARISON | D3D12_FORMAT_SUPPORT1_SHADER_GATHER_COMPARISON);
        add(target, D3D12_FORMAT_SUPPORT1_RENDER_TARGET | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RENDERTARGET);
        add(reads && (target || two_planes), D3D12_FORMAT_SUPPORT1_MULTISAMPLE_LOAD);
        add(target && real, D3D12_FORMAT_SUPPORT1_BLENDABLE | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RESOLVE);
        let shown = target && matches!(format, Rgba16Float | Rgb10a2Unorm | Rgba8Unorm | Rgba8Srgb | Bgra8Unorm | Bgra8Srgb);
        add(shown, D3D12_FORMAT_SUPPORT1_DISPLAY);
        add(shown && format != Rgba16Float, D3D12_FORMAT_SUPPORT1_BACK_BUFFER_CAST);
        if uses & usage::STORAGE != 0 {
            add(true, D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW);
            two |= D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE;
            two |= match format {
                R32Float => D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_EXCHANGE,
                R32Uint | R32Sint => {
                    D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_ADD
                        | D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_BITWISE_OPS
                        | D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_COMPARE_STORE_OR_COMPARE_EXCHANGE
                        | D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_EXCHANGE
                        | D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_SIGNED_MIN_OR_MAX
                        | D3D12_FORMAT_SUPPORT2_UAV_ATOMIC_UNSIGNED_MIN_OR_MAX
                }
                _ => 0,
            };
        }
        if target && numbers(format) == Numbers::Unsigned {
            two |= D3D12_FORMAT_SUPPORT2_OUTPUT_MERGER_LOGIC_OP;
        }
        [one, two]
    }
}

#[cfg(test)]
mod tests;
