//! `ClearUnorderedAccessView`, and `ClearView` of storage.

use super::shaders::{Combine, ROW, SIDE, What, number, word};
use super::{Blit, extent, need};
use alloc::vec::Vec;
use opos_gpu::List;
use opos_gputypes::*;

impl Blit {
    /// Writes `value` to all that `view` (one for writing) shows, or to `areas`
    /// of each layer; what of them lies outside is left out, and a buffer's go
    /// from left to right only. As WARP does it: `Bits` are cut to the low bits
    /// of each channel, a buffer of words gets the first of them, and `Float` is
    /// 0 where a view has whole numbers or none.
    ///
    /// The caller has the resource in use as storage, before and after.
    pub fn clear(&mut self, list: &mut List, view: &ViewDesc, value: ClearValue, areas: &[[i32; 4]]) -> Result<(), Error> {
        let (view, values) = cast(view, value)?;
        let (what, size) = match &view {
            ViewDesc::Null(_) => return Ok(()),
            ViewDesc::Buffer { buffer, format: Format::Unknown, .. } => (What::ClearWords, [buffer.size / 4, 1, 1]),
            ViewDesc::Buffer { buffer, format, .. } => (What::ClearBuffer, [buffer.size / u64::from(bytes(*format)?), 1, 1]),
            ViewDesc::Texture { texture, mip, layers, .. } => {
                let [width, height, _] = extent(texture, *mip);
                (What::ClearTexture, [width.into(), height.into(), (*layers).into()])
            }
        };
        let [width, height, layers] = size.map(|side| u32::try_from(side).unwrap_or(u32::MAX));
        if width == 0 {
            return Ok(());
        }
        let place = self.place(&view)?;
        let gpu = self.gpu.clone();
        let pipeline = gpu.pipelines.compute(&gpu.device, &gpu.tools.shader(what)?)?;
        // As pixels count; a buffer may be longer.
        let whole = [[0, 0, width, height]];
        let parts: Vec<[u32; 4]> = areas.iter().map(|a| cut(a, width, if what == What::ClearTexture { Some(height) } else { None })).collect();
        list.push(Command::Pipeline(pipeline));
        list.push(Command::Heaps { views: place.heap, samplers: 0 });
        for [x0, y0, x1, y1] in if areas.is_empty() { &whole[..] } else { &parts }.iter().copied().filter(|a| a[0] < a[2] && a[1] < a[3]) {
            let mut words = [0; word::VALUE + 4];
            words[word::VIEW] = place.slot;
            words[word::FIRST..word::FIRST + 2].copy_from_slice(&[x0, y0]);
            words[word::AREA..word::AREA + 2].copy_from_slice(&[x1 - x0, y1 - y0]);
            words[word::VALUE..].copy_from_slice(&values);
            list.root(true, 0, &words);
            let groups = if what == What::ClearTexture {
                [(x1 - x0).div_ceil(SIDE), (y1 - y0).div_ceil(SIDE), layers]
            } else {
                let groups = (x1 - x0).div_ceil(SIDE * SIDE);
                [groups.min(ROW), groups.div_ceil(ROW), 1]
            };
            list.push(Command::Dispatch { groups });
        }
        Ok(())
    }
}

/// An area as far as it lies inside; no `height`: a buffer.
fn cut(a: &[i32; 4], width: u32, height: Option<u32>) -> [u32; 4] {
    let side = |v: i32, most: u32| (v.max(0) as u32).min(most);
    [side(a[0], width), height.map_or(0, |h| side(a[1], h)), side(a[2], width), height.map_or(1, |h| side(a[3], h))]
}

fn bytes(format: Format) -> Result<u32, Error> {
    crate::shape(format as u32).filter(|s| s.block == 1).map(|s| s.bytes).ok_or(Error::Invalid("a buffer in a format only textures have"))
}

/// The view and the words that write `value`.
fn cast(view: &ViewDesc, value: ClearValue) -> Result<(ViewDesc, [u32; 4]), Error> {
    use Format::*;
    let mut view = view.clone();
    let format = match &mut view {
        ViewDesc::Null(_) => return Ok((view, [0; 4])),
        ViewDesc::Buffer { stride, format, write, counter, .. } => {
            need(*write, "a clear through a view that only reads")?;
            // Structures are words too.
            (*stride, *counter) = (0, None);
            format
        }
        ViewDesc::Texture { write, format, .. } => {
            need(*write, "a clear through a view that only reads")?;
            format
        }
    };
    let bits = match value {
        ClearValue::Float(v) if *format != Unknown && number(*format) == Combine::Float => return Ok((view, v.map(f32::to_bits))),
        ClearValue::Float(_) => [0; 4],
        ClearValue::Bits(bits) => bits,
    };
    let cut = |widths: [u32; 4]| core::array::from_fn(|i| if widths[i] == 32 { bits[i] } else { bits[i] & ((1 << widths[i]) - 1) });
    let (same, widths) = match *format {
        Unknown => return Ok((view, [bits[0]; 4])),
        Rgba32Float | Rgba32Uint | Rgba32Sint => (Rgba32Uint, [32; 4]),
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint => (Rgba16Uint, [16; 4]),
        Rg32Float | Rg32Uint | Rg32Sint => (Rg32Uint, [32; 4]),
        Rgb10a2Unorm | Rgb10a2Uint => (Rgb10a2Uint, [10, 10, 10, 2]),
        Rgba8Unorm | Rgba8Srgb | Rgba8Uint | Rgba8Snorm | Rgba8Sint => (Rgba8Uint, [8; 4]),
        Rg16Float | Rg16Unorm | Rg16Uint | Rg16Snorm | Rg16Sint => (Rg16Uint, [16; 4]),
        R32Float | R32Uint | R32Sint => (R32Uint, [32; 4]),
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint => (Rg8Uint, [8; 4]),
        R16Float | R16Unorm | R16Uint | R16Snorm | R16Sint => (R16Uint, [16; 4]),
        R8Unorm | R8Uint | R8Snorm | R8Sint => (R8Uint, [8; 4]),
        R11g11b10Float => {
            let [r, g, b, _] = cut([11, 11, 10, 0]);
            *format = R32Uint;
            return Ok((view, [r | g << 11 | b << 22, 0, 0, 0]));
        }
        // They have no twin of whole numbers: the share of the largest one is
        // rounded back to the very bits.
        shares => {
            let widths = match shares {
                B5g6r5Unorm => [5, 6, 5, 1],
                B5g5r5a1Unorm => [5, 5, 5, 1],
                Bgra4Unorm => [4; 4],
                Bgra8Unorm | Bgrx8Unorm | A8Unorm => [8; 4],
                _ => return Err(Error::Unsupported),
            };
            let bits: [u32; 4] = cut(widths);
            return Ok((view, core::array::from_fn(|i| (bits[i] as f32 / ((1_u32 << widths[i]) - 1) as f32).to_bits())));
        }
    };
    *format = same;
    Ok((view, cut(widths)))
}

