//! A view as the software GPU keeps it in a view heap, and the texels behind
//! it.

use crate::block::block;
use crate::format::{Kind, blocks, bytes, from_number, kind, load, one, store};
use crate::layout::{extent, place};
use opos_gputypes::Format::{self, *};
use opos_gputypes::{Dimension, Error, Memory, MipPlace, VIEW_BYTES, ViewDesc};
use opos_shader::run::SoftView;

/// `SoftView::dimension`.
pub(crate) const NULL: u8 = 0;
pub(crate) const BUFFER: u8 = 1;
pub(crate) const D1: u8 = 2;
pub(crate) const D2: u8 = 3;
pub(crate) const D3: u8 = 4;
pub(crate) const CUBE: u8 = 5;

/// Red, green, blue and alpha where they belong, as `SoftView::swizzle`.
const PLAIN: u16 = 0o3210;

fn number(dimension: Dimension) -> u8 {
    match dimension {
        Dimension::D1 => D1,
        Dimension::D2 => D2,
        Dimension::D3 => D3,
        Dimension::Cube => CUBE,
    }
}

/// The format a shader reads a part of a texture through.
fn seen(format: Format, plane: u8) -> Option<Format> {
    Some(match (format, plane) {
        (D24UnormS8 | R24UnormX8, 0) => R24UnormX8,
        (D32FloatS8 | R32FloatX8, 0) => R32FloatX8,
        (D24UnormS8 | X24G8Uint, 1) => X24G8Uint,
        (D32FloatS8 | X32G8Uint, 1) => X32G8Uint,
        (X24G8Uint | X32G8Uint, 0) => format,
        (_, 0) => format,
        _ => return None,
    })
}

/// Writes a view as the software GPU's view heap holds it. The memory it names
/// must be reachable at its `address`. The layers of a texture with depth are
/// the depths of the view's first mip: all of them, or for writing to one mip
/// any range, whose first is the shader's z of 0.
pub fn pack_view(desc: &ViewDesc) -> Result<[u8; VIEW_BYTES], Error> {
    // SAFETY: a `SoftView` is plain numbers without space between them, all
    // valid as zero, and as long as a view.
    unsafe { Ok(core::mem::transmute::<SoftView, [u8; VIEW_BYTES]>(soft(desc)?)) }
}

fn fits(memory: &Memory, offset: u64, size: u64) -> bool {
    offset.checked_add(size).is_some_and(|end| end <= memory.size)
}

fn soft(desc: &ViewDesc) -> Result<SoftView, Error> {
    // SAFETY: see `pack_view`.
    let mut view: SoftView = unsafe { core::mem::zeroed() };
    match desc {
        ViewDesc::Null(_) => {}
        ViewDesc::Buffer { buffer, stride, format, write, counter } => {
            if !fits(&buffer.memory, buffer.offset, buffer.size) {
                return Err(Error::Invalid("a buffer beyond its memory"));
            }
            view.base = buffer.memory.address + buffer.offset;
            view.width = u32::try_from(buffer.size).map_err(|_| Error::Invalid("a view of 4 GiB or more"))?;
            view.format = *format as u16;
            view.dimension = BUFFER;
            view.stride = *stride;
            view.swizzle = PLAIN;
            view.write = *write as u32;
            view.counter = counter.as_ref().map_or(0, |c| c.memory.address + c.offset);
            if *stride == 0 && blocks(*format) != 1 {
                return Err(Error::Invalid("a buffer has no blocks"));
            }
        }
        ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, swizzle, write } => {
            let of = &texture.desc;
            let format = seen(*format, *plane).ok_or(Error::Invalid("a view of a plane the format lacks"))?;
            if bytes(format) != bytes(of.format) || blocks(format) != blocks(of.format) {
                return Err(Error::Invalid("a view's texels have another size"));
            }
            if *mips == 0 || mip.checked_add(*mips).is_none_or(|end| end > of.mips) {
                return Err(Error::Invalid("a view of mips the texture lacks"));
            }
            let deep = of.dimension == Dimension::D3;
            let most = if deep { extent([of.depth; 3], *mip)[2] } else { of.layers };
            if *layers == 0 || layer.checked_add(*layers).is_none_or(|end| end > most) {
                return Err(Error::Invalid("a view of layers the texture lacks"));
            }
            if deep && *layers != most && !(*write && *mips == 1) {
                return Err(Error::Invalid("a view of some depths, but not for writing to one mip"));
            }
            if (*dimension == Dimension::D3) != (of.dimension == Dimension::D3)
                || (*dimension == Dimension::D1) != (of.dimension == Dimension::D1)
                || (*dimension == Dimension::Cube && (!layers.is_multiple_of(6) || of.width != of.height))
            {
                return Err(Error::Invalid("a view of another dimension"));
            }
            if swizzle.iter().any(|&s| s > 5) {
                return Err(Error::Invalid("a view's swizzle"));
            }
            if !fits(&texture.memory, texture.offset, texture.layout.size) {
                return Err(Error::Invalid("a texture beyond its memory"));
            }
            view.base = texture.memory.address + texture.offset;
            // Depths are found by z, never as layers.
            view.layer = if deep { 0 } else { texture.layout.layer };
            (view.width, view.height, view.depth) = (of.width, of.height, of.depth);
            view.format = format as u16;
            view.dimension = number(*dimension);
            view.samples = of.samples as u8;
            (view.first_mip, view.mips) = (*mip as u8, *mips as u8);
            view.swizzle = swizzle.iter().rfold(0, |v, &s| v << 3 | s as u16);
            (view.first_layer, view.layers) = (*layer, *layers);
            view.write = *write as u32;
            view.texture_mips = of.mips;
        }
    }
    Ok(view)
}

/// A texel's channels as the view orders them.
pub(crate) fn swizzled(view: &SoftView, format: Format, v: [u32; 4]) -> [u32; 4] {
    if view.swizzle == PLAIN {
        return v;
    }
    core::array::from_fn(|i| match view.swizzle >> (3 * i) & 7 {
        channel @ 0..=3 => v[channel as usize],
        4 => 0,
        _ => one(format),
    })
}

/// The blocks decoded last, for neighbours in one filter.
struct Decoded {
    at: [u64; 8],
    texels: [[[u32; 4]; 16]; 8],
}

/// A texture through its view, for a few reads.
pub(crate) struct Image {
    pub view: SoftView,
    pub format: Format,
    pub kind: Kind,
    /// 2 for blocks of 4 texels, else 0.
    shift: u32,
    bytes: u32,
    /// The two mips asked for last, by the lowest bit of their number.
    mips: [(u32, MipPlace); 2],
    decoded: Option<Decoded>,
}

impl Image {
    pub fn new(view: &SoftView) -> Image {
        let format = from_number(view.format);
        let nowhere = (u32::MAX, MipPlace { offset: 0, row: 0, slice: 0 });
        Image {
            view: *view,
            format,
            kind: kind(format),
            shift: blocks(format).ilog2(),
            bytes: bytes(format),
            mips: [nowhere; 2],
            decoded: None,
        }
    }

    /// The size of a mip of the view in texels.
    #[inline]
    pub fn size(&self, mip: u32) -> [u32; 3] {
        extent([self.view.width, self.view.height, self.view.depth], self.view.first_mip as u32 + mip)
    }

    /// Where a texel's or its block's bytes are.
    #[inline(always)]
    fn address(&mut self, mip: u32, [x, y, z]: [u32; 3], layer: u32, sample: u32) -> u64 {
        let v = &self.view;
        let known = &mut self.mips[mip as usize & 1];
        if known.0 != mip {
            let size = [v.width, v.height, v.depth];
            *known = (mip, place(self.format, v.samples as u32, size, v.first_mip as u32 + mip));
        }
        let mip = known.1;
        let across = (x >> self.shift) as u64 * v.samples as u64 + sample as u64;
        v.base
            + (v.first_layer + layer) as u64 * v.layer
            + mip.offset
            + z as u64 * mip.slice
            + (y >> self.shift) as u64 * mip.row as u64
            + across * self.bytes as u64
    }

    /// The texel as the format gives it.
    ///
    /// # Safety
    /// It lies inside the view, whose memory is valid.
    #[inline(always)]
    pub unsafe fn texel(&mut self, mip: u32, at: [u32; 3], layer: u32, sample: u32) -> [u32; 4] {
        let address = self.address(mip, at, layer, sample);
        // SAFETY: the texel's or block's bytes are the view's.
        let bytes = unsafe { read(address, self.bytes) };
        if self.shift == 0 {
            return load(self.format, bytes);
        }
        self.of_block(address, bytes, at, mip)
    }

    /// A texel of the block at `address`, decoded once for its neighbours.
    #[inline(never)]
    fn of_block(&mut self, address: u64, bytes: &[u8], at: [u32; 3], mip: u32) -> [u32; 4] {
        let known = self.decoded.get_or_insert(Decoded { at: [0; 8], texels: [[[0; 4]; 16]; 8] });
        let slot = (at[0] / 4 & 1 | (at[1] / 4 & 1) << 1 | (mip & 1) << 2) as usize;
        if known.at[slot] != address {
            known.at[slot] = address;
            known.texels[slot] = block(self.format, bytes);
        }
        known.texels[slot][(at[1] % 4 * 4 + at[0] % 4) as usize]
    }

    /// The address of the texel or element `at`, or none if the view lacks it.
    /// `at` is x, y, z and the layer; the ones the dimension lacks do not
    /// count.
    #[inline]
    pub fn find(&mut self, at: [u32; 4], mip: u32, sample: u32) -> Option<([u32; 3], u32)> {
        let v = &self.view;
        if v.dimension == BUFFER {
            return (self.bytes != 0 && at[0] < v.width / self.bytes).then_some(([at[0], 0, 0], 0));
        }
        if v.dimension == NULL || mip >= v.mips as u32 || sample >= v.samples as u32 {
            return None;
        }
        let size = self.size(mip);
        let [x, y, z, layer] = at;
        let (at, layer) = match self.view.dimension {
            D1 => ([x, 0, 0], layer),
            // The size says whether z lies in the mip, here whether in the view.
            D3 if z >= self.view.layers => return None,
            D3 => ([x, y, z + self.view.first_layer], 0),
            // Six flat layers for each cube.
            CUBE => ([x, y, 0], layer.checked_mul(6)?.checked_add(z)?),
            _ => ([x, y, 0], layer),
        };
        (at[0] < size[0] && at[1] < size[1] && at[2] < size[2] && layer < self.view.layers).then_some((at, layer))
    }

    /// Reads what [`find`](Image::find) found.
    ///
    /// # Safety
    /// The view's memory is valid.
    #[inline]
    pub unsafe fn fetch(&mut self, at: [u32; 3], layer: u32, mip: u32, sample: u32) -> [u32; 4] {
        if self.view.dimension == BUFFER {
            let address = self.view.base + at[0] as u64 * self.bytes as u64;
            return load(self.format, unsafe { read(address, self.bytes) });
        }
        unsafe { self.texel(mip, at, layer, sample) }
    }

    /// The bytes of what `find` found in the view's first mip, for writing.
    #[inline]
    pub fn target(&mut self, at: [u32; 3], layer: u32) -> *mut u8 {
        let address = match self.view.dimension {
            BUFFER => self.view.base + at[0] as u64 * self.bytes as u64,
            _ => self.address(0, at, layer, 0),
        };
        address as *mut u8
    }

    /// Writes a texel.
    ///
    /// # Safety
    /// `to` comes from [`target`](Image::target) and the memory is valid.
    #[inline]
    pub unsafe fn put(&self, to: *mut u8, value: [u32; 4]) {
        let size = self.bytes as usize;
        // SAFETY: the caller's.
        store(self.format, value, unsafe { core::slice::from_raw_parts_mut(to, size) });
    }
}

/// The bytes of a texel or block where they lie: a copy would cost more than
/// the rest of a texel's way.
#[inline(always)]
unsafe fn read<'a>(address: u64, count: u32) -> &'a [u8] {
    unsafe { core::slice::from_raw_parts(address as *const u8, count as usize) }
}
