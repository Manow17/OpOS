//! The software GPU's rasterizer: from vertices in memory to samples in the
//! targets, by the rules of Direct3D 11.3's functional specification. Where
//! that leaves something open, what WARP was measured to do is done here.
//!
//! | Module | What |
//! |---|---|
//! | `fetch` | indices and vertices out of memory; which vertices make a primitive |
//! | `vertex` | one *chunk* of primitives: shades each vertex once, clips, sets up |
//! | `clip` | polygons and lines against the planes that matter |
//! | `setup` | snapping to 1/256 pixel, edges, interpolation planes, depth bias |
//! | `cover` | which samples of an 8x8 block a primitive covers, exactly |
//! | `pixel` | quads: early depth, interpolation, the pixel shader, the output |
//! | `elsewhere` | what a pixel shader asks for while it runs: inputs taken elsewhere |
//! | `depth` | the depth and stencil test of a sample |
//! | `blend` | blending, logic operations, channel masks |
//! | `texel` | formats: the usual ones here, the others by `opos-texture` |
//!
//! [`draw`] works in rounds. A round's chunks run side by side on the crew
//! and sort what they set up into bins of 64x64 pixels; then the bins run
//! side by side, each going through the chunks in order. A pixel belongs to
//! one bin, so the program's order holds for every pixel and the picture
//! does not depend on the number of threads.
//!
//! Choices of this crate, where Direct3D has a state the layer lacks or
//! leaves the answer open:
//!
//! * Lines are one pixel wide by the diamond rule with one sample, and
//!   rectangles 1.4 pixels wide with more (`MultisampleEnable`).
//! * Alpha to coverage turns on the first `round(alpha * samples)` samples,
//!   the same in every pixel.
//! * A cut index restarts lists too, as WARP does.
//! * The position a pixel shader reads is the pixel's centre, also when the
//!   shader runs for each sample; its w is the interpolated w, not 1/w.
//! * A viewport with a border at 2^23 pixels or beyond, which Direct3D
//!   refuses to set, shows nothing. Closer ones are exact.
//! * The coverage a pixel shader reads is the whole pixel's, after the
//!   sample mask, also when the shader runs for each sample.
//! * A primitive's corners 0, 1, 2 are its vertices in the order in which
//!   `fetch` puts them together, the one that gives the flat values first.
//!   A shader that asks a line for corner 2 gets corner 0, as in WARP.
//! * Barycentrics are an input whose corners hold (1, 0, 0), (0, 1, 0) and
//!   (0, 0, 1), also where the primitive is cut. WARP contradicts itself
//!   there: with both kinds in one shader, when it cuts a triangle whose w
//!   is not 1, and for corners with w <= 0 its weights are not of sum 1 or
//!   no numbers. Here they are the mathematically right ones.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod blend;
mod clip;
mod cover;
mod depth;
mod elsewhere;
mod fetch;
mod math;
mod patch;
mod pixel;
mod plan;
mod round;
mod setup;
mod texel;
mod vertex;

use core::sync::atomic::AtomicU32;
use opos_gputypes::backend::Crew;
use opos_gputypes::{Format, GraphicsDesc, ROOT_WORDS, Topology, Viewport};
use opos_shader::run::{Help, Program};

pub use cover::SAMPLES;

/// A target's memory: one mip of `layers` layers. The samples of a pixel lie
/// beside each other.
#[derive(Clone, Copy)]
pub struct Plane {
    pub base: *mut u8,
    pub row: u32,
    pub layer: u64,
    pub layers: u32,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub format: Format,
}

/// A vertex or index buffer.
#[derive(Clone, Copy)]
pub struct Stream {
    pub base: *const u8,
    pub size: u32,
    pub stride: u32,
}

/// One draw with everything it needs.
pub struct Drawing<'a> {
    pub state: &'a GraphicsDesc,
    /// Counts in place of the state's.
    pub topology: Topology,
    pub vertex: &'a dyn Program,
    pub pixel: Option<&'a dyn Program>,
    pub color: [Option<Plane>; 8],
    pub depth: Option<Plane>,
    pub viewports: &'a [Viewport],
    /// One for each viewport; one without shows nothing, as in Direct3D 12.
    pub scissors: &'a [[i32; 4]],
    pub blend: [f32; 4],
    pub stencil: u8,
    pub streams: [Option<Stream>; 32],
    /// 32-bit ones?
    pub indices: Option<(Stream, bool)>,
    pub first: u32,
    pub count: u32,
    pub base: i32,
    pub first_instance: u32,
    pub instances: u32,
    pub root: &'a [u32; ROOT_WORDS],
    pub views: *const u8,
    pub samplers: *const u8,
    pub help: &'a Help,
    /// `Call::stop` of all shaders. Not 0: none begins but the few whose
    /// pixels wait.
    pub stop: &'a AtomicU32,
}

// SAFETY: the pointers are to memory that `draw`'s caller vouches for; the
// bins never write the same pixel from two threads.
unsafe impl Sync for Drawing<'_> {}

/// What a draw did: samples that passed every test, and Direct3D 11's eleven
/// statistics in their order.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Counts {
    pub samples: u64,
    pub statistics: [u64; 11],
}

impl Counts {
    fn add(&mut self, other: &Counts) {
        self.samples += other.samples;
        for (a, b) in self.statistics.iter_mut().zip(other.statistics) {
            *a += b;
        }
    }
}

/// Places in [`Counts::statistics`].
mod stat {
    pub const VERTICES: usize = 0;
    pub const PRIMITIVES: usize = 1;
    pub const VERTEX_RUNS: usize = 2;
    pub const CLIP_IN: usize = 5;
    pub const CLIP_OUT: usize = 6;
    pub const PIXEL_RUNS: usize = 7;
}

/// Draws. Nothing outside the planes is written, whatever the vertices say.
///
/// # Safety
/// The memory named is valid and nobody else writes it.
pub unsafe fn draw(d: &Drawing, crew: &dyn Crew) -> Counts {
    // SAFETY: the caller's promise is passed on.
    unsafe { round::draw(d, crew) }
}
