//! Copies between resources, and from the program's memory. A subresource is
//! a part of a picture or, of a staging texture, rows in a buffer.
//!
//! What does not fit (another family of formats, another number of samples, an
//! area that is not there) does nothing, as in Windows.

use super::recorder::{Recorder, pointer};
use super::state::State;
use crate::memory::{Picture, Place};
use crate::resource::{Buffer as Bytes, Linear, Resource, Rows, Texture};
use crate::view::AccessView;
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_abi::common::D3D_FEATURE_LEVEL_10_1;
use opos_d3d_abi::d3d11::*;
use opos_d3d_common::split;
use opos_gputypes::*;

/// First and last of width, height and depth; a buffer's are bytes.
pub type Region = [[u32; 2]; 3];

pub fn region(b: &D3D11_BOX) -> Region {
    [[b.left, b.right], [b.top, b.bottom], [b.front, b.back]]
}

fn area(r: &Region) -> Area {
    Area { x0: r[0][0], y0: r[1][0], z0: r[2][0], x1: r[0][1], y1: r[1][1], z1: r[2][1] }
}

/// Where a region goes; None: past the last number.
fn moved(r: &Region, at: [u32; 3]) -> Option<Region> {
    let mut to = [[0; 2]; 3];
    for i in 0..3 {
        to[i] = [at[i], at[i].checked_add(r[i][1].checked_sub(r[i][0])?)?];
    }
    Some(to)
}

fn part_of(b: &Buffer, [first, last]: [u32; 2]) -> Buffer {
    Buffer { offset: b.offset + u64::from(first), size: u64::from(last - first), ..b.clone() }
}

/// One subresource of a texture.
struct Side<'a> {
    texture: &'a Texture,
    subresource: u32,
    mip: u32,
    layer: u32,
    lies: Lies,
}

enum Lies {
    Picture(Picture),
    Rows(Place),
}

impl<'a> Side<'a> {
    fn of(texture: &'a Texture, subresource: u32) -> Option<Side<'a>> {
        let d = &texture.desc;
        let now = (subresource < d.subresources()).then(|| texture.now())?;
        let lies = now.picture.map(Lies::Picture).or(now.place.map(Lies::Rows))?;
        Some(Side { texture, subresource, mip: subresource % d.mips, layer: subresource / d.mips, lies })
    }

    /// All of it, or `asked` if that is there and made of whole blocks. The
    /// last block of a small mip may be named whole.
    fn region(&self, asked: Option<Region>) -> Option<Region> {
        let size = self.texture.desc.size(self.mip);
        let Some(mut asked) = asked else { return Some(size.map(|s| [0, s])) };
        let block = self.texture.shape.block;
        for (i, ([first, last], size)) in asked.iter_mut().zip(size).enumerate() {
            let block = if i < 2 { block } else { 1 };
            if *last > size && *last == size.next_multiple_of(block) {
                *last = size;
            }
            if first >= last || *last > size || !first.is_multiple_of(block) || !last.is_multiple_of(block) && *last != size {
                return None;
            }
        }
        Some(asked)
    }

    fn part(&self, picture: &Picture, plane: u8) -> Part {
        Part { texture: picture.texture.clone(), mip: self.mip, layer: self.layer, plane }
    }

    fn planes(&self) -> u8 {
        self.texture.shape.planes as u8
    }

    /// Where a plane of a staging texture lies, and the bytes of its texels.
    fn rows(&self, plane: u8) -> Option<(Rows, u32)> {
        let linear = self.texture.linear.as_ref()?;
        Some(match &linear.planes {
            Some(planes) => (planes[usize::from(plane)][self.subresource as usize], [4, 1][usize::from(plane)]),
            None => (linear.parts[self.subresource as usize], self.texture.shape.bytes),
        })
    }

    /// The bytes from where a region begins in a plane.
    fn from(&self, place: &Place, plane: u8, r: &Region) -> Option<(Buffer, Rows)> {
        let (rows, bytes) = self.rows(plane)?;
        let block = self.texture.shape.block;
        let at = rows.offset + u64::from(r[2][0]) * u64::from(rows.slice) + u64::from(r[1][0] / block) * u64::from(rows.row) + u64::from(r[0][0] / block) * u64::from(bytes);
        Some((Buffer { offset: place.buffer.offset + at, size: place.buffer.size - at, ..place.buffer.clone() }, rows))
    }
}

/// Whether bits of one may become the other's: a family, or blocks and
/// numbers of their size.
fn fits(from: &Texture, to: &Texture) -> bool {
    use opos_d3d_abi::dxgi::*;
    let number = |t: &Texture| matches!(t.desc.format, DXGI_FORMAT_R32G32B32A32_UINT | DXGI_FORMAT_R32G32B32A32_SINT | DXGI_FORMAT_R16G16B16A16_UINT | DXGI_FORMAT_R16G16B16A16_SINT | DXGI_FORMAT_R32G32_UINT | DXGI_FORMAT_R32G32_SINT);
    let turns = |a: &Texture, b: &Texture| a.shape.block == 4 && b.shape.block == 1 && a.shape.bytes == b.shape.bytes && number(b);
    let whole = |t: &Texture, level| t.child.device().level >= level;
    from.shape.family == to.shape.family || whole(from, D3D_FEATURE_LEVEL_10_1) && (turns(from, to) || turns(to, from))
}

impl Recorder {
    /// A copy into memory without barriers of its own: whoever read it in this
    /// list is waited for, and whoever reads it next waits.
    fn fed(&mut self, buffer: &Bytes, place: &Place, copy: impl FnOnce(&mut Recorder)) {
        const READERS: [(u32, Use); 4] = [(D3D11_BIND_CONSTANT_BUFFER, Use::Constant), (D3D11_BIND_VERTEX_BUFFER, Use::Vertex), (D3D11_BIND_INDEX_BUFFER, Use::Index), (D3D11_BIND_SHADER_RESOURCE, Use::Sampled)];
        let readers = || READERS.into_iter().filter(|(bit, _)| buffer.desc.Usage == D3D11_USAGE_DYNAMIC && buffer.desc.BindFlags & bit != 0);
        for (_, to) in readers() {
            self.bytes(&place.buffer, &place.hold, to);
        }
        copy(self);
        for (_, to) in readers() {
            self.bytes(&place.buffer, &place.hold, to);
        }
    }

    /// `asked`: which of the source's bytes or texels, none for all.
    pub fn copy(&mut self, state: &mut State, (to, to_sub): (&Resource, u32), at: [u32; 3], (from, from_sub): (&Resource, u32), asked: Option<Region>) {
        self.predicated(state);
        match (to, from) {
            (Resource::Buffer(to), Resource::Buffer(from)) if to_sub == 0 && from_sub == 0 => {
                let r = asked.map_or([0, from.desc.ByteWidth], |r| r[0]);
                let Some([to_bytes, ..]) = moved(&[r; 3], at) else { return };
                if r[0] < r[1] && r[1] <= from.desc.ByteWidth && to_bytes[1] <= to.desc.ByteWidth && asked.is_none_or(|r| r[1][0] < r[1][1] && r[2][0] < r[2][1]) {
                    self.copy_bytes(state, to, to_bytes, from, r);
                }
            }
            (Resource::Texture(to), Resource::Texture(from)) => _ = self.copy_texels(to, to_sub, at, from, from_sub, asked),
            _ => {}
        }
    }

    /// CopyResource: two resources of one shape.
    pub fn copy_all(&mut self, state: &mut State, to: &Resource, from: &Resource) {
        let count = match (to, from) {
            (Resource::Buffer(a), Resource::Buffer(b)) if a.desc.ByteWidth == b.desc.ByteWidth => 1,
            (Resource::Texture(a), Resource::Texture(b)) => {
                let shape = |t: &Texture| (t.desc.size(0).map(|s| s.div_ceil(t.shape.block)), t.desc.mips, t.desc.layers);
                if shape(a) == shape(b) { a.desc.subresources() } else { 0 }
            }
            _ => 0,
        };
        for subresource in (0..count).filter(|_| !to.is(from)) {
            self.copy(state, (to, subresource), [0; 3], (from, subresource), None);
        }
    }

    fn copy_bytes(&mut self, state: &mut State, to: &Held<Bytes>, to_bytes: [u32; 2], from: &Held<Bytes>, bytes: [u32; 2]) {
        let Ok(to_place) = self.own(state, to) else { return };
        let (_, from_place) = from.now();
        self.uses(&from_place.hold);
        self.uses(&to_place.hold);
        self.fed(to, &to_place, |rec| {
            let (blit, list, tracker) = rec.copies();
            _ = blit.move_bytes(list, tracker, &part_of(&from_place.buffer, bytes), &part_of(&to_place.buffer, to_bytes));
        });
        // Constants may have been copied for a shader that wants more of them.
        state.moved(to.desc.BindFlags & D3D11_BIND_CONSTANT_BUFFER);
    }

    fn copy_texels(&mut self, to: &Texture, to_sub: u32, at: [u32; 3], from: &Texture, from_sub: u32, asked: Option<Region>) -> Option<()> {
        let (to, from) = (Side::of(to, to_sub)?, Side::of(from, from_sub)?);
        let samples = [&from, &to].map(|s| s.texture.desc.samples);
        if !fits(from.texture, to.texture) || samples[0] != samples[1] {
            return None;
        }
        let r = from.region(asked)?;
        let whole = asked.is_none() || r.iter().zip(from.texture.desc.size(from.mip)).all(|(r, size)| *r == [0, size]);
        // Samples, and depth with stencil, only go whole.
        let depth = from.texture.desc.bind & D3D11_BIND_DEPTH_STENCIL != 0 || to.texture.desc.bind & D3D11_BIND_DEPTH_STENCIL != 0;
        if (samples[0] > 1 || depth) && !(whole && at == [0; 3] && from.texture.desc.size(from.mip) == to.texture.desc.size(to.mip)) {
            return None;
        }
        // In texels of the target: a block becomes one, or one a block.
        let (block, to_block) = (from.texture.shape.block, to.texture.shape.block);
        let mut there = moved(&if block == to_block { r } else { [0, 1, 2].map(|i| if i < 2 { r[i].map(|v| v.div_ceil(block) * to_block) } else { r[i] }) }, at)?;
        let size = to.texture.desc.size(to.mip);
        for (i, range) in there.iter_mut().enumerate().take(2) {
            // The last block of a small mip is only partly there.
            if range[1] > size[i] && range[1] <= size[i].next_multiple_of(to_block) {
                range[1] = size[i];
            } else if !range[1].is_multiple_of(to_block) && range[1] != size[i] {
                range[1] = range[1].next_multiple_of(to_block).min(size[i]);
            }
        }
        let there = to.region(Some(there))?;
        match (&from.lies, &to.lies) {
            (Lies::Picture(a), Lies::Picture(b)) => {
                self.uses(&a.hold);
                self.uses(&b.hold);
                for plane in 0..from.planes() {
                    let (blit, list, tracker) = self.copies();
                    _ = blit.copy(list, tracker, &from.part(a, plane), area(&r), &to.part(b, plane), at);
                }
            }
            (Lies::Picture(a), Lies::Rows(b)) => {
                self.interrupt();
                self.picture(a, [from.mip, 1], [from.layer, 1], Use::CopyFrom);
                self.bytes(&b.buffer, &b.hold, Use::CopyTo);
                for plane in 0..from.planes() {
                    let (buffer, rows) = to.from(b, plane, &there)?;
                    self.push(Command::Download { from: from.part(a, plane), area: area(&r), to: buffer, row: rows.row, slice: rows.slice });
                }
            }
            (Lies::Rows(a), Lies::Picture(b)) => {
                self.interrupt();
                self.bytes(&a.buffer, &a.hold, Use::CopyFrom);
                self.picture(b, [to.mip, 1], [to.layer, 1], Use::CopyTo);
                for plane in 0..to.planes() {
                    let (buffer, rows) = from.from(a, plane, &r)?;
                    self.push(Command::Upload { from: buffer, row: rows.row, slice: rows.slice, to: to.part(b, plane), area: area(&there) });
                }
            }
            (Lies::Rows(a), Lies::Rows(b)) => {
                self.uses(&a.hold);
                self.uses(&b.hold);
                for plane in 0..from.planes() {
                    self.rows(from.from(a, plane, &r)?, to.from(b, plane, &there)?, units(&r, block), from.rows(plane)?.1);
                }
            }
        }
        Some(())
    }

    /// Between two buffers that hold texels of `bytes` bytes, or blocks.
    fn rows(&mut self, (from, rows): (Buffer, Rows), (to, to_rows): (Buffer, Rows), [width, height, depth]: [u32; 3], bytes: u32) {
        let (blit, list, tracker) = self.copies();
        for (z, y) in every(depth, height) {
            let row = |b: &Buffer, r: &Rows| Buffer { offset: b.offset + u64::from(z) * u64::from(r.slice) + u64::from(y) * u64::from(r.row), size: u64::from(width * bytes), ..b.clone() };
            _ = blit.move_bytes(list, tracker, &row(&from, &rows), &row(&to, &to_rows));
        }
    }

    /// New contents of a subresource, or of a region of it.
    pub fn update(&mut self, state: &mut State, to: &Resource, subresource: u32, asked: Option<Region>, new: &Laid) {
        self.predicated(state);
        let to = match to {
            Resource::Buffer(to) => to,
            Resource::Texture(to) => return self.upload(to, subresource, asked, &new.place, new.rows),
        };
        let whole = new.place.buffer.size == u64::from(to.desc.ByteWidth);
        if whole && to.desc.BindFlags == D3D11_BIND_CONSTANT_BUFFER && !self.playing && state.predicate.is_none() {
            // Programs do this before each draw: other memory needs no barrier.
            to.moved(new.place.clone());
        } else {
            let Ok(place) = self.own(state, to) else { return };
            let range = asked.map_or([0, to.desc.ByteWidth], |r| r[0]);
            self.uses(&new.place.hold);
            self.uses(&place.hold);
            self.fed(to, &place, |rec| {
                let (blit, list, tracker) = rec.copies();
                _ = blit.move_bytes(list, tracker, &new.place.buffer, &part_of(&place.buffer, range));
            });
        }
        state.moved(to.desc.BindFlags & D3D11_BIND_CONSTANT_BUFFER);
    }

    /// What a program wrote into a dynamic texture.
    pub fn write(&mut self, to: &Texture, subresource: u32, from: &Place, rows: Rows) {
        self.unconditional();
        self.upload(to, subresource, None, from, rows);
    }

    /// Texels that lie in `from` as `rows` says into a part of a texture.
    fn upload(&mut self, to: &Texture, subresource: u32, asked: Option<Region>, from: &Place, rows: Rows) {
        let Some(side) = Side::of(to, subresource) else { return };
        let Some(r) = side.region(asked) else { return };
        self.uses(&from.hold);
        let bytes = Buffer { offset: from.buffer.offset + rows.offset, size: from.buffer.size - rows.offset, ..from.buffer.clone() };
        let planes = if side.planes() == 2 { self.apart(&bytes, rows, &r, to.shape.bytes) } else { Some(alloc::vec![(bytes, rows)]) };
        let Some(planes) = planes else { return };
        match &side.lies {
            Lies::Picture(picture) => {
                self.interrupt();
                self.picture(picture, [side.mip, 1], [side.layer, 1], Use::CopyTo);
                for (plane, (from, rows)) in planes.into_iter().enumerate() {
                    self.push(Command::Upload { from, row: rows.row, slice: rows.slice, to: side.part(picture, plane as u8), area: area(&r) });
                }
            }
            Lies::Rows(place) => {
                self.uses(&place.hold);
                for (plane, from) in planes.into_iter().enumerate() {
                    let (Some(target), Some((_, texel))) = (side.from(place, plane as u8, &r), side.rows(plane as u8)) else { return };
                    self.rows(from, target, units(&r, to.shape.block), texel);
                }
            }
        }
    }

    /// Texels of depth with stencil as the two planes that the layer copies.
    fn apart(&mut self, from: &Buffer, rows: Rows, r: &Region, texel: u32) -> Option<Vec<(Buffer, Rows)>> {
        let [width, height] = [0, 1].map(|i| r[i][1] - r[i][0]);
        let mut planes = Vec::new();
        for bytes in [4, 1] {
            let slice = self.ring.take(u64::from(width * height * bytes), 256).ok()?;
            planes.push((slice.buffer, Rows { offset: 0, row: width * bytes, slice: width * height * bytes }));
        }
        for y in 0..height as usize {
            // SAFETY: rows of these three buffers; the two are new.
            unsafe {
                let row = |b: &Buffer, row: u32, bytes: u32| (pointer(b).add(y * row as usize), (width * bytes) as usize);
                let (from, size) = row(from, rows.row, texel);
                let [(depth, wide), (stencil, narrow)] = [(0, 4), (1, 1)].map(|(i, bytes)| row(&planes[i].0, planes[i].1.row, bytes));
                split(core::slice::from_raw_parts(from, size), texel, core::slice::from_raw_parts_mut(depth, wide), core::slice::from_raw_parts_mut(stencil, narrow));
            }
        }
        Some(planes)
    }

    /// Writes a view's hidden counter.
    pub fn count(&mut self, view: &AccessView, value: u32) {
        let Some(counter) = &view.counter else { return };
        self.unconditional();
        self.interrupt();
        self.bytes(&counter.buffer, &counter.hold, Use::CopyTo);
        self.push(Command::FillBuffer { to: counter.buffer.clone(), value });
    }

    /// The hidden counter into a buffer.
    pub fn copy_count(&mut self, state: &mut State, to: &Held<Bytes>, at: u32, view: &AccessView) {
        let there = at.is_multiple_of(4) && u64::from(at) + 4 <= u64::from(to.desc.ByteWidth);
        let Some(counter) = view.counter.as_ref().filter(|_| there) else { return };
        self.predicated(state);
        let Ok(place) = self.own(state, to) else { return };
        self.uses(&place.hold);
        self.uses(&counter.hold);
        self.fed(to, &place, |rec| {
            let (blit, list, tracker) = rec.copies();
            _ = blit.move_bytes(list, tracker, &counter.buffer, &part_of(&place.buffer, [at, at + 4]));
        });
        state.moved(to.desc.BindFlags & D3D11_BIND_CONSTANT_BUFFER);
    }

    /// Samples into one. Whole numbers and other families do nothing.
    pub fn resolve(&mut self, state: &State, (to, to_sub): (&Texture, u32), (from, from_sub): (&Texture, u32), number: u32) -> Option<()> {
        let (to, from) = (Side::of(to, to_sub)?, Side::of(from, from_sub)?);
        let format = opos_d3d_common::format(number)?;
        let family = opos_d3d_common::shape(number)?.family;
        let (Lies::Picture(a), Lies::Picture(b)) = (&from.lies, &to.lies) else { return None };
        let size = from.texture.desc.size(from.mip);
        if family != from.texture.shape.family || family != to.texture.shape.family || size != to.texture.desc.size(to.mip) || super::pipeline::whole(format).contains(&true) {
            return None;
        }
        self.predicated(state);
        self.uses(&a.hold);
        self.uses(&b.hold);
        let (source, target) = (from.part(a, 0), to.part(b, 0));
        let (blit, list, tracker) = self.blits();
        blit.resolve(list, tracker, (&source, [0, 0, size[0], size[1]]), (&target, [0, 0]), format, ResolveHow::Average).ok()
    }
}

/// A program's bytes, taken over while its call lasts.
pub struct Laid {
    pub place: Place,
    pub rows: Rows,
}

impl Laid {
    /// What UpdateSubresource gets; None: the region is not there.
    ///
    /// # Safety
    /// `data` has the region's rows, `row` and `slice` bytes apart.
    pub unsafe fn take(to: &Resource, subresource: u32, asked: Option<Region>, data: *const u8, row: u32, slice: u32) -> Option<Laid> {
        // Bytes of a row, and how many of them.
        let [wide, height, depth] = match to {
            Resource::Buffer(b) => {
                let [first, last] = asked.map_or([0, b.desc.ByteWidth], |r| r[0]);
                let there = subresource == 0 && first < last && last <= b.desc.ByteWidth && asked.is_none_or(|r| r[1][0] < r[1][1] && r[2][0] < r[2][1]);
                there.then(|| [last - first, 1, 1])?
            }
            Resource::Texture(t) => {
                let r = Side::of(t, subresource)?.region(asked)?;
                let [width, height, depth] = units(&r, t.shape.block);
                [width * t.shape.bytes, height, depth]
            }
        };
        let place = to.device().memory.buffer(u64::from(wide) * u64::from(height) * u64::from(depth), false).ok()?;
        for (i, (z, y)) in every(depth, height).enumerate() {
            // SAFETY: the caller's word, and a new place of that size.
            unsafe {
                let from = data.add(z as usize * slice as usize + y as usize * row as usize);
                pointer(&place.buffer).add(i * wide as usize).copy_from_nonoverlapping(from, wide as usize);
            }
        }
        Some(Laid { place, rows: Rows { offset: 0, row: wide, slice: wide * height } })
    }
}

/// Blocks on each side of a region.
fn units(r: &Region, block: u32) -> [u32; 3] {
    [0, 1, 2].map(|i| (r[i][1] - r[i][0]).div_ceil(if i < 2 { block } else { 1 }))
}

fn every(depth: u32, height: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..depth).flat_map(move |z| (0..height).map(move |y| (z, y)))
}

/// Rows of a dynamic texture's Map.
pub fn rows(texture: &Texture, subresource: u32) -> Rows {
    Linear::rows(&texture.desc, &texture.shape, subresource % texture.desc.mips)
}
