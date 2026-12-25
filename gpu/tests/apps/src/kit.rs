//! What the scenes share in making resources.

use alloc::vec::Vec;
use opos_gpu::{Buffer, Command, Compare, Depth, Device, Dimension, Error, Filter, Format, GraphicsDesc, Raster, SamplerDesc, StencilFace, StencilOp, Target, Texture, TextureDesc, Topology, Use, Wrap};
use opos_gpu::{Cull, List};

/// What a chain's pictures are made of.
pub const SCREEN: Format = Format::Bgra8Unorm;
pub const DEPTH: Format = Format::D32Float;

pub fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|f| f.to_bits()).collect()
}

/// A buffer that holds `words`.
pub fn buffer(device: &Device, words: &[u32]) -> Result<Buffer, Error> {
    let b = device.buffer(4 * words.len() as u64)?;
    // SAFETY: as many bytes of new memory, which nobody else has.
    unsafe { core::ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), b.memory.cpu.add(b.offset as usize), 4 * words.len()) };
    Ok(b)
}

pub fn address(b: &Buffer) -> u64 {
    b.memory.address + b.offset
}

pub fn flat(format: Format, width: u32, height: u32, usage: u32) -> TextureDesc {
    TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage }
}

/// Repeats, and smooth between texels and mips.
pub const SMOOTH: SamplerDesc = SamplerDesc {
    min: Filter::Linear,
    mag: Filter::Linear,
    mip: Filter::Linear,
    anisotropy: 1,
    wrap: [Wrap::Repeat; 3],
    bias: 0.0,
    min_lod: 0.0,
    max_lod: 1000.0,
    compare: None,
    border: [0.0; 4],
};

pub fn depth_test(test: Option<Compare>) -> Depth {
    let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
    Depth { test, write: test.is_some(), stencil: false, read_mask: 255, write_mask: 255, front: keep, back: keep }
}

/// Triangles of both sides into a picture for the screen, without depth.
pub fn plain(vertex: alloc::sync::Arc<opos_shader::Shader>, pixel: alloc::sync::Arc<opos_shader::Shader>) -> GraphicsDesc {
    GraphicsDesc {
        vertex,
        middle: None,
        pixel: Some(pixel),
        elements: Vec::new(),
        topology: Topology::Triangles,
        strip_cut: false,
        raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
        depth: depth_test(None),
        depth_format: Format::Unknown,
        targets: alloc::vec![Target { format: SCREEN, blend: None, logic: None, mask: 15 }],
        alpha_to_coverage: false,
        samples: 1,
        sample_mask: !0,
    }
}

pub fn becomes(list: &mut List, texture: &Texture, before: Use, after: Use) {
    list.push(Command::Barrier { buffer: None, texture: Some(texture.clone()), before, after });
}

pub fn turns(list: &mut List, buffer: &Buffer, before: Use, after: Use) {
    list.push(Command::Barrier { buffer: Some(buffer.clone()), texture: None, before, after });
}

/// The depth beside a picture, made anew when that has another size.
#[derive(Default)]
pub struct DepthFor(Option<Texture>);

impl DepthFor {
    pub fn of(&mut self, device: &Device, target: &Texture) -> Result<Texture, Error> {
        let size = (target.desc.width, target.desc.height);
        if let Some(t) = self.0.as_ref().filter(|t| (t.desc.width, t.desc.height) == size) {
            return Ok(t.clone());
        }
        let t = device.texture(&flat(DEPTH, size.0, size.1, opos_gpu::usage::DEPTH))?;
        self.0 = Some(t.clone());
        Ok(t)
    }
}
