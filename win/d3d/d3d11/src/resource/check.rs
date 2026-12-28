//! Which descriptions of buffers and textures are taken. All of it was
//! measured with WARP: `win/tests/d3d/d3d11/objects/{buffers,textures}.cpp`.

use super::Desc;
use crate::device::Device;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_common::{Formats, Shape, casts, format, sees, shape};
use opos_gputypes::{Dimension, usage};

const VERTEX: u32 = D3D11_BIND_VERTEX_BUFFER;
const INDEX: u32 = D3D11_BIND_INDEX_BUFFER;
const CONSTANTS: u32 = D3D11_BIND_CONSTANT_BUFFER;
const VIEW: u32 = D3D11_BIND_SHADER_RESOURCE;
const STREAM: u32 = D3D11_BIND_STREAM_OUTPUT;
const TARGET: u32 = D3D11_BIND_RENDER_TARGET;
const DEPTH: u32 = D3D11_BIND_DEPTH_STENCIL;
const ACCESS: u32 = D3D11_BIND_UNORDERED_ACCESS;
/// Of video: buffers may have them, and it means nothing.
const DECODER: u32 = D3D11_BIND_DECODER;
const VIDEO: u32 = 0x100 | DECODER | D3D11_BIND_VIDEO_ENCODER;

const WRITE: u32 = D3D11_CPU_ACCESS_WRITE;
const PROCESSOR: u32 = D3D11_CPU_ACCESS_WRITE | D3D11_CPU_ACCESS_READ;

const MIPS: u32 = D3D11_RESOURCE_MISC_GENERATE_MIPS;
const SHARED: u32 = D3D11_RESOURCE_MISC_SHARED;
const CUBE: u32 = D3D11_RESOURCE_MISC_TEXTURECUBE;
const INDIRECT: u32 = D3D11_RESOURCE_MISC_DRAWINDIRECT_ARGS;
const RAW: u32 = D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS;
const STRUCTURED: u32 = D3D11_RESOURCE_MISC_BUFFER_STRUCTURED;
const CLAMP: u32 = D3D11_RESOURCE_MISC_RESOURCE_CLAMP;
const KEYED: u32 = D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX;
const GDI: u32 = D3D11_RESOURCE_MISC_GDI_COMPATIBLE;
const HANDLE: u32 = D3D11_RESOURCE_MISC_SHARED_NTHANDLE;
const CONTENT: u32 = D3D11_RESOURCE_MISC_RESTRICTED_CONTENT;
const GUARDED: u32 = D3D11_RESOURCE_MISC_GUARDED;
/// They say more of a shared resource.
const OF_SHARED: u32 = D3D11_RESOURCE_MISC_RESTRICT_SHARED_RESOURCE | D3D11_RESOURCE_MISC_RESTRICT_SHARED_RESOURCE_DRIVER;

const fn within(bits: u32, all: u32) -> bool {
    bits & !all == 0
}

/// Whether two flags of a pair are both there.
fn any_pair(bits: u32, pairs: &[(u32, u32)]) -> bool {
    pairs.iter().any(|&(a, b)| bits & a != 0 && bits & b != 0)
}

/// What may only be said of a shared resource is.
const fn shares(misc: u32, more: u32) -> bool {
    misc & more == 0 || misc & (SHARED | KEYED) != 0
}

/// `data`: it has first contents.
pub(super) fn buffer(level: u32, d: &D3D11_BUFFER_DESC, data: bool) -> bool {
    let (bind, cpu, misc) = (d.BindFlags, d.CPUAccessFlags, d.MiscFlags);
    let lower = match level {
        D3D_FEATURE_LEVEL_11_0.. => true,
        // Shaders write to raw and structured ones alone.
        D3D_FEATURE_LEVEL_10_0.. => misc & INDIRECT == 0 && (bind & ACCESS == 0 || misc & (RAW | STRUCTURED) != 0) && (d.Usage != D3D11_USAGE_DEFAULT || cpu == 0),
        _ => matches!(bind & 0xff, 0 | VERTEX | INDEX | CONSTANTS) && misc & (INDIRECT | RAW | STRUCTURED) == 0 && (d.Usage != D3D11_USAGE_DEFAULT || cpu == 0),
    };
    let any = within(bind, VIDEO | 0xff)
        && bind & DEPTH == 0
        && (bind & CONSTANTS == 0 || within(bind, CONSTANTS | VIDEO & !DECODER))
        && !any_pair(bind, &[(STREAM, ACCESS)]);
    let read = any && (within(bind, VERTEX | INDEX | VIEW | VIDEO) || bind & CONSTANTS != 0);
    let shared = SHARED | KEYED | OF_SHARED;
    let (binds, more) = match d.Usage {
        D3D11_USAGE_DEFAULT if cpu == 0 => (any, shared | INDIRECT | RAW | STRUCTURED),
        D3D11_USAGE_DEFAULT => (within(cpu, PROCESSOR) && bind & (VIEW | ACCESS) != 0 && within(bind, VIEW | ACCESS), shared | INDIRECT | RAW | STRUCTURED),
        D3D11_USAGE_IMMUTABLE => (cpu == 0 && data && bind != 0 && read, shared | INDIRECT | RAW | STRUCTURED),
        D3D11_USAGE_DYNAMIC => (cpu == WRITE && bind != 0 && read, INDIRECT | RAW | STRUCTURED),
        D3D11_USAGE_STAGING => (cpu != 0 && within(cpu, PROCESSOR) && (bind == 0 || bind & DECODER != 0 && any), shared | STRUCTURED),
        _ => return false,
    };
    let stride = d.StructureByteStride;
    let structured = misc & STRUCTURED == 0
        || matches!(stride, 4..=D3D11_REQ_MULTI_ELEMENT_STRUCTURE_SIZE_IN_BYTES)
            && stride.is_multiple_of(4)
            && d.ByteWidth.is_multiple_of(stride)
            && within(bind, VIEW | ACCESS)
            && (d.Usage == D3D11_USAGE_DEFAULT || d.Usage == D3D11_USAGE_STAGING || bind == VIEW);
    lower
        && binds
        && within(misc, more | GUARDED)
        && shares(misc, OF_SHARED)
        && !any_pair(misc, &[(SHARED, KEYED), (INDIRECT, SHARED | STRUCTURED | KEYED), (RAW, STRUCTURED)])
        && structured
        && (misc & RAW == 0 || bind & (VIEW | ACCESS) != 0)
        && (misc & INDIRECT == 0 || bind & CONSTANTS == 0 && d.ByteWidth >= 12)
        && (bind & CONSTANTS == 0 || d.ByteWidth.is_multiple_of(16))
        && d.ByteWidth != 0
}

/// What textures of a format can be, in `D3D11_BIND_FLAG`s; None: there are
/// none.
fn binds(device: &Device, d: &Desc, shape: &Shape) -> Option<u32> {
    let [says, _] = device.format(d.format);
    if device.level >= D3D_FEATURE_LEVEL_11_0 {
        return Some(all_binds(device.gpu.formats(), d, shape));
    }
    if device.level >= D3D_FEATURE_LEVEL_10_0 {
        return (says != 0).then(|| all_binds(device.gpu.formats(), d, shape) & !ACCESS);
    }
    // Below 10_0 depth that shaders read is typeless, and nothing else is.
    if matches!(d.format, DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_R16_TYPELESS) {
        return (d.dimension == Dimension::D2 && d.bind & DEPTH != 0 && d.misc & CUBE == 0).then_some(DEPTH | VIEW);
    }
    let there = match d.dimension {
        Dimension::D3 => D3D11_FORMAT_SUPPORT_TEXTURE3D,
        _ if d.misc & CUBE != 0 => D3D11_FORMAT_SUPPORT_TEXTURECUBE,
        _ => D3D11_FORMAT_SUPPORT_TEXTURE2D,
    };
    let mips = d.misc & MIPS == 0 || says & D3D11_FORMAT_SUPPORT_MIP != 0;
    let can = [(D3D11_FORMAT_SUPPORT_SHADER_SAMPLE | D3D11_FORMAT_SUPPORT_SHADER_LOAD, VIEW), (D3D11_FORMAT_SUPPORT_RENDER_TARGET, TARGET), (D3D11_FORMAT_SUPPORT_DEPTH_STENCIL, DEPTH)];
    (says & there != 0 && mips).then(|| can.iter().filter(|(bit, _)| says & bit != 0).fold(0, |all, (_, bind)| all | bind))
}

/// The same at the highest levels. A typeless texture can be all that its views
/// can.
fn all_binds(formats: &Formats, d: &Desc, shape: &Shape) -> u32 {
    let uses = if shape.typeless { (1..=u8::MAX.into()).filter(|&f| format(f).is_some() && sees(d.format, f, false)).fold(0, |all, f| all | formats.uses(f)) } else { formats.uses(d.format) };
    if uses & usage::DEPTH != 0 && !shape.typeless {
        return DEPTH;
    }
    let srgb = matches!(d.format, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB);
    // As one number of 32 bits, whatever it is made of.
    let number = shape.typeless && (DXGI_FORMAT_R32_FLOAT..=DXGI_FORMAT_R32_SINT).any(|f| casts(d.format, f, true));
    let storage = uses & usage::STORAGE != 0 || number || srgb && d.dimension == Dimension::D2;
    let depth = uses & usage::DEPTH != 0 && d.dimension != Dimension::D3;
    [(uses & usage::SAMPLED != 0, VIEW), (uses & usage::TARGET != 0, TARGET), (depth, DEPTH), (storage, ACCESS)].into_iter().filter(|(can, _)| *can).fold(0, |all, (_, bit)| all | bit)
}

/// The mips of a full chain.
fn all_mips(d: &Desc) -> u32 {
    d.width.max(d.height).max(d.depth).max(1).ilog2() + 1
}

/// Whether so many samples, and their places, are to be had.
fn samples(device: &Device, d: &Desc, data: bool) -> bool {
    const PLACES: [u32; 2] = [D3D11_STANDARD_MULTISAMPLE_PATTERN, D3D11_CENTER_MULTISAMPLE_PATTERN];
    if d.quality != 0 && (!PLACES.contains(&d.quality) || d.bind & ACCESS != 0) {
        return false;
    }
    // (A dynamic one can be made, and nobody can write to it.)
    let own = d.usage == D3D11_USAGE_DYNAMIC || d.usage == D3D11_USAGE_DEFAULT && d.cpu == 0;
    let one_mip = d.mips == 1 || d.mips == 0 && all_mips(d) == 1;
    // The lower levels do not read them back in shaders: no depth at 10_0, and
    // nothing below it.
    let read = d.bind & VIEW != 0;
    let lower = match device.level {
        D3D_FEATURE_LEVEL_10_1.. => true,
        D3D_FEATURE_LEVEL_10_0.. => !read || d.bind & DEPTH == 0,
        _ => !read,
    };
    let many = || lower && device.gpu.formats().samples(d.format, d.samples) && d.bind != 0 && d.bind & ACCESS == 0 && own && d.misc & CUBE == 0 && one_mip && !data;
    d.samples == 1 || d.samples > 1 && many()
}

fn misc(level: u32, d: &Desc) -> bool {
    let two = d.dimension == Dimension::D2;
    let shared = SHARED | KEYED | OF_SHARED;
    let also = match d.usage {
        D3D11_USAGE_DEFAULT if two => shared | MIPS | CUBE | CLAMP | GDI | HANDLE | CONTENT,
        D3D11_USAGE_DEFAULT => shared | MIPS | CLAMP,
        D3D11_USAGE_IMMUTABLE => shared | CLAMP | if two { CUBE } else { 0 },
        D3D11_USAGE_STAGING => shared | if two { CUBE } else { 0 },
        _ => 0,
    };
    let bgra = matches!(d.format, DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_TYPELESS);
    // Below 10_1 there are no arrays of cubes, and below 10_0 they halve evenly.
    let cube = (d.layers == 6 || d.layers > 6 && level >= D3D_FEATURE_LEVEL_10_1) && d.width == d.height && (level >= D3D_FEATURE_LEVEL_10_0 || d.width.is_power_of_two());
    within(d.misc, also | GUARDED)
        && (level >= D3D_FEATURE_LEVEL_11_0 || d.misc & CLAMP == 0)
        && shares(d.misc, OF_SHARED | HANDLE)
        && !any_pair(d.misc, &[(SHARED, KEYED), (CLAMP, MIPS | SHARED | KEYED | GDI), (CUBE, GDI)])
        && (d.misc & MIPS == 0 || d.bind & (VIEW | TARGET) == VIEW | TARGET)
        && (d.misc & GDI == 0 || bgra && d.bind & TARGET != 0)
        && (d.misc & CUBE == 0 || cube)
}

/// A description that is taken, with its mips counted, and what the format is
/// made of. `data`: it has first contents.
pub(super) fn texture(device: &Device, mut d: Desc, data: bool) -> Option<(Desc, Shape)> {
    let shape = shape(d.format)?;
    let can = binds(device, &d, &shape)?;
    let limits = device.limits();
    // Below 10_0 volumes halve evenly.
    let halves = d.dimension != Dimension::D3 || device.level >= D3D_FEATURE_LEVEL_10_0 || [d.width, d.height, d.depth].iter().all(|n| n.is_power_of_two());
    let flat = d.dimension != Dimension::D3;
    let sides = match d.dimension {
        Dimension::D1 => d.width <= limits.line,
        Dimension::D3 => d.width.max(d.height).max(d.depth) <= limits.volume,
        _ if d.misc & CUBE != 0 => d.width <= limits.cube,
        _ => d.width.max(d.height) <= limits.side,
    };
    let sized = sides && halves && [d.width, d.height, d.depth, d.layers].iter().all(|&n| n != 0) && d.layers <= if d.misc & CUBE != 0 { limits.layers.max(6) } else { limits.layers };
    // Blocks lie in planes and volumes, and the first mip has whole ones.
    let whole = shape.block == 1 || d.dimension != Dimension::D1 && d.width.is_multiple_of(shape.block) && d.height.is_multiple_of(shape.block);
    // Depth has no volumes.
    let there = flat || shape.planes == 1 && can != DEPTH;
    let used = match d.usage {
        D3D11_USAGE_DEFAULT => {
            // The processor sees neither depth nor three channels of 32 bits.
            let seen = within(d.cpu, PROCESSOR) && d.bind & DEPTH == 0 && shape.bytes != 12;
            within(d.bind, can) && !any_pair(d.bind, &[(DEPTH, TARGET | ACCESS)]) && (d.cpu == 0 || seen)
        }
        D3D11_USAGE_IMMUTABLE => d.bind == VIEW && can & VIEW != 0 && d.cpu == 0 && data,
        D3D11_USAGE_DYNAMIC => d.bind == VIEW && can & VIEW != 0 && d.cpu == WRITE && d.mips == 1 && d.layers == 1,
        D3D11_USAGE_STAGING => d.bind == 0 && d.cpu != 0 && within(d.cpu, PROCESSOR),
        _ => false,
    };
    // Rows as they are, for whom the processor writes: only to read back.
    let layout = d.layout == D3D11_TEXTURE_LAYOUT_UNDEFINED || d.usage == D3D11_USAGE_STAGING && d.layout <= 3;
    let good = sized && whole && there && used && layout && samples(device, &d, data) && misc(device.level, &d) && d.mips <= all_mips(&d);
    good.then(|| {
        if d.mips == 0 {
            d.mips = all_mips(&d);
        }
        (d, shape)
    })
}
