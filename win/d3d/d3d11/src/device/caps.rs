//! What a device says it can do, at each feature level.
//!
//! The numbers are WARP's (`win/tests/d3d/d3d11/objects/{caps,levels}.cpp`),
//! but for what we lack: tiles, least and most of texels, conservative
//! rasterization, ordered views, and sharing with other processes.

use super::Device;
use crate::functions::{BEST, KNOWN};
use opos_com::{E_FAIL, E_INVALIDARG, S_OK};
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_common::shape;

/// The largest textures.
pub(crate) struct Limits {
    /// Of one, two and three dimensions, and a cube's.
    pub line: u32,
    pub side: u32,
    pub volume: u32,
    pub cube: u32,
    pub layers: u32,
}

/// More samples than this are no question at all.
const MOST_SAMPLES: u32 = 32;

/// Formats that the lowest levels know: their D3D11_FORMAT_SUPPORT at 9_1, 9_2
/// and 9_3.
const LOW: &[(u32, [u32; 3])] = &[
    (2, [0x2, 0x264122, 0x2671e2]),
    (6, [0x2, 0x2, 0x2]),
    (10, [0, 0x2671e0, 0x26f3e2]),
    (11, [0, 0x2673e0, 0x2673e0]),
    (13, [0x2, 0x2, 0x2]),
    (14, [0x2, 0x2, 0x2]),
    (16, [0x2, 0x2, 0x2641e2]),
    (28, [0x12ef3e2, 0x12ef3e2, 0x12ef3e2]),
    (29, [0x12ef3e0, 0x12ef3e0, 0x12ef3e0]),
    (30, [0x2, 0x2, 0x2]),
    (31, [0x213a0, 0x213a0, 0x213a0]),
    (34, [0, 0x2671e0, 0x2671e2]),
    (35, [0, 0x2673e0, 0x2673e0]),
    (37, [0x21122, 0x213e2, 0x213e2]),
    (38, [0x2, 0x2, 0x2]),
    (41, [0x2, 0x2671e2, 0x2671e2]),
    (42, [0, 0x4, 0x4]),
    (45, [0x210020, 0x210020, 0x210020]),
    (49, [0x2c320, 0x2c320, 0x2c320]),
    (51, [0x21320, 0x21320, 0x21320]),
    (55, [0x210020, 0x210020, 0x210020]),
    (56, [0, 0x213e0, 0x213e0]),
    (57, [0x4, 0x4, 0x4]),
    (61, [0x2d3e0, 0x2d3e0, 0x2d3e0]),
    (65, [0x2c320, 0x2c3e0, 0x2c3e0]),
    (71, [0x213a0, 0x213a0, 0x213a0]),
    (72, [0x213a0, 0x213a0, 0x213a0]),
    (74, [0x213a0, 0x213a0, 0x213a0]),
    (75, [0x213a0, 0x213a0, 0x213a0]),
    (77, [0x213a0, 0x213a0, 0x213a0]),
    (78, [0x213a0, 0x213a0, 0x213a0]),
    (85, [0x26f3a0, 0x26f3a0, 0x26f3a0]),
    (86, [0x213a0, 0x213a0, 0x213a0]),
    (87, [0x12ef3e0, 0x12ef3e0, 0x12ef3e0]),
    (88, [0x26f3e0, 0x26f3e0, 0x26f3e0]),
    (91, [0x12ef3e0, 0x12ef3e0, 0x12ef3e0]),
    (93, [0x26f3e0, 0x26f3e0, 0x26f3e0]),
    (115, [0x213a0, 0x213a0, 0x213a0]),
];

impl Device {
    /// The level of a context state that a program asks for: the first there
    /// is, whatever the device's own is. Direct3D 10's end at 10_1.
    pub(super) fn state_level(&self, flags: u32, levels: &[u32], ten: bool) -> Result<u32, i32> {
        // Every other flag that is taken does nothing.
        const TAKEN: u32 = 0xC000_0003;
        const ALONE: u32 = D3D11_1_CREATE_DEVICE_CONTEXT_STATE_SINGLETHREADED;
        let best = if ten { D3D_FEATURE_LEVEL_10_1 } else { BEST };
        if flags & !TAKEN != 0 || (flags & ALONE != 0) != (self.flags & D3D11_CREATE_DEVICE_SINGLETHREADED != 0) {
            return Err(E_INVALIDARG);
        }
        // What stands behind the one that is taken is not looked at.
        levels.iter().copied().find(|level| !KNOWN.contains(level) || *level <= best).filter(|level| KNOWN.contains(level)).ok_or(E_INVALIDARG)
    }

    pub(crate) fn limits(&self) -> Limits {
        match self.level {
            D3D_FEATURE_LEVEL_11_0.. => Limits { line: 16384, side: 16384, volume: 2048, cube: 16384, layers: 2048 },
            D3D_FEATURE_LEVEL_10_0.. => Limits { line: 8192, side: 16384, volume: 2048, cube: 8192, layers: 512 },
            D3D_FEATURE_LEVEL_9_3.. => Limits { line: 0, side: 4096, volume: 256, cube: 4096, layers: 1 },
            _ => Limits { line: 0, side: 4096, volume: 256, cube: 512, layers: 1 },
        }
    }

    /// The highest shader model.
    pub(crate) fn model(&self) -> [u8; 2] {
        match self.level {
            D3D_FEATURE_LEVEL_11_0.. => [5, 0],
            D3D_FEATURE_LEVEL_10_1.. => [4, 1],
            _ => [4, 0],
        }
    }

    /// D3D11_FORMAT_SUPPORT and _SUPPORT2. The first is 0 for a format there
    /// is none of.
    pub(crate) fn format(&self, number: DXGI_FORMAT) -> [u32; 2] {
        let [mut one, mut two] = self.gpu.formats().support11(number);
        // What swap chains of the flip kind take.
        if matches!(number, DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM) {
            two |= D3D11_FORMAT_SUPPORT2_DISPLAYABLE;
        }
        // Buffers of RGB9E5 are 11_1's.
        if number == DXGI_FORMAT_R9G9B9E5_SHAREDEXP && self.level < D3D_FEATURE_LEVEL_11_1 {
            one &= !D3D11_FORMAT_SUPPORT_BUFFER;
        }
        let family = shape(number).map(|s| s.family).unwrap_or(0);
        match self.level {
            D3D_FEATURE_LEVEL_11_0.. => return [one, two],
            D3D_FEATURE_LEVEL_10_0.. if matches!(family, DXGI_FORMAT_BC6H_TYPELESS | DXGI_FORMAT_BC7_TYPELESS) => return [0; 2],
            D3D_FEATURE_LEVEL_10_0.. => {}
            level => {
                let at = [D3D_FEATURE_LEVEL_9_1, D3D_FEATURE_LEVEL_9_2, D3D_FEATURE_LEVEL_9_3].iter().position(|&l| l == level).unwrap_or(0);
                let one = LOW.iter().find(|(f, _)| *f == number).map_or(0, |(_, bits)| bits[at]);
                return [one, two & D3D11_FORMAT_SUPPORT2_DISPLAYABLE];
            }
        }
        one &= !(D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW | D3D11_FORMAT_SUPPORT_SHADER_GATHER_COMPARISON);
        let ten_one = self.level >= D3D_FEATURE_LEVEL_10_1;
        // 10_1 gathers from formats with one channel.
        if !ten_one || !matches!(family, DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R8_TYPELESS) {
            one &= !D3D11_FORMAT_SUPPORT_SHADER_GATHER;
        }
        if !ten_one {
            if matches!(number, DXGI_FORMAT_R16G16B16A16_SNORM | DXGI_FORMAT_R8G8B8A8_SNORM | DXGI_FORMAT_R16G16_SNORM | DXGI_FORMAT_R8G8_SNORM | DXGI_FORMAT_R16_SNORM | DXGI_FORMAT_R8_SNORM) {
                one &= !D3D11_FORMAT_SUPPORT_BLENDABLE;
            }
            // Depth with many samples cannot be read.
            if matches!(family, DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_R24G8_TYPELESS) {
                one &= !D3D11_FORMAT_SUPPORT_MULTISAMPLE_LOAD;
            }
        }
        [one, two & (D3D11_FORMAT_SUPPORT2_DISPLAYABLE | D3D11_FORMAT_SUPPORT2_OUTPUT_MERGER_LOGIC_OP)]
    }

    /// CheckMultisampleQualityLevels: the levels of so many samples. Err: of a
    /// format there is none of.
    pub(super) fn qualities(&self, format: DXGI_FORMAT, count: u32) -> Result<(i32, u32), i32> {
        let known = format == DXGI_FORMAT_UNKNOWN || self.gpu.formats().samples(format, 1);
        let new = matches!(shape(format).map(|s| s.family), Some(DXGI_FORMAT_BC6H_TYPELESS | DXGI_FORMAT_BC7_TYPELESS));
        if !known || new && self.level < D3D_FEATURE_LEVEL_11_0 {
            return Err(E_INVALIDARG);
        }
        if !(1..=MOST_SAMPLES).contains(&count) {
            return Ok((E_FAIL, 0));
        }
        Ok((S_OK, (count == 1 || self.gpu.formats().samples(format, count)).into()))
    }

    /// CheckFeatureSupport: `out` is as large as the program says.
    pub(super) fn feature(&self, feature: D3D11_FEATURE, out: &mut [u8]) -> i32 {
        let eleven = u32::from(self.level >= D3D_FEATURE_LEVEL_11_0);
        let top = u32::from(self.level >= D3D_FEATURE_LEVEL_11_1);
        let ten = u32::from(self.level >= D3D_FEATURE_LEVEL_10_0);
        let size = out.len();
        let mut put = |words: &[u32]| {
            if out.len() != size_of_val(words) {
                return E_INVALIDARG;
            }
            out.as_chunks_mut::<4>().0.iter_mut().zip(words).for_each(|(to, word)| *to = word.to_le_bytes());
            S_OK
        };
        match feature {
            // Objects are made on every thread; command lists are the runtime's own.
            D3D11_FEATURE_THREADING => put(&[1, 0]),
            D3D11_FEATURE_DOUBLES => put(&[eleven]),
            D3D11_FEATURE_FORMAT_SUPPORT | D3D11_FEATURE_FORMAT_SUPPORT2 => {
                let Ok(asked) = <[u8; 8]>::try_from(&*out) else { return E_INVALIDARG };
                let format = u32::from_le_bytes([asked[0], asked[1], asked[2], asked[3]]);
                let bits = self.format(format)[(feature == D3D11_FEATURE_FORMAT_SUPPORT2) as usize];
                out[4..].copy_from_slice(&bits.to_le_bytes());
                if bits == 0 { E_FAIL } else { S_OK }
            }
            D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS => put(&[ten]),
            // Logic; storage without targets; discards; copies and constants with
            // offsets and overlaps; NO_OVERWRITE of constants and views; targets
            // of many samples with one forced; SAD4, more of doubles; sharing.
            D3D11_FEATURE_D3D11_OPTIONS => put(&[1, eleven, 1, 1, 1, 1, 1, 1, 1, ten, 1, eleven, eleven, 0]),
            D3D11_FEATURE_ARCHITECTURE_INFO => put(&[0]),
            D3D11_FEATURE_D3D9_OPTIONS => put(&[1]),
            D3D11_FEATURE_SHADER_MIN_PRECISION_SUPPORT => put(&[3, 3]),
            D3D11_FEATURE_D3D9_SHADOW_SUPPORT => put(&[1]),
            // Tiles, least and most; clears of depth views as others; Map of buffers for the GPU.
            D3D11_FEATURE_D3D11_OPTIONS1 => put(&[0, 0, 1, eleven]),
            D3D11_FEATURE_D3D9_SIMPLE_INSTANCING_SUPPORT => put(&[1]),
            D3D11_FEATURE_MARKER_SUPPORT => put(&[1]),
            D3D11_FEATURE_D3D9_OPTIONS1 => put(&[1, 1, 1, 1]),
            // Stencil from shaders, loads of all typed views, ordered views,
            // conservative, tiles, Map of textures for the GPU, one swizzle, one memory.
            D3D11_FEATURE_D3D11_OPTIONS2 => {
                let words = [top, eleven, 0, 0, 0, 1, 1, 1, 0];
                // The older structure has a word less.
                put(if words.len() * 4 == size { &words } else { &words[..8] })
            }
            D3D11_FEATURE_D3D11_OPTIONS3 => put(&[1]),
            D3D11_FEATURE_GPU_VIRTUAL_ADDRESS_SUPPORT => put(&[32, 47]),
            D3D11_FEATURE_D3D11_OPTIONS4 => put(&[0]),
            D3D11_FEATURE_SHADER_CACHE => put(&[0]),
            // Shared with others: nothing.
            D3D11_FEATURE_D3D11_OPTIONS5 => put(&[D3D11_SHARED_RESOURCE_TIER_0]),
            D3D11_FEATURE_DISPLAYABLE => put(&[0, D3D11_SHARED_RESOURCE_TIER_0]),
            _ => E_INVALIDARG,
        }
    }
}
