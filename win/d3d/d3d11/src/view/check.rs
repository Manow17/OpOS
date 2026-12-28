//! Which descriptions of views are taken, and what they mean. All of it was
//! measured with WARP: `win/tests/d3d/d3d11/objects/views.cpp`.
//!
//! The four kinds of description say the same things in nearly the same
//! order. Here they are lists of words ([`words`]), and [`parts`] says what
//! each word is.

use super::Look;
use crate::resource::{Buffer, Resource, Texture};
use opos_com::E_INVALIDARG;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::{DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_UNKNOWN};
use opos_d3d_common::{casts, format, shape};
use opos_gputypes::{Dimension, Format, usage};

/// What a view is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Shader,
    Target,
    Access,
    Depth,
}

/// The views' dimensions, which three of the roles number alike.
const BUFFER: u32 = D3D_SRV_DIMENSION_BUFFER;
const LINE: u32 = D3D_SRV_DIMENSION_TEXTURE1D;
const LINES: u32 = D3D_SRV_DIMENSION_TEXTURE1DARRAY;
const PLANE: u32 = D3D_SRV_DIMENSION_TEXTURE2D;
const PLANES: u32 = D3D_SRV_DIMENSION_TEXTURE2DARRAY;
const SAMPLES: u32 = D3D_SRV_DIMENSION_TEXTURE2DMS;
const SAMPLES_ARRAY: u32 = D3D_SRV_DIMENSION_TEXTURE2DMSARRAY;
const VOLUME: u32 = D3D_SRV_DIMENSION_TEXTURE3D;
const CUBE: u32 = D3D_SRV_DIMENSION_TEXTURECUBE;
const CUBES: u32 = D3D_SRV_DIMENSION_TEXTURECUBEARRAY;
const EXTENDED: u32 = D3D_SRV_DIMENSION_BUFFEREX;

const RAW: u32 = D3D11_BUFFER_UAV_FLAG_RAW;
const COUNTS: u32 = D3D11_BUFFER_UAV_FLAG_APPEND | D3D11_BUFFER_UAV_FLAG_COUNTER;
/// "As many as there are."
const REST: u32 = u32::MAX;

/// What a word of the description's union is.
#[derive(Clone, Copy)]
enum Word {
    Mip,
    Mips,
    First,
    Count,
    Plane,
    Flags,
}

/// The words after the dimension; the rest of them says nothing.
fn parts(role: Role, dimension: u32) -> &'static [Word] {
    use Word::*;
    if role == Role::Shader {
        return match dimension {
            BUFFER | SAMPLES_ARRAY => &[First, Count],
            EXTENDED => &[First, Count, Flags],
            LINE | VOLUME | CUBE => &[Mip, Mips],
            LINES | CUBES => &[Mip, Mips, First, Count],
            PLANE => &[Mip, Mips, Plane],
            PLANES => &[Mip, Mips, First, Count, Plane],
            _ => &[],
        };
    }
    match dimension {
        BUFFER if role == Role::Access => &[First, Count, Flags],
        BUFFER | SAMPLES_ARRAY => &[First, Count],
        LINE => &[Mip],
        // Depth has no newer description, and so never a plane.
        PLANE if role == Role::Depth => &[Mip],
        PLANES if role == Role::Depth => &[Mip, First, Count],
        PLANE => &[Mip, Plane],
        LINES | VOLUME => &[Mip, First, Count],
        PLANES => &[Mip, First, Count, Plane],
        _ => &[],
    }
}

/// A description's words.
pub(crate) type Words = [u32; 8];

/// The four descriptions, old and new.
///
/// # Safety
/// The type is words of 32 bits without gaps, no more than `Words` has: the
/// format, the dimension, then (`Role::Depth`: after its flags) the union.
pub(crate) unsafe trait Desc: Copy + Default {
    const ROLE: Role;

    fn words(&self) -> Words {
        let mut words = [0; 8];
        // SAFETY: the implementer's word.
        unsafe { (&raw mut words).cast::<Self>().write(*self) };
        words
    }

    fn of(words: &Words) -> Self {
        // SAFETY: as above; any words are good ones.
        unsafe { core::ptr::from_ref(words).cast::<Self>().read() }
    }
}

macro_rules! descs {
    ($( $role:ident: $( $ty:ident )* ; )*) => { $( $(
        const _: () = assert!(size_of::<$ty>() <= size_of::<Words>() && align_of::<$ty>() == 4);
        // SAFETY: the structures of d3d11_3.h, whose unions are of such words.
        unsafe impl Desc for $ty { const ROLE: Role = Role::$role; }
    )* )* };
}
descs! {
    Shader: D3D11_SHADER_RESOURCE_VIEW_DESC D3D11_SHADER_RESOURCE_VIEW_DESC1;
    Target: D3D11_RENDER_TARGET_VIEW_DESC D3D11_RENDER_TARGET_VIEW_DESC1;
    Access: D3D11_UNORDERED_ACCESS_VIEW_DESC D3D11_UNORDERED_ACCESS_VIEW_DESC1;
    Depth: D3D11_DEPTH_STENCIL_VIEW_DESC;
}

/// The newer description of the same. Only it has a plane; in the older one
/// that word is what the program left there.
pub(crate) fn newer<Old: Desc, New: Desc>(old: Old) -> New {
    if size_of::<Old>() == size_of::<New>() {
        return New::of(&old.words());
    }
    let ask = Ask { plane: 0, ..Ask::of(Old::ROLE, &old.words()) };
    New::of(&ask.words(Old::ROLE))
}

/// The older description, which only has less at its end.
pub(super) fn older<New: Desc, Old: Desc>(new: &New) -> Old {
    Old::of(&new.words())
}

/// A description, taken apart.
#[derive(Clone, Copy, Default)]
struct Ask {
    format: u32,
    /// As a shader's view numbers it.
    dimension: u32,
    mip: u32,
    mips: u32,
    first: u32,
    count: u32,
    plane: u32,
    /// A buffer's, or read-only depth's.
    flags: u32,
}

impl Ask {
    fn of(role: Role, words: &Words) -> Ask {
        let depth = usize::from(role == Role::Depth);
        let mut ask = Ask { format: words[0], dimension: words[1], mips: 1, count: 1, ..Ask::default() };
        if role == Role::Depth {
            ask.flags = words[2];
            ask.dimension += u32::from(ask.dimension != 0);
        }
        for (word, value) in parts(role, ask.dimension).iter().zip(&words[2 + depth..]) {
            *ask.part(*word) = *value;
        }
        ask
    }

    fn words(mut self, role: Role) -> Words {
        let depth = usize::from(role == Role::Depth);
        let mut words = [self.format, self.dimension.saturating_sub(depth as u32), if depth == 1 { self.flags } else { 0 }, 0, 0, 0, 0, 0];
        for (word, value) in parts(role, self.dimension).iter().zip(&mut words[2 + depth..]) {
            *value = *self.part(*word);
        }
        words
    }

    fn part(&mut self, word: Word) -> &mut u32 {
        match word {
            Word::Mip => &mut self.mip,
            Word::Mips => &mut self.mips,
            Word::First => &mut self.first,
            Word::Count => &mut self.count,
            Word::Plane => &mut self.plane,
            Word::Flags => &mut self.flags,
        }
    }

    /// All of a resource, as it is.
    fn all(role: Role, of: &Resource) -> Ask {
        let whole = Ask { mips: REST, count: REST, ..Ask::default() };
        match of {
            Resource::Buffer(b) => Ask { dimension: BUFFER, count: b.desc.ByteWidth.checked_div(b.desc.StructureByteStride).unwrap_or(0), ..whole },
            Resource::Texture(t) => {
                let d = &t.desc;
                let cube = role == Role::Shader && d.misc & D3D11_RESOURCE_MISC_TEXTURECUBE != 0;
                let dimension = match d.dimension {
                    Dimension::D1 => LINE + u32::from(d.layers > 1),
                    Dimension::D3 => VOLUME,
                    _ if cube => CUBE + u32::from(d.layers > 6),
                    _ => (if d.samples > 1 { SAMPLES } else { PLANE }) + u32::from(d.layers > 1),
                };
                Ask { format: d.format, dimension, ..whole }
            }
        }
    }
}

/// `count` from `first` of `all`, with `REST` counted.
fn range(first: u32, count: u32, all: u32) -> Option<u32> {
    let left = all.checked_sub(first).filter(|&left| left != 0)?;
    if count == REST { Some(left) } else { (1..=left).contains(&count).then_some(count) }
}

/// `usage`'s bit that a view's format needs, and the bind flag its resource.
fn needs(role: Role) -> (u32, u32) {
    match role {
        Role::Shader => (usage::SAMPLED, D3D11_BIND_SHADER_RESOURCE),
        Role::Target => (usage::TARGET, D3D11_BIND_RENDER_TARGET),
        Role::Access => (usage::STORAGE, D3D11_BIND_UNORDERED_ACCESS),
        Role::Depth => (usage::DEPTH, D3D11_BIND_DEPTH_STENCIL),
    }
}

/// Checks a description, `None` for "all of it". Gives it back with nothing
/// left open, and where the view looks.
pub(super) fn view<D: Desc>(of: &Resource, desc: Option<D>) -> Result<(D, Look), i32> {
    let role = D::ROLE;
    let ask = desc.map_or_else(|| Ask::all(role, of), |d| Ask::of(role, &d.words()));
    let bound = of.bind() & needs(role).1 != 0;
    let found = match of {
        _ if !bound => None,
        Resource::Buffer(b) => buffer(role, b, ask),
        Resource::Texture(t) => texture(role, t, ask),
    };
    let (ask, look) = found.ok_or(E_INVALIDARG)?;
    Ok((D::of(&ask.words(role)), look))
}

fn buffer(role: Role, b: &Buffer, ask: Ask) -> Option<(Ask, Look)> {
    let extended = role == Role::Shader && ask.dimension == EXTENDED;
    if ask.dimension != BUFFER && !extended {
        return None;
    }
    let (size, stride) = (b.desc.ByteWidth, b.desc.StructureByteStride);
    // Below 11_0 there is nothing that counts, and only raw and structured storage.
    let eleven = b.child.device().level >= D3D_FEATURE_LEVEL_11_0;
    // Of a shader's view, only the first flag means something.
    let flags = if extended { ask.flags & RAW } else { ask.flags };
    let (unit, look) = if stride != 0 {
        // A counter of both kinds there is not.
        let counts = if eleven { COUNTS } else { 0 };
        let plain = ask.format == DXGI_FORMAT_UNKNOWN && flags & !counts == 0 && flags != COUNTS;
        (stride, plain.then_some((stride, Format::Unknown))?)
    } else if flags == RAW {
        let raw = b.desc.MiscFlags & D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS != 0;
        let aligned = ask.first.is_multiple_of(D3D11_RAW_UAV_SRV_BYTE_ALIGNMENT / 4);
        (4, (raw && aligned && ask.format == DXGI_FORMAT_R32_TYPELESS).then_some((0, Format::Unknown))?)
    } else {
        let formats = b.child.device().gpu.formats();
        let seen = flags == 0 && (eleven || role != Role::Access) && formats.support11(ask.format)[0] & D3D11_FORMAT_SUPPORT_BUFFER != 0 && formats.uses(ask.format) & needs(role).0 != 0;
        (shape(ask.format)?.bytes, (0, format(ask.format).filter(|_| seen)?))
    };
    let count = (ask.count != REST).then(|| range(ask.first, ask.count, size / unit))??;
    let look = Look::Buffer { offset: u64::from(ask.first) * u64::from(unit), size: u64::from(count) * u64::from(unit), stride: look.0, format: look.1 };
    Some((ask, look))
}

fn texture(role: Role, t: &Texture, mut ask: Ask) -> Option<(Ask, Look)> {
    let d = &t.desc;
    if ask.format == DXGI_FORMAT_UNKNOWN {
        ask.format = d.format;
    }
    let format = format(ask.format)?;
    let uses = t.child.device().gpu.formats().uses(ask.format);
    // Shaders see depth as numbers of one channel, not as depth.
    let depth = role == Role::Shader && uses & usage::DEPTH != 0;
    let recast = role == Role::Target && t.recast && shape(ask.format)?.family == t.shape.family;
    if depth || uses & needs(role).0 == 0 || !(casts(d.format, ask.format, role == Role::Access) || recast) {
        return None;
    }
    let cube = role == Role::Shader && d.misc & D3D11_RESOURCE_MISC_TEXTURECUBE != 0;
    let fits = match ask.dimension {
        LINE | LINES => d.dimension == Dimension::D1,
        PLANE | PLANES => d.dimension == Dimension::D2 && d.samples == 1,
        // One sample is as good as many here.
        SAMPLES | SAMPLES_ARRAY => d.dimension == Dimension::D2 && role != Role::Access,
        VOLUME => d.dimension == Dimension::D3 && role != Role::Depth,
        CUBE | CUBES => cube,
        _ => false,
    };
    // Below 10_1 a cube is seen as a cube, and below 11_0 depth that is only
    // read is not to be had.
    let level = t.child.device().level;
    let lower = level >= D3D_FEATURE_LEVEL_10_1 || !cube || ask.dimension == CUBE;
    let depth = level >= D3D_FEATURE_LEVEL_11_0 || role != Role::Depth || ask.flags == 0;
    // Which planes a format has says the format; the word is for video.
    if !fits || !lower || !depth || ask.plane != 0 {
        return None;
    }
    let mips = range(ask.mip, ask.mips, d.mips)?;
    // Below 10_0 shaders see all the mips from one on.
    if role == Role::Shader && level < D3D_FEATURE_LEVEL_10_0 && ask.mip + mips != d.mips {
        return None;
    }
    let slices = if d.dimension == Dimension::D3 && role != Role::Shader { d.size(ask.mip)[2] } else { d.layers };
    let (layers, count) = match ask.dimension {
        LINE | PLANE | SAMPLES => (1, 1),
        VOLUME if role == Role::Shader => (1, 1),
        CUBE => (6, 1),
        CUBES => {
            let cubes = range(0, ask.count, slices.checked_sub(ask.first)? / 6)?;
            (6 * cubes, cubes)
        }
        _ => range(ask.first, ask.count, slices).map(|n| (n, n))?,
    };
    if role == Role::Depth && ask.flags >> t.shape.planes != 0 {
        return None;
    }
    let stencil = matches!(format, Format::X24G8Uint | Format::X32G8Uint);
    let dimension = if matches!(ask.dimension, CUBE | CUBES) { Dimension::Cube } else { d.dimension };
    (ask.mips, ask.count) = (mips, count);
    Some((ask, Look::Texture { format, dimension, mip: ask.mip, mips, layer: ask.first, layers, plane: stencil.into() }))
}
