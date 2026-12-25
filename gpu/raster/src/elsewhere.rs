//! What a pixel shader asks for while it runs: an input at another place than
//! its slot says (`Op::InputAt`) and the targets' count of samples
//! (`Op::Samples`). An input at the centre, a sample or the centroid is worked
//! out by the same steps as in `pixel`, so both give the same bits.

use crate::pixel::{Span, centres, weights};
use crate::plan::{At, Plan, way};
use crate::setup::Prim;
use crate::vertex::Chunk;
use opos_shader::run::{Call, LANES, Lanes};

/// Where a quad comes from.
#[derive(Clone, Copy)]
pub struct Place {
    pub chunk: *const Chunk,
    pub prim: *const Prim,
    /// The first pixel's place from the reference pixel.
    pub from: [f32; 2],
    /// Samples of each pixel that the primitive covers.
    pub whole: [u8; 4],
}

impl Place {
    pub const NONE: Place = Place { chunk: core::ptr::null(), prim: core::ptr::null(), from: [0.0; 2], whole: [0; 4] };
}

// SAFETY: the pointers are followed only by the thread that put them there,
// before it is done with the bin; until then nobody changes a chunk.
unsafe impl Send for Place {}

/// What `Call::primitive` points at while a pixel shader runs. The two quads
/// may belong to primitives of different chunks.
pub struct Here<'a> {
    pub plan: &'a Plan<'a>,
    /// Only filled if `Plan::elsewhere` says so.
    pub places: &'a [Place; 2],
}

/// Sixteenths of a pixel from its centre, -8 to 7: what the low four bits say.
fn sixteenths(v: u32) -> f32 {
    ((v << 28) as i32 >> 28) as f32 / 16.0
}

/// `Help::at`.
///
/// # Safety
/// The painter runs the shader, which declares the component and has an
/// `Op::InputAt`; `x` and `y` are lanes or null, `out` is one Lanes.
pub unsafe extern "C" fn at(call: *const Call, slot: u32, component: u32, how: u32, x: *const Lanes, y: *const Lanes, live: u32, out: *mut Lanes) {
    // SAFETY: the painter set `primitive`; the rest is the caller's promise.
    let (here, [x, y]) = unsafe { (&*(*call).primitive.cast::<Here<'_>>(), [x, y].map(|v| v.as_ref().copied().unwrap_or([0; LANES]))) };
    let p = here.plan;
    let Some(io) = p.d.state.pixel.as_ref().and_then(|s| s.inputs.get(slot as usize)) else { return };
    let from = p.from(io, slot as usize, component as usize);
    for (i, place) in here.places.iter().enumerate() {
        let (first, live) = (i * 4, live >> (i * 4) & 15);
        if live == 0 {
            continue;
        }
        // SAFETY: a quad with lanes that live was put there with its place.
        let (chunk, prim) = unsafe { (&*place.chunk, &*place.prim) };
        let values = match (how, way(io.kind)) {
            // A corner of what the program drew, whatever clipping made of it.
            (3, _) => {
                let corners = chunk.corners[prim.source as usize];
                core::array::from_fn(|l| chunk.word(p, corners[x[first + l].min(2) as usize], from))
            }
            (_, None) => [chunk.word(p, prim.flat, from); 4],
            (_, Some((_, perspective))) => {
                let (mut px, mut py) = centres(place.from);
                for l in 0..4 {
                    let (vx, vy) = (x[first + l], y[first + l]);
                    let [sx, sy] = match how {
                        0 => p.spot(At::Centroid, place.whole[l], 0).map_or([0.0; 2], |s| p.sample(s)),
                        1 => p.sample(p.existing(vx)),
                        _ => [vx, vy].map(sixteenths),
                    };
                    px[l] += sx;
                    py[l] += sy;
                }
                Span::new(p, chunk, prim, from).mix(weights(prim, perspective, px, py)).to_bits()
            }
        };
        for l in (0..4).filter(|l| live >> l & 1 != 0) {
            // SAFETY: the caller's promise.
            unsafe { (*out)[first + l] = values[l] };
        }
    }
}

/// `Help::samples`: of the targets; what a texture has the drawing's own knows.
///
/// # Safety
/// The painter runs the shader; `view` is lanes or null, `out` is one Lanes.
pub unsafe extern "C" fn samples(call: *const Call, view: *const Lanes, live: u32, out: *mut Lanes) {
    // SAFETY: the painter set `primitive`; the rest is the caller's promise.
    unsafe {
        let p = (*(*call).primitive.cast::<Here<'_>>()).plan;
        if !view.is_null() {
            return (p.d.help.samples)(call, view, live, out);
        }
        for l in (0..LANES).filter(|l| live >> l & 1 != 0) {
            (*out)[l] = p.target_samples();
        }
    }
}
