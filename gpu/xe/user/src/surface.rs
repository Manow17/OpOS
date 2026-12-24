//! What view and sampler heaps hold: RENDER_SURFACE_STATE and SAMPLER_STATE
//! (volume 2d).

use crate::format::{self, RAW};
use crate::forms::{render_surface_state as rss, sampler_state as ss};
use crate::layout::{Plane, Tile, qpitch, stencil_start};
use crate::words::state;
use opos_gputypes::{Buffer, Compare, Dimension, Error, Filter, Format, SAMPLER_BYTES, SamplerDesc, Texture, VIEW_BYTES, ViewDesc, Wrap, mocs};
use opos_xe_compiler::STATE_ELEMENT;

pub type Surface = [u32; VIEW_BYTES / 4];

/// "Surface Type".
const LINE: u32 = 0;
const FLAT: u32 = 1;
const VOLUME: u32 = 2;
const CUBE: u32 = 3;
const BUFFER: u32 = 4;
const NULL: u32 = 7;

/// The most elements of a typed buffer, and bytes of a raw one.
pub const MOST_ELEMENTS: u64 = 1 << 27;
const MOST_BYTES: u64 = 1 << 30;

/// Elements of one byte in the word shaders read their size from: its lowest
/// six bits have to be 0 (2d:815).
const ONE: u32 = 1 << 6;

/// A kind of memory as states name it: bit 0 is not part of the number.
pub fn kind(mocs: u8) -> u32 {
    u32::from(mocs) << 1
}

/// The code of an alignment of 4, 8 or 16.
fn aligned(to: u32) -> u32 {
    to.ilog2() - 1
}

pub fn null() -> Surface {
    state(|f| {
        // Of a null surface only the sizes count, and those only if it is a
        // target.
        f.set(rss::SURFACE_TYPE, NULL).set(rss::SURFACE_FORMAT, format::number(Format::Rgba8Unorm)).set(rss::TILE_MODE, 3u32);
        f.on(&[rss::ENABLE_UNORM_PATH_IN_COLOR_PIPE]).set(rss::SURFACE_HORIZONTAL_ALIGNMENT, 1u32).set(rss::SURFACE_VERTICAL_ALIGNMENT, 1u32);
        f.0[STATE_ELEMENT as usize] = ONE;
    })
}

/// `count` elements of `bytes` from `address` on.
fn elements(address: u64, number: u32, count: u64, bytes: u32) -> Surface {
    let last = count - 1;
    state(|f| {
        f.set(rss::SURFACE_TYPE, BUFFER).set(rss::SURFACE_FORMAT, number);
        f.set(rss::SURFACE_HORIZONTAL_ALIGNMENT, 1u32).set(rss::SURFACE_VERTICAL_ALIGNMENT, 1u32);
        f.on(&[rss::ENABLE_UNORM_PATH_IN_COLOR_PIPE]).set(rss::MEMORY_OBJECT_CONTROL_STATE, kind(mocs::CACHED));
        f.set(rss::WIDTH, last & 0x7f).set(rss::HEIGHT, last >> 7 & 0x3fff).set(rss::DEPTH, last >> 21).set(rss::SURFACE_PITCH, bytes - 1);
        f.set(rss::SURFACE_BASE_ADDRESS, address);
    })
}

/// Texels in a row in a format, for the back end's own shaders too.
pub fn typed(address: u64, size: u64, format: Format) -> Result<Surface, Error> {
    let bytes = format::bytes(format, 0);
    let count = size / u64::from(bytes);
    if !(1..=MOST_ELEMENTS).contains(&count) {
        return Err(Error::Unsupported);
    }
    let [r, g, b, a] = format::channels(format);
    let mut s = elements(address, format::number(format), count, bytes);
    let f = &mut crate::words::Fill(&mut s);
    f.set(rss::SHADER_CHANNEL_SELECT_RED, r).set(rss::SHADER_CHANNEL_SELECT_GREEN, g).set(rss::SHADER_CHANNEL_SELECT_BLUE, b).set(rss::SHADER_CHANNEL_SELECT_ALPHA, a);
    s[STATE_ELEMENT as usize] = ONE;
    Ok(s)
}

/// Words seen as nothing in particular, or structures of `stride` bytes.
///
/// The hardware has no place for what shaders ask of such a view, so they find
/// it in fields it does not look at here (the compiler's `texture.rs` reads
/// them): the bytes of an element and the counter's place in its page in word
/// 12, and the page in words 10 and 11. Those tell of the auxiliary surface
/// (2d:813), and "Auxiliary Surface Mode" 0 is "No Auxiliary surface is used"
/// (2d:807); word 12 is of its clear colour (2d:815).
fn raw(buffer: &Buffer, stride: u32, counter: Option<&Buffer>) -> Result<Surface, Error> {
    if buffer.size > MOST_BYTES {
        return Err(Error::Unsupported);
    }
    let mut s = elements(at(buffer), RAW, buffer.size, 1);
    s[STATE_ELEMENT as usize] = stride.max(1) * ONE;
    if let Some(counter) = counter {
        let address = at(counter);
        s[10] = address as u32 & !0xfff;
        s[11] = (address >> 32) as u32;
        s[STATE_ELEMENT as usize] |= (address as u32 & 0xfff) >> 2 << 18;
    }
    Ok(s)
}

fn at(buffer: &Buffer) -> u64 {
    buffer.memory.address + buffer.offset
}

/// Which parts of a texture a surface shows, and how.
pub struct Look {
    pub format: Format,
    pub dimension: Dimension,
    pub mip: u32,
    pub mips: u32,
    pub layer: u32,
    pub layers: u32,
    /// A render target: its mip is told in another way.
    pub target: bool,
    /// 0 to 3 a channel, 4 zero, 5 one.
    pub swizzle: [u8; 4],
}

/// A plane of a texture that begins at `base`.
pub fn plane(p: &Plane, base: u64, look: &Look) -> Surface {
    let depth = p.cells || matches!(p.align, [8 | 16, _]);
    let cube = look.dimension == Dimension::Cube;
    let kind_of = match look.dimension {
        Dimension::D1 => LINE,
        Dimension::D2 => FLAT,
        Dimension::D3 => VOLUME,
        Dimension::Cube => CUBE,
    };
    // Volumes tell how deep mip 0 is, cubes how many they are.
    let deep = match look.dimension {
        Dimension::D3 => p.size[2],
        Dimension::Cube => look.layers / 6,
        _ => look.layers,
    };
    let from = format::channels(look.format);
    let mut select = look.swizzle.map(|s| match s {
        4 => 0,
        5 => 1,
        s => from[usize::from(s)],
    });
    if look.target {
        select[3] = 7;
    }
    let number = format::number(look.format);
    // These would come into the sampler's first cache out of order.
    let ordered = matches!(look.format, Format::Bc2Unorm | Format::Bc2Srgb | Format::Bc3Unorm | Format::Bc3Srgb | Format::Bc5Unorm | Format::Bc5Snorm | Format::Bc7Unorm | Format::Bc7Srgb);
    state(|f| {
        f.set(rss::SURFACE_TYPE, kind_of).set(rss::SURFACE_FORMAT, number);
        // With one layer too: shaders always send which (piece 17). That costs
        // time and nothing else (14:3).
        f.set(rss::SURFACE_ARRAY, u32::from(look.dimension != Dimension::D3));
        // Stencil's too are told as Tile Y, with the bit that says what it is:
        // there is no number for W (2d:787). To be measured on the chip.
        f.set(rss::TILE_MODE, if p.tile == Tile::Linear { 0u32 } else { 3 });
        let align = if p.dimension == Dimension::D1 { [4, 4] } else { p.align };
        f.set(rss::SURFACE_HORIZONTAL_ALIGNMENT, aligned(align[0])).set(rss::SURFACE_VERTICAL_ALIGNMENT, aligned(align[1]));
        f.set(rss::SAMPLER_L2_OUT_OF_ORDER_MODE_DISABLE, u32::from(ordered));
        if cube {
            f.on(&[
                rss::CUBE_FACE_ENABLE_PLUS_X,
                rss::CUBE_FACE_ENABLE_MINUS_X,
                rss::CUBE_FACE_ENABLE_PLUS_Y,
                rss::CUBE_FACE_ENABLE_MINUS_Y,
                rss::CUBE_FACE_ENABLE_PLUS_Z,
                rss::CUBE_FACE_ENABLE_MINUS_Z,
            ]);
        }
        // A line's layers are so many texels apart.
        let apart = if p.dimension == Dimension::D1 { p.row / p.bytes } else { p.qpitch };
        f.set(rss::SURFACE_QPITCH, qpitch(apart)).on(&[rss::ENABLE_UNORM_PATH_IN_COLOR_PIPE]);
        f.set(rss::MEMORY_OBJECT_CONTROL_STATE, kind(if p.tile == Tile::Linear && look.target { mocs::UNCACHED } else { mocs::CACHED }));
        f.set(rss::WIDTH, p.size[0] - 1).set(rss::HEIGHT, p.size[1] - 1).set(rss::DEPTH, deep - 1);
        f.set(rss::DEPTH_STENCIL_RESOURCE, u32::from(depth));
        f.set(rss::SURFACE_PITCH, p.row - 1);
        f.set(rss::NUMBER_OF_MULTISAMPLES, p.samples.ilog2()).set(rss::MULTISAMPLED_SURFACE_STORAGE_FORMAT, u32::from(p.cells));
        f.set(rss::MINIMUM_ARRAY_ELEMENT, look.layer).set(rss::RENDER_TARGET_VIEW_EXTENT, look.layers.min(2048) - 1);
        if look.target {
            f.set(rss::MIP_COUNT_LOD, look.mip);
        } else {
            f.set(rss::SURFACE_MIN_LOD, look.mip).set(rss::MIP_COUNT_LOD, look.mips - 1);
        }
        let [r, g, b, a] = select;
        f.set(rss::SHADER_CHANNEL_SELECT_RED, r).set(rss::SHADER_CHANNEL_SELECT_GREEN, g).set(rss::SHADER_CHANNEL_SELECT_BLUE, b).set(rss::SHADER_CHANNEL_SELECT_ALPHA, a);
        f.set(rss::SURFACE_BASE_ADDRESS, base);
        f.0[STATE_ELEMENT as usize] = ONE;
    })
}

/// Where a plane of a texture begins.
pub fn start(t: &Texture, plane: u8) -> u64 {
    t.memory.address + t.offset + if plane == 1 { stencil_start(&t.desc) } else { 0 }
}

/// The state of a view.
pub fn view(desc: &ViewDesc) -> Result<Surface, Error> {
    let shown = |format, write| if write { format::written(format) } else { format };
    Ok(match desc {
        ViewDesc::Null(_) => null(),
        ViewDesc::Buffer { buffer, stride: 0, format, write, .. } if *format != Format::Unknown => typed(at(buffer), buffer.size, shown(*format, *write))?,
        ViewDesc::Buffer { buffer, stride, counter, .. } => raw(buffer, *stride, counter.as_ref())?,
        ViewDesc::Texture { texture: t, format, dimension, mip, mips, layer, layers, plane: which, swizzle, write } => {
            let look = Look { format: shown(*format, *write), dimension: *dimension, mip: *mip, mips: *mips, layer: *layer, layers: *layers, target: false, swizzle: *swizzle };
            plane(&Plane::new(&t.desc, *which), start(t, *which), &look)
        }
    })
}

/// "Shadow Function": the hardware tells which texels are in the shadow, and
/// compares the other way around.
fn shadow(compare: Compare) -> u32 {
    match compare {
        Compare::Never => 0,
        Compare::Less => 4,
        Compare::Equal => 6,
        Compare::LessEqual => 2,
        Compare::Greater => 7,
        Compare::NotEqual => 3,
        Compare::GreaterEqual => 5,
        Compare::Always => 1,
    }
}

fn wrap(w: Wrap) -> u32 {
    match w {
        Wrap::Repeat => 0,
        Wrap::Mirror => 1,
        Wrap::Clamp => 2,
        Wrap::Border => 4,
        Wrap::MirrorOnce => 5,
    }
}

/// The state of a sampler; `border`: where its colour lies, counted from
/// HEAPS.
pub fn sampler(d: &SamplerDesc, border: u32) -> [u32; SAMPLER_BYTES / 4] {
    let filter = |f| match f {
        Filter::Point => 0u32,
        Filter::Linear if d.anisotropy > 1 => 2,
        Filter::Linear => 1,
    };
    // In 256ths of a mip.
    let lod = |l: f32| (l.clamp(0.0, 14.0) * 256.0) as u32;
    let bias = (d.bias.clamp(-16.0, 15.99) * 256.0) as i32;
    state(|f| {
        f.set(ss::MIN_MODE_FILTER, filter(d.min)).set(ss::MAG_MODE_FILTER, filter(d.mag));
        f.set(ss::MIP_MODE_FILTER, if d.mip == Filter::Linear { 3u32 } else { 1 });
        f.signed(ss::TEXTURE_LOD_BIAS, bias).set(ss::LOD_ALGORITHM, u32::from(d.anisotropy > 1));
        // The mip is held between its ends before it chooses the filter.
        f.set(ss::LOD_PRECLAMP_MODE, 2u32).on(&[ss::CUBE_SURFACE_CONTROL_MODE]);
        f.set(ss::MIN_LOD, lod(d.min_lod)).set(ss::MAX_LOD, lod(d.max_lod));
        f.set(ss::SHADOW_FUNCTION, d.compare.map_or(0, shadow)).set(ss::INDIRECT_STATE_POINTER, border);
        let [x, y, z] = d.wrap.map(wrap);
        f.set(ss::TCX_ADDRESS_CONTROL_MODE, x).set(ss::TCY_ADDRESS_CONTROL_MODE, y).set(ss::TCZ_ADDRESS_CONTROL_MODE, z);
        if d.min == Filter::Linear {
            f.on(&[ss::U_ADDRESS_MIN_FILTER_ROUNDING_ENABLE, ss::V_ADDRESS_MIN_FILTER_ROUNDING_ENABLE, ss::R_ADDRESS_MIN_FILTER_ROUNDING_ENABLE]);
        }
        if d.mag == Filter::Linear {
            f.on(&[ss::U_ADDRESS_MAG_FILTER_ROUNDING_ENABLE, ss::V_ADDRESS_MAG_FILTER_ROUNDING_ENABLE, ss::R_ADDRESS_MAG_FILTER_ROUNDING_ENABLE]);
        }
        f.set(ss::MAXIMUM_ANISOTROPY, (d.anisotropy.clamp(2, 16) - 2) / 2);
    })
}
