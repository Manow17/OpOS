//! Surfaces as the software GPU samples them: laid out in rows, with views of
//! its own.

use crate::lock::Lock;
use crate::memory::{MOST, Memory};
use crate::state::surface::{Kind, Surface, extent};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::{Dimension, Error, Format, Texture, TextureDesc, VIEW_BYTES, ViewDesc, usage};
use opos_texture::{blocks, layout, pack_view};

/// A copy of what a sampler reaches of a surface.
pub struct Copy {
    /// What the view's address leads to.
    _texels: Vec<u64>,
    pub view: [u8; VIEW_BYTES],
}

/// The copies made since the last [`forget`](Textures::forget).
pub struct Textures {
    known: Lock<Vec<(Surface, Arc<Copy>)>>,
}

impl Textures {
    pub fn new() -> Textures {
        Textures { known: Lock::new(Vec::new()) }
    }

    /// Memory may have changed: read it anew.
    pub fn forget(&self) {
        self.known.with(Vec::clear);
    }

    pub fn get(&self, surface: &Surface, memory: &Memory) -> Result<Arc<Copy>, Error> {
        self.known.with(|known| {
            if let Some((_, copy)) = known.iter().find(|(of, _)| of == surface) {
                return Ok(copy.clone());
            }
            let copy = Arc::new(copy(surface, memory)?);
            known.push((*surface, copy.clone()));
            Ok(copy)
        })
    }
}

fn copy(s: &Surface, memory: &Memory) -> Result<Copy, Error> {
    let dimension = match s.kind {
        Kind::D1 => Dimension::D1,
        Kind::D2 => Dimension::D2,
        Kind::D3 => Dimension::D3,
        Kind::Cube => Dimension::Cube,
        Kind::Buffer | Kind::Null => return Err(Error::Invalid("a sampler does not filter buffers")),
    };
    if s.format == Format::Unknown {
        return Err(Error::Invalid("a sampler reads bytes without a format"));
    }
    let deep = s.kind == Kind::D3;
    if deep && s.first_layer != 0 {
        return Err(Error::Unsupported);
    }
    let desc = TextureDesc {
        dimension,
        format: s.format,
        width: s.size[0],
        height: if s.kind == Kind::D1 { 1 } else { s.size[1] },
        depth: s.size[2],
        layers: s.layers,
        mips: s.first_mip + s.mip + 1,
        samples: s.samples,
        usage: usage::SAMPLED,
    };
    let place = layout(&desc)?;
    if place.size > MOST {
        return Err(Error::Unsupported);
    }
    let mut texels = vec![0u64; (place.size / 8) as usize];
    let address = texels.as_mut_ptr() as u64;
    let bytes = {
        let start = texels.as_mut_ptr().cast::<u8>();
        // SAFETY: the same memory in bytes, while nobody else uses it.
        unsafe { core::slice::from_raw_parts_mut(start, texels.len() * 8) }
    };
    let (size, side) = (s.bytes(), blocks(s.format));
    for layer in 0..desc.layers {
        for mip in s.first_mip..desc.mips {
            let to = place.mips[mip as usize];
            let [width, height, depth] = [desc.width, desc.height, desc.depth].map(|side| extent(side, mip));
            let [width, height] = [width.div_ceil(side), height.div_ceil(side)];
            for z in 0..depth {
                let slice = if deep { z } else { s.first_layer + layer };
                for y in 0..height {
                    let row = u64::from(layer) * place.layer + to.offset + u64::from(z) * to.slice + u64::from(y) * u64::from(to.row);
                    let mut x = 0;
                    while x < width {
                        // As many texels as lie side by side.
                        let left = if s.kind == Kind::D1 || s.samples > 1 { 1 } else { s.run((x + s.corner[0]) * size) / size };
                        let count = left.clamp(1, width - x);
                        for sample in 0..s.samples {
                            let at = (row + u64::from((x * s.samples + sample) * size)) as usize;
                            memory.read(s.address([x, y], slice, mip, sample), &mut bytes[at..at + (count * size) as usize]);
                        }
                        x += count;
                    }
                }
            }
        }
    }
    let size = place.size;
    let owner = opos_gputypes::Memory { handle: 0, size, cpu: address as *mut u8, address, owner: None };
    let view = pack_view(&ViewDesc::Texture {
        texture: Texture { memory: Arc::new(owner), offset: 0, desc, layout: Arc::new(place) },
        format: s.format,
        dimension,
        mip: s.first_mip,
        mips: s.mip + 1,
        layer: 0,
        layers: if deep { extent(desc.depth, s.first_mip) } else { s.layers },
        plane: 0,
        swizzle: s.swizzle,
        write: false,
    })?;
    Ok(Copy { _texels: texels, view })
}
