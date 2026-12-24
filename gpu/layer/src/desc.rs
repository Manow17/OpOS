//! The rules for what is made from a description: textures, views and
//! samplers. (Pipelines: `pipeline.rs`; commands: `check.rs`.)

use crate::base::Core;
use crate::format::{Facts, facts, mip_size, plane_of, sees};
use opos_gputypes::{Dimension, Error, Format, SamplerDesc, Texture, TextureDesc, ViewDesc, usage};

type Checked = Result<(), Error>;

/// `Invalid(why)` unless `ok`.
pub fn need(ok: bool, why: &'static str) -> Checked {
    if ok { Ok(()) } else { Err(Error::Invalid(why)) }
}

pub fn known(format: Format) -> Result<Facts, Error> {
    facts(format).ok_or(Error::Invalid("no format"))
}

pub fn samples(count: u32) -> Checked {
    need(matches!(count, 1 | 2 | 4 | 8), "1, 2, 4 or 8 samples")
}

pub fn texture(core: &Core, d: &TextureDesc) -> Checked {
    const ALL: u32 = usage::SAMPLED | usage::STORAGE | usage::TARGET | usage::DEPTH | usage::SCREEN;
    let f = known(d.format)?;
    let most = core.back.info().max_texture;
    need(d.usage & !ALL == 0, "a usage the layer does not know")?;
    need(d.width >= 1 && d.height >= 1 && d.depth >= 1 && d.layers >= 1 && d.mips >= 1, "a texture of nothing")?;
    need(d.width <= most && d.height <= most && d.depth <= 2048 && d.layers <= 2048, "a texture larger than the adapter takes")?;
    samples(d.samples)?;
    match d.dimension {
        Dimension::D1 => need(d.height == 1 && d.depth == 1, "a line has one row")?,
        Dimension::D2 => need(d.depth == 1, "only a volume has depth")?,
        Dimension::D3 => need(d.layers == 1, "a volume has one layer")?,
        Dimension::Cube => need(d.depth == 1 && d.width == d.height && d.layers.is_multiple_of(6), "a cube has six square sides")?,
    }
    let longest = d.width.max(d.height).max(d.depth);
    need(d.mips <= longest.ilog2() + 1, "more mips than halvings")?;
    if d.samples > 1 {
        need(d.dimension == Dimension::D2 && d.mips == 1, "only flat textures of one mip have samples")?;
        need(d.usage & (usage::TARGET | usage::DEPTH) != 0 && d.usage & (usage::STORAGE | usage::SCREEN) == 0, "a texture with samples is a target")?;
    }
    if f.block > 1 {
        need(d.dimension != Dimension::D1, "blocks in a line")?;
        need(d.width.is_multiple_of(f.block) && d.height.is_multiple_of(f.block), "blocks need whole blocks")?;
        need(d.usage & !usage::SAMPLED == 0, "blocks can only be sampled")?;
    }
    if d.usage & usage::DEPTH != 0 {
        need(f.depth, "depth in a format of colour")?;
        need(d.usage & (usage::STORAGE | usage::TARGET | usage::SCREEN) == 0, "depth is no target of colour")?;
        need(d.dimension != Dimension::D3, "depth in a volume")?;
    }
    if d.usage & usage::SCREEN != 0 {
        need(d.dimension == Dimension::D2 && d.layers == 1 && d.mips == 1, "the screen takes one flat picture")?;
    }
    if d.usage & !core.back.format(d.format) & (ALL & !usage::SCREEN) != 0 {
        return Err(Error::Unsupported);
    }
    Ok(())
}

/// Whether a texture is one of this device.
pub fn own(core: &Core, t: &Texture) -> Checked {
    need(core.owns(&t.memory), "a texture of another device")?;
    need(t.layout.size <= t.memory.size && t.offset <= t.memory.size - t.layout.size, "a texture outside its memory")
}

pub fn view(core: &Core, d: &ViewDesc) -> Checked {
    let can = |format, write: bool| {
        let bit = if write { usage::STORAGE } else { usage::SAMPLED };
        if core.back.format(format) & bit != 0 { Ok(()) } else { Err(Error::Unsupported) }
    };
    match d {
        ViewDesc::Null(_) => Ok(()),
        ViewDesc::Buffer { buffer, stride, format, write, counter } => {
            core.buffer(buffer)?;
            if *write {
                core.writable(&buffer.memory)?;
            }
            if let Some(counter) = counter {
                core.buffer(counter)?;
                core.writable(&counter.memory)?;
                need(*write && *stride != 0, "only a structured view one writes counts")?;
                need(counter.offset.is_multiple_of(4) && counter.size >= 4, "a counter is a word")?;
            }
            if *stride != 0 {
                need(*format == Format::Unknown, "a structured view has no format")?;
                need(stride.is_multiple_of(4) && *stride <= 2048, "a stride of whole words up to 2048 bytes")?;
                need(buffer.offset.is_multiple_of(4) && buffer.size.is_multiple_of(u64::from(*stride)), "a view of whole structures")
            } else if *format == Format::Unknown {
                need(buffer.offset.is_multiple_of(4) && buffer.size.is_multiple_of(4), "a raw view of whole words")
            } else {
                let f = known(*format)?;
                need(f.block == 1 && !f.depth, "a buffer in a format only textures have")?;
                need(buffer.offset.is_multiple_of(f.align(0).into()) && buffer.size.is_multiple_of(f.bytes.into()), "a view of whole elements")?;
                can(*format, *write)
            }
        }
        ViewDesc::Texture { texture: t, format, dimension, mip, mips, layer, layers, plane, swizzle, write } => {
            own(core, t)?;
            let f = known(*format)?;
            need(!f.depth, "depth is read as R32Float, R32FloatX8, R24UnormX8 or R16Unorm")?;
            need(sees(t.desc.format, *format, *write), "a view in a format of another family")?;
            need(*plane == plane_of(*format), "stencil is plane 1, read as X24G8Uint or X32G8Uint")?;
            need(*plane == 0 || known(t.desc.format)?.stencil, "a view of stencil its texture has not")?;
            need(t.desc.usage & if *write { usage::STORAGE } else { usage::SAMPLED } != 0, "a view its texture was not made for")?;
            need(*mips >= 1 && mip.checked_add(*mips).is_some_and(|end| end <= t.desc.mips), "mips the texture lacks")?;
            let all = if t.desc.dimension == Dimension::D3 { mip_size(t.desc.depth, *mip) } else { t.desc.layers };
            need(*layers >= 1 && layer.checked_add(*layers).is_some_and(|end| end <= all), "layers the texture lacks")?;
            match (t.desc.dimension, dimension) {
                (Dimension::D1, Dimension::D1) | (Dimension::D2 | Dimension::Cube, Dimension::D2) => {}
                (Dimension::D3, Dimension::D3) => need(*write || *layer == 0 && *layers == all, "a volume is sampled as a whole")?,
                (Dimension::D2 | Dimension::Cube, Dimension::Cube) => {
                    need(!*write && t.desc.width == t.desc.height && layers.is_multiple_of(6) && t.desc.samples == 1, "a cube has six square sides")?
                }
                _ => return Err(Error::Invalid("a view of another dimension")),
            }
            need(swizzle.iter().all(|&s| s <= 5), "a swizzle is a channel, zero or one")?;
            if *write {
                core.writable(&t.memory)?;
                need(*mips == 1 && *swizzle == [0, 1, 2, 3], "one writes one mip, as it is")?;
            }
            can(*format, *write)
        }
    }
}

pub fn sampler(d: &SamplerDesc) -> Checked {
    need((1..=16).contains(&d.anisotropy), "anisotropy of 1 to 16")?;
    need(d.bias.is_finite() && (-16.0..16.0).contains(&d.bias), "a bias of -16 to 16")?;
    need(d.min_lod <= d.max_lod, "levels of detail from the least to the most") // false for NaN
}
