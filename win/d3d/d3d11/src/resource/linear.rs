//! Subresources in a buffer, as a program maps them.

use super::Desc;
use crate::memory::{Picture, Place};
use alloc::vec::Vec;
use opos_d3d_common::{Shape, stored};
use opos_gputypes::Format;

/// Rows without gaps, one after another, as Windows gives them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rows {
    pub offset: u64,
    /// Bytes from row to row (of blocks), and from slice to slice.
    pub row: u32,
    pub slice: u32,
}

/// Where the subresources of a staging texture lie in its buffer, by their
/// numbers (mip + layer * mips).
pub struct Linear {
    pub size: u64,
    /// What Map shows.
    pub parts: Vec<Rows>,
    /// Of formats with depth and stencil in one texel, which the layer copies
    /// one at a time: where each is on its way between `parts` and the GPU.
    pub planes: Option<[Vec<Rows>; 2]>,
}

/// Of each subresource; nothing starts at less than 256 bytes from another.
fn places(desc: &Desc, bytes: u32, block: u32, size: &mut u64) -> Vec<Rows> {
    let subresources = (0..desc.layers).flat_map(|_| 0..desc.mips);
    subresources
        .map(|mip| {
            let [width, height, depth] = desc.size(mip);
            let row = width.div_ceil(block) * bytes;
            let slice = height.div_ceil(block) * row;
            let offset = size.next_multiple_of(256);
            *size = offset + u64::from(slice) * u64::from(depth);
            Rows { offset, row, slice }
        })
        .collect()
}

impl Linear {
    pub fn new(desc: &Desc, shape: &Shape) -> Linear {
        let mut size = 0;
        let parts = places(desc, shape.bytes, shape.block, &mut size);
        let planes = (shape.planes == 2).then(|| {
            // Depth is 4 bytes in both formats, stencil one.
            debug_assert!(matches!(stored(desc.format, true), Some(Format::D24UnormS8 | Format::D32FloatS8)));
            [4, 1].map(|bytes| places(desc, bytes, 1, &mut size))
        });
        Linear { size: size.max(1), parts, planes }
    }

    /// One mip as rows without gaps, wherever they lie: of initial data, and of
    /// a dynamic texture's Map.
    pub fn rows(desc: &Desc, shape: &Shape, mip: u32) -> Rows {
        let [width, height, _] = desc.size(mip);
        let row = width.div_ceil(shape.block) * shape.bytes;
        Rows { offset: 0, row, slice: height.div_ceil(shape.block) * row }
    }
}

/// First contents on their way into a picture.
pub struct Upload {
    pub from: Place,
    pub to: Picture,
    /// The plane, the subresource's number, and where it lies in `from`.
    pub parts: Vec<(u8, u32, Rows)>,
}
