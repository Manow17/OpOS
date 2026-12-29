//! Map: how a program reaches a resource's bytes.
//!
//! * Of a dynamic buffer, DISCARD gives another place if the GPU still uses the
//!   old one; what is bound follows (`State::moved`).
//! * A dynamic texture gives bytes of their own, which Unmap copies into it.
//! * Staging resources are waited for. Depth with stencil is put into one texel
//!   when it is mapped, and taken apart when it is unmapped.
//! * So are default ones that the processor may have. Of a texture it gets no
//!   pointer: its texels go through the device.

use super::copy::rows;
use super::recorder::{Recorder, pointer};
use super::state::State;
use super::{Context, Inner, Work};
use crate::memory::{Hold, Place};
use crate::resource::{Buffer as Bytes, Linear, Resource, Rows, Texture};
use alloc::vec::Vec;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
use opos_d3d_abi::{Held, S_OK};
use opos_d3d_common::{join, split};

/// A texture that is mapped, and has something to do when it no longer is.
pub struct Mapped {
    texture: Held<Texture>,
    subresource: u32,
    then: Then,
}

/// What Unmap does.
enum Then {
    /// Copies these bytes into the texture.
    Write(Place),
    /// Takes the texels of a staging texture apart.
    Split,
}

/// Bytes, and how far rows and slices are apart.
type Shown = (*mut u8, u32, u32);

fn at(place: &Place, r: &Rows) -> Shown {
    // SAFETY: the rows lie inside the place.
    (unsafe { pointer(&place.buffer).add(r.offset as usize) }, r.row, r.slice)
}

fn shown(place: &Place) -> Shown {
    let size = place.buffer.size as u32;
    (pointer(&place.buffer), size, size)
}

/// Between the texels a program sees and the two planes that are copied.
fn planes(t: &Texture, linear: &Linear, place: &Place, subresource: u32, together: bool) {
    let (Some(planes), sub) = (&linear.planes, subresource as usize) else { return };
    let [width, height, _] = t.desc.size(subresource % t.desc.mips);
    let texel = t.shape.bytes;
    for y in 0..height {
        let row = |r: &Rows, bytes: u32| {
            let (from, row, _) = at(place, r);
            // SAFETY: a row of the subresource; the three lie apart, and the
            // GPU is done with them.
            unsafe { core::slice::from_raw_parts_mut(from.add((y * row) as usize), (width * bytes) as usize) }
        };
        let (texels, depth, stencil) = (row(&linear.parts[sub], texel), row(&planes[0][sub], 4), row(&planes[1][sub], 1));
        if together { join(depth, stencil, texel, texels) } else { split(texels, texel, depth, stencil) }
    }
}

/// How a resource that is not dynamic may be mapped.
fn allowed(kind: D3D11_MAP, access: u32, open: bool) -> bool {
    let needs = match kind {
        D3D11_MAP_WRITE_NO_OVERWRITE if open => D3D11_CPU_ACCESS_WRITE,
        D3D11_MAP_READ => D3D11_CPU_ACCESS_READ,
        D3D11_MAP_WRITE => D3D11_CPU_ACCESS_WRITE,
        D3D11_MAP_READ_WRITE => D3D11_CPU_ACCESS_READ | D3D11_CPU_ACCESS_WRITE,
        _ => return false,
    };
    access & needs == needs
}

/// Bytes for all of a subresource, and how they lie.
fn room(t: &Texture, subresource: u32) -> Result<(Place, Rows), i32> {
    let (rows, device) = (rows(t, subresource), t.child.device());
    let size = u64::from(rows.slice) * u64::from(t.desc.size(subresource % t.desc.mips)[2]);
    Ok((device.memory.buffer(size, false).map_err(|e| device.error(e))?, rows))
}

impl Recorder {
    /// Waits until the processor may have what is held.
    fn free(&mut self, hold: &Hold, flags: u32) -> Result<(), i32> {
        let over = self.over(hold.used(), flags & D3D11_MAP_FLAG_DO_NOT_WAIT == 0);
        match (over, self.device.removed()) {
            (_, lost) if lost != S_OK => Err(lost),
            (Ok(true), _) => Ok(()),
            (Ok(false), _) => Err(DXGI_ERROR_WAS_STILL_DRAWING),
            (Err(e), _) => Err(self.device.error(e)),
        }
    }

    /// Bytes for new contents of all of a buffer.
    fn discard(&mut self, state: &mut State, buffer: &Held<Bytes>) -> Result<Place, i32> {
        let (_, place) = buffer.now();
        if !self.busy(&place.hold) && alloc::sync::Arc::strong_count(&place.hold) == 2 {
            return Ok(place); // the buffer has the one, and we the other
        }
        self.passed();
        let new = self.device.memory.buffer(place.buffer.size, false).map_err(|e| self.device.error(e))?;
        buffer.moved(new.clone());
        state.moved(buffer.desc.BindFlags);
        Ok(new)
    }
}

impl Context {
    /// `points`: whether the program wants to know where the bytes are.
    pub fn map(&self, resource: &Resource, subresource: u32, kind: D3D11_MAP, flags: u32, points: bool) -> Result<Shown, i32> {
        let mut entered = self.enter();
        let Inner { state, mapped, work, .. } = &mut *entered.inner;
        let (usage, access, count) = match resource {
            Resource::Buffer(b) => (b.desc.Usage, b.desc.CPUAccessFlags, 1),
            Resource::Texture(t) => (t.desc.usage, t.desc.cpu, t.desc.subresources()),
        };
        let hidden = usage == D3D11_USAGE_DEFAULT && matches!(resource, Resource::Texture(_));
        if points == hidden || subresource >= count || flags & !D3D11_MAP_FLAG_DO_NOT_WAIT != 0 {
            return Err(E_INVALIDARG);
        }
        match (usage, resource) {
            (D3D11_USAGE_DYNAMIC, _) if flags != 0 => Err(E_INVALIDARG),
            (D3D11_USAGE_DYNAMIC, Resource::Texture(t)) if kind == D3D11_MAP_WRITE_DISCARD => {
                let (place, rows) = room(t, subresource)?;
                let shown = at(&place, &rows);
                mapped.push(Mapped { texture: t.clone(), subresource, then: Then::Write(place) });
                Ok(shown)
            }
            (D3D11_USAGE_DYNAMIC, Resource::Buffer(b)) => match (work, kind) {
                (Work::Now(rec), D3D11_MAP_WRITE_DISCARD) => rec.discard(state, b).map(|place| shown(&place)),
                (Work::Now(rec), D3D11_MAP_WRITE_NO_OVERWRITE) => rec.own(state, b).map(|place| shown(&place)),
                (Work::Later(stream), D3D11_MAP_WRITE_DISCARD) => stream.discard(b).map(|place| shown(&place)),
                (Work::Later(stream), D3D11_MAP_WRITE_NO_OVERWRITE) => stream.append(b).map(|place| shown(&place)),
                _ => Err(E_INVALIDARG),
            },
            (D3D11_USAGE_STAGING | D3D11_USAGE_DEFAULT, _) if allowed(kind, access, usage == D3D11_USAGE_DEFAULT) => {
                let Work::Now(rec) = work else { return Err(E_INVALIDARG) };
                match resource {
                    Resource::Buffer(b) => {
                        let (_, place) = b.now();
                        rec.free(&place.hold, flags).map(|()| shown(&place))
                    }
                    Resource::Texture(t) if usage == D3D11_USAGE_DEFAULT => {
                        let place = t.now().picture.ok_or(E_INVALIDARG)?;
                        rec.free(&place.hold, flags).map(|()| (core::ptr::null_mut(), 0, 0))
                    }
                    Resource::Texture(t) => {
                        let (Some(place), Some(linear)) = (t.now().place, &t.linear) else { return Err(E_INVALIDARG) };
                        rec.free(&place.hold, flags)?;
                        if linear.planes.is_some() {
                            planes(t, linear, &place, subresource, true);
                            mapped.push(Mapped { texture: t.clone(), subresource, then: Then::Split });
                        }
                        Ok(at(&place, &linear.parts[subresource as usize]))
                    }
                }
            }
            _ => Err(E_INVALIDARG),
        }
    }

    pub fn unmap(&self, resource: &Resource, subresource: u32) {
        let Resource::Texture(t) = resource else { return };
        let mut entered = self.enter();
        let all: &mut Vec<Mapped> = &mut entered.inner.mapped;
        let Some(found) = all.iter().rposition(|m| core::ptr::eq(&*m.texture, &**t) && m.subresource == subresource) else { return };
        let Mapped { texture, then, .. } = all.swap_remove(found);
        match then {
            Then::Write(place) => {
                let rows = rows(&texture, subresource);
                entered.act(move |_, rec| rec.write(&texture, subresource, &place, rows));
            }
            Then::Split => {
                if let (Some(place), Some(linear)) = (texture.now().place, &texture.linear) {
                    planes(&texture, linear, &place, subresource, false);
                }
            }
        }
    }
}

impl Recorder {
    /// A buffer's bytes, to write some of them. Those that a command list
    /// brought stay as they are, for its next run: the buffer gets others with
    /// the same contents. As nobody but this decides, the GPU never writes
    /// into a list's bytes, and the processor may copy them at any time.
    pub fn own(&mut self, state: &mut State, buffer: &Held<Bytes>) -> Result<Place, i32> {
        let (_, place) = buffer.now();
        if buffer.desc.Usage != D3D11_USAGE_DYNAMIC || alloc::sync::Arc::strong_count(&place.hold) == 2 {
            return Ok(place); // the buffer has the one, and we the other
        }
        let new = self.device.memory.buffer(place.buffer.size, false).map_err(|e| self.device.error(e))?;
        // SAFETY: two places of that size; dynamic buffers are written by the processor.
        unsafe { pointer(&new.buffer).copy_from_nonoverlapping(pointer(&place.buffer), place.buffer.size as usize) };
        buffer.moved(new.clone());
        state.moved(buffer.desc.BindFlags);
        Ok(new)
    }
}
