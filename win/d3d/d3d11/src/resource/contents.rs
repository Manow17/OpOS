//! What a program gives a new buffer or texture to begin with.

use super::{Desc, Linear, Rows, Upload};
use crate::memory::{Memory, Picture, Place};
use alloc::vec::Vec;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::D3D11_SUBRESOURCE_DATA;
use opos_d3d_common::{Shape, stored};
use opos_gputypes::{Dimension, Error, Format};

/// The program's first contents: null, or one for each subresource, each with
/// a pointer.
///
/// # Safety
/// `data` is null or `count` of them.
pub(super) unsafe fn given(data: *const D3D11_SUBRESOURCE_DATA, count: u32) -> Result<Option<Vec<D3D11_SUBRESOURCE_DATA>>, i32> {
    if data.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's word; they need not lie on whole words.
    let all: Vec<_> = (0..count as usize).map(|i| unsafe { data.add(i).read_unaligned() }).collect();
    if all.iter().any(|d| d.pSysMem.is_null()) { Err(E_INVALIDARG) } else { Ok(Some(all)) }
}

/// Whether the rows are as far apart as they must be. A texture's may lie on
/// each other (measured), a volume's not.
pub(super) fn apart(desc: &Desc, shape: &Shape, data: &[D3D11_SUBRESOURCE_DATA]) -> bool {
    (0..desc.mips).cycle().zip(data).all(|(mip, d)| {
        let rows = Linear::rows(desc, shape, mip);
        match desc.dimension {
            Dimension::D1 => true,
            Dimension::D3 => d.SysMemPitch >= rows.row && d.SysMemSlicePitch >= rows.slice,
            _ => d.SysMemPitch != 0,
        }
    })
}

/// Copies a subresource's rows to where `rows` says.
///
/// # Safety
/// `data` has the subresource, `to` has room for it.
unsafe fn copy(to: *mut u8, rows: &Rows, depth: u32, data: &D3D11_SUBRESOURCE_DATA) {
    for z in 0..depth as usize {
        for y in 0..(rows.slice / rows.row) as usize {
            let from = z * data.SysMemSlicePitch as usize + y * data.SysMemPitch as usize;
            let at = rows.offset as usize + z * rows.slice as usize + y * rows.row as usize;
            // SAFETY: the caller's word.
            unsafe { to.add(at).copy_from_nonoverlapping(data.pSysMem.cast::<u8>().add(from), rows.row as usize) };
        }
    }
}

/// Splits rows of texels with depth and stencil into the two that the layer
/// copies.
///
/// # Safety
/// As `copy`, for both.
unsafe fn split(to: *mut u8, planes: [&Rows; 2], size: [u32; 3], texel: usize, data: &D3D11_SUBRESOURCE_DATA) {
    let [depth, stencil] = planes;
    for y in 0..size[1] as usize {
        for x in 0..size[0] as usize {
            // SAFETY: the caller's word. Of 4 bytes, the last is stencil; of 8, the fifth.
            unsafe {
                let from = data.pSysMem.cast::<u8>().add(y * data.SysMemPitch as usize + x * texel);
                let word = from.cast::<u32>().read_unaligned();
                let (word, byte) = if texel == 4 { (word & 0xFF_FFFF, (word >> 24) as u8) } else { (word, from.add(4).read()) };
                to.add(depth.offset as usize + y * depth.row as usize + 4 * x).cast::<u32>().write_unaligned(word);
                to.add(stencil.offset as usize + y * stencil.row as usize + x).write(byte);
            }
        }
    }
}

/// The processor's pointer to a place.
pub(super) fn pointer(place: &Place) -> *mut u8 {
    // SAFETY: the place is in its memory.
    unsafe { place.buffer.memory.cpu.add(place.buffer.offset as usize) }
}

/// Lays the contents out in `to`, which has room for `linear`.
///
/// # Safety
/// `data` has all of its subresources.
pub(super) unsafe fn lay(to: &Place, desc: &Desc, linear: &Linear, data: &[D3D11_SUBRESOURCE_DATA]) {
    for (i, d) in data.iter().enumerate() {
        // SAFETY: the caller's word.
        unsafe { copy(pointer(to), &linear.parts[i], desc.size(i as u32 % desc.mips)[2], d) };
    }
}

/// The contents on their way into a new picture: a buffer that the immediate
/// context copies from.
///
/// # Safety
/// `data` has all of its subresources.
pub(super) unsafe fn upload(memory: &Memory, desc: &Desc, shape: &Shape, to: &Picture, data: &[D3D11_SUBRESOURCE_DATA]) -> Result<Upload, Error> {
    let linear = Linear::new(desc, shape);
    let from = memory.buffer(linear.size, false)?;
    let mut parts = Vec::new();
    match &linear.planes {
        None => {
            // SAFETY: the caller's word.
            unsafe { lay(&from, desc, &linear, data) };
            parts.extend(linear.parts.iter().enumerate().map(|(i, rows)| (0, i as u32, *rows)));
        }
        Some([depth, stencil]) => {
            debug_assert!(matches!(stored(desc.format, true), Some(Format::D24UnormS8 | Format::D32FloatS8)));
            for (i, d) in data.iter().enumerate() {
                // SAFETY: the caller's word.
                unsafe { split(pointer(&from), [&depth[i], &stencil[i]], desc.size(i as u32 % desc.mips), shape.bytes as usize, d) };
                parts.extend([(0, i as u32, depth[i]), (1, i as u32, stencil[i])]);
            }
        }
    }
    Ok(Upload { from, to: to.clone(), parts })
}
