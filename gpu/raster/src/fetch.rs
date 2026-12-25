//! Indices and vertices out of memory, and which of them make a primitive.
//! Whatever lies outside a buffer reads as 0.

use crate::plan::{Fetch, Plan};
use crate::texel;
use alloc::vec::Vec;
use opos_gputypes::Topology;

/// Vertices one after another without a cut between them.
struct Run {
    /// Place of the first in the draw.
    first: u32,
    /// Primitives of the runs before it.
    before: u32,
}

/// The primitives of one instance.
pub struct Assembly {
    topology: Topology,
    runs: Vec<Run>,
    pub primitives: u32,
}

fn primitives(t: Topology, vertices: u32) -> u32 {
    match t {
        Topology::Points => vertices,
        Topology::Lines => vertices / 2,
        Topology::LineStrip => vertices.saturating_sub(1),
        Topology::Triangles => vertices / 3,
        Topology::TriangleStrip | Topology::TriangleFan => vertices.saturating_sub(2),
        _ => unreachable!("a topology for stages that are not there"),
    }
}

impl Assembly {
    /// # Safety
    /// The index buffer is valid.
    pub unsafe fn new(p: &Plan) -> Assembly {
        let (d, topology) = (p.d, p.d.state.topology);
        let mut a = Assembly { topology, runs: Vec::new(), primitives: 0 };
        let mut add = |first: u32, end: u32| {
            let n = primitives(topology, end - first);
            if n > 0 {
                a.runs.push(Run { first, before: a.primitives });
                a.primitives += n;
            }
        };
        let mut first = 0;
        if let (Some((_, wide)), true) = (d.indices, d.state.strip_cut) {
            let cut = if wide { u32::MAX } else { 0xffff };
            for i in 0..d.count {
                // SAFETY: the caller's promise is passed on.
                if unsafe { index(p, i) } == cut {
                    add(first, i);
                    first = i + 1;
                }
            }
        }
        add(first, d.count);
        a
    }

    /// The places of a primitive's vertices in the draw, the one that gives
    /// the flat values first; lines and points use the first two or one.
    pub fn places(&self, primitive: u32) -> [u32; 3] {
        let run = &self.runs[if self.runs.len() == 1 { 0 } else { self.runs.partition_point(|r| r.before <= primitive) - 1 }];
        let (k, f) = (primitive - run.before, run.first);
        match self.topology {
            Topology::Points => [f + k; 3],
            Topology::Lines => [f + k * 2, f + k * 2 + 1, f + k * 2 + 1],
            Topology::LineStrip => [f + k, f + k + 1, f + k + 1],
            Topology::Triangles => [f + k * 3, f + k * 3 + 1, f + k * 3 + 2],
            Topology::TriangleStrip if k & 1 == 0 => [f + k, f + k + 1, f + k + 2],
            Topology::TriangleStrip => [f + k, f + k + 2, f + k + 1],
            Topology::TriangleFan => [f + k + 1, f + k + 2, f],
            _ => unreachable!("a topology for stages that are not there"),
        }
    }
}

/// The index at a place of the draw, before the base is added; without an
/// index buffer the place itself. It is what the shader sees as its vertex.
///
/// # Safety
/// The index buffer is valid.
#[inline]
pub unsafe fn index(p: &Plan, place: u32) -> u32 {
    let Some((stream, wide)) = p.d.indices else { return place };
    let bytes = if wide { 4 } else { 2 };
    let at = (p.d.first as u64 + place as u64) * bytes;
    if at + bytes > stream.size as u64 {
        return 0;
    }
    // SAFETY: inside the buffer.
    unsafe {
        let from = stream.base.add(at as usize);
        if wide { from.cast::<u32>().read_unaligned() } else { from.cast::<u16>().read_unaligned() as u32 }
    }
}

impl Fetch {
    /// The element of vertex `vertex` (as the shader sees it) and instance
    /// `instance` (counted from 0).
    ///
    /// # Safety
    /// The buffer is valid.
    #[inline]
    pub unsafe fn load(&self, p: &Plan, vertex: u32, instance: u32) -> [u32; 4] {
        let row = match self.instances {
            0 if p.d.indices.is_some() => vertex.wrapping_add(p.d.base as u32),
            0 => vertex.wrapping_add(p.d.first),
            n => p.d.first_instance.wrapping_add(instance / n),
        };
        let mut texel = [0u8; 16];
        if let Some(s) = &self.stream {
            let at = row as u64 * s.stride as u64 + self.offset as u64;
            if at + self.bytes as u64 <= s.size as u64 {
                // SAFETY: inside the buffer; no format has more than 16 bytes.
                unsafe { core::ptr::copy_nonoverlapping(s.base.add(at as usize), texel.as_mut_ptr(), self.bytes) };
            }
        }
        if self.bytes == 0 {
            return [0; 4];
        }
        texel::load(self.format, &texel[..self.bytes])
    }
}
