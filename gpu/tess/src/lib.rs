//! `opos-tess`: the tessellator of Direct3D 11 and 12. ARCHITECTURE.md, "The
//! tessellator". It cuts a patch into points, lines or triangles by the factors
//! of a hull shader, with the points and the order of primitives of WARP,
//! Windows's software GPU. Written from the text of Direct3D 11's functional
//! specification and from what WARP streams out (`windows/judge.cpp`).
//!
//! All places are whole numbers of 65536ths until the end. A patch is a frame
//! of points on its border, whose sides follow the factors of the edges, around
//! smaller frames, which follow the factors of the inside:
//!
//! * `factor`: from a factor to the places it cuts a line of length 1 at;
//! * `ring`: the numbers of the points along a frame's sides;
//! * `stitch`: the triangles between a frame and the next;
//! * `triangle`, `quad`: the points, the frames and the middle of each domain.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod factor;
mod quad;
mod ring;
mod stitch;
mod triangle;

use alloc::vec::Vec;

use factor::{Factor, ONE, Places};
use opos_gputypes::shader::{Domain, Partition, Tess, TessOutput};

/// A patch cut up: points in the domain, and the primitives between them.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Cut {
    pub points: Vec<[f32; 2]>,
    /// 1, 2 or 3 a primitive.
    pub indices: Vec<u32>,
}

/// Cuts a patch by the factors as the hull shader gave them: the same points in
/// the same order as WARP. An edge of 0 or less, or no number, gives nothing;
/// the inside may be anything. Nobody holds factors to `maxtessfactor`; above
/// 64 they count as 64. `into` keeps its memory.
///
/// The edges, as in Direct3D: of a line the number of lines, then of pieces of
/// each; of a triangle those where u, v and w are 0; of a quad those where u is
/// 0, v is 0, u is 1, v is 1. The insides: along u, then v; a triangle has one.
///
/// Lines cannot be cut into triangles nor areas into lines (Direct3D refuses
/// such hull shaders): these give points without primitives.
pub fn cut(domain: Domain, tess: &Tess, edges: [f32; 4], inside: [f32; 2], into: &mut Cut) {
    into.points.clear();
    into.indices.clear();
    let used = match domain {
        Domain::Line => 2,
        Domain::Triangle => 3,
        Domain::Quad => 4,
    };
    if !edges[..used].iter().all(|&edge| edge > 0.0) {
        return;
    }
    let mut out = Out { cut: into, output: tess.output };
    match domain {
        Domain::Line => lines(tess.partition, edges, &mut out),
        Domain::Triangle => triangle::cut(tess.partition, [edges[0], edges[1], edges[2]], inside[0], &mut out),
        Domain::Quad => quad::cut(tess.partition, edges, inside, &mut out),
    }
    if tess.output == TessOutput::Point {
        into.indices.extend(0..into.points.len() as u32);
    }
}

/// Lines along u, one below the other; none where v is 1.
fn lines(partition: Partition, [density, detail, ..]: [f32; 4], out: &mut Out) {
    let rows = Places::new(Partition::Whole, Factor::new(Partition::Whole, density));
    let along = Places::new(partition, Factor::new(partition, detail));
    let (rows, along) = (rows.all(), along.all());
    out.reserve((rows.len() - 1) * along.len(), 0);
    for &v in &rows[..rows.len() - 1] {
        let first = out.count();
        along.iter().for_each(|&u| out.point(u, v));
        if out.output == TessOutput::Line {
            out.cut.indices.extend((first..out.count() - 1).flat_map(|at| [at, at + 1]));
        }
    }
}

/// Where points and triangles go.
struct Out<'a> {
    cut: &'a mut Cut,
    output: TessOutput,
}

impl Out<'_> {
    fn reserve(&mut self, points: usize, triangles: usize) {
        self.cut.points.reserve(points);
        if matches!(self.output, TessOutput::Clockwise | TessOutput::CounterClockwise) {
            self.cut.indices.reserve(triangles * 3);
        }
    }

    fn count(&self) -> u32 {
        self.cut.points.len() as u32
    }

    fn point(&mut self, u: u32, v: u32) {
        self.cut.points.push([u as f32 / ONE as f32, v as f32 / ONE as f32]);
    }

    /// `corners` run clockwise.
    #[inline]
    fn triangle(&mut self, [a, b, c]: [u32; 3]) {
        match self.output {
            TessOutput::Clockwise => self.cut.indices.extend([a, b, c]),
            TessOutput::CounterClockwise => self.cut.indices.extend([a, c, b]),
            TessOutput::Point | TessOutput::Line => {}
        }
    }
}
