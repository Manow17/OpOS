//! What reads textures, and the rest of pixel shader 1.x: there a texture
//! register is a stage of its own, with coordinates, a texture and a sampler
//! of its number.

use crate::code::{Code, Four};
use crate::decode::*;
use crate::ends::{all, sample};
use crate::op::Op;
use crate::state::PixelState;
use crate::translate::{Made, Translator};
use core::array::from_fn;
use core::mem::offset_of;
use opos_gputypes::shader::{self, Bin, Cmp, Lod, Un, Value};
use opos_shader::Builder;

impl Translator<'_> {
    /// Reads by an operand that names a sampler, whose swizzle changes the texel.
    fn read(&mut self, b: &mut Builder, s: &Src, at: Four, lod: Lod) -> Made {
        let v = self.sampled(b, s.number.into(), at, lod);
        from_fn(|i| Some(v[s.component(i)]))
    }

    fn sampled(&mut self, b: &mut Builder, sampler: usize, at: Four, lod: Lod) -> Four {
        let shape = self.facts.textures[sampler].unwrap_or(self.key.shape(sampler as u32));
        let Some(from) = self.textures[sampler] else { return [b.zero(); 4] };
        sample(b, from, shape, self.key.shadow >> sampler & 1 != 0, at, lod)
    }

    /// Texture coordinates of a stage, divided as D3DTTFF_PROJECTED says.
    fn projected(&mut self, b: &mut Builder, stage: usize) -> Four {
        let at: Four = from_fn(|c| self.coordinate(b, stage, c));
        if self.key.projected >> stage & 1 != 0 { at.map(|v| b.bin(Bin::Div, v, at[3])) } else { at }
    }

    /// Two numbers through the stage's bump matrix, added to `to`.
    fn bump(&mut self, b: &mut Builder, stage: usize, to: [Value; 2], by: [Value; 2]) -> [Value; 2] {
        let m = self.state.load(b, offset_of!(PixelState, bump) + 16 * stage, 4);
        from_fn(|c| {
            let v = b.mad(by[0], m[c], to[c]);
            b.mad(by[1], m[2 + c], v)
        })
    }

    /// The rows of a matrix of texture coordinates times a vector: `rows` of
    /// them, the last that of `stage`.
    fn rows(&mut self, b: &mut Builder, stage: usize, rows: usize, by: &Src) -> [Value; 3] {
        let by = self.src4(b, by);
        from_fn(|r| {
            if r >= rows {
                return b.zero();
            }
            let row: Four = from_fn(|c| self.coordinate(b, stage + 1 + r - rows, c));
            b.dot(&row[..3], &by[..3])
        })
    }

    pub fn texture(&mut self, b: &mut Builder, i: &Inst, d: &Dst) -> Made {
        let s = &i.src;
        let model = self.program.model;
        let stage = usize::from(d.number);
        let zero = b.zero();
        let some = |v: Four| v.map(Some);
        match i.op {
            Op::Tex if model >= 0x20 => {
                let mut at = self.src4(b, &s[0]);
                let lod = if i.control == 2 { Lod::Bias(at[3]) } else { Lod::Auto };
                if i.control == 1 {
                    at = at.map(|v| b.bin(Bin::Div, v, at[3]));
                }
                self.read(b, &s[1], at, lod)
            }
            Op::TexLdl => {
                let at = self.src4(b, &s[0]);
                self.read(b, &s[1], at, Lod::Exact(at[3]))
            }
            Op::TexLdd => {
                let at = self.src4(b, &s[0]);
                let [x, y] = [2, 3].map(|n| from_fn(|c| self.src(b, &s[n], c)));
                self.read(b, &s[1], at, Lod::Gradient(x, y))
            }
            Op::Tex if model == 0x14 => {
                let at = self.src4(b, &s[0]);
                some(self.sampled(b, stage, at, Lod::Auto))
            }
            Op::Tex => {
                let at = self.projected(b, stage);
                some(self.sampled(b, stage, at, Lod::Auto))
            }
            Op::TexCoord if model == 0x14 => some(self.src4(b, &s[0])),
            // The reference has 1 in w; the PC's GPU and WARP what came.
            Op::TexCoord => {
                let at: Four = from_fn(|c| self.coordinate(b, stage, c));
                some(at.map(|v| b.saturate(v)))
            }
            Op::TexKill => {
                self.kill(b, d);
                [None; 4]
            }
            Op::TexBem | Op::TexBemL => {
                let by = self.src4(b, &s[0]);
                let at = self.projected(b, stage);
                let [u, v] = self.bump(b, stage, [at[0], at[1]], [by[0], by[1]]);
                let mut color = self.sampled(b, stage, [u, v, at[2], zero], Lod::Auto);
                if i.op == Op::TexBemL {
                    let [scale, offset, ..] = self.state.load(b, offset_of!(PixelState, luminance) + 16 * stage, 2);
                    let light = b.mad(by[2], scale, offset);
                    color = color.map(|v| b.mul(v, light));
                }
                some(color)
            }
            Op::Bem => {
                let (to, by) = (self.src4(b, &s[0]), self.src4(b, &s[1]));
                let [u, v] = self.bump(b, stage, [to[0], to[1]], [by[0], by[1]]);
                [Some(u), Some(v), None, None]
            }
            Op::TexReg2Ar | Op::TexReg2Gb | Op::TexReg2Rgb => {
                let v = self.src4(b, &s[0]);
                let at = match i.op {
                    Op::TexReg2Ar => [v[3], v[0], zero, zero],
                    Op::TexReg2Gb => [v[1], v[2], zero, zero],
                    _ => v,
                };
                some(self.sampled(b, stage, at, Lod::Auto))
            }
            // Their rows are read by the instruction that ends the matrix.
            Op::TexM3x2Pad | Op::TexM3x3Pad => [None; 4],
            Op::TexM3x2Tex => {
                let [u, v, _] = self.rows(b, stage, 2, &s[0]);
                some(self.sampled(b, stage, [u, v, zero, zero], Lod::Auto))
            }
            Op::TexM3x2Depth => {
                let [z, w, _] = self.rows(b, stage, 2, &s[0]);
                self.depth(b, z, w);
                [None; 4]
            }
            Op::TexDepth => {
                let r = Src::plain(d.file, d.number);
                let (z, w) = (self.src(b, &r, 0), self.src(b, &r, 1));
                self.depth(b, z, w);
                [None; 4]
            }
            Op::TexDp3 => all(self.rows(b, stage, 1, &s[0])[0]).map(Some),
            Op::TexDp3Tex => {
                let [u, ..] = self.rows(b, stage, 1, &s[0]);
                some(self.sampled(b, stage, [u, zero, zero, zero], Lod::Auto))
            }
            Op::TexM3x3 => {
                let [x, y, z] = self.rows(b, stage, 3, &s[0]);
                [Some(x), Some(y), Some(z), Some(b.f32(1.0))]
            }
            Op::TexM3x3Tex => {
                let [x, y, z] = self.rows(b, stage, 3, &s[0]);
                some(self.sampled(b, stage, [x, y, z, zero], Lod::Auto))
            }
            Op::TexM3x3Spec | Op::TexM3x3VSpec => {
                let n = self.rows(b, stage, 3, &s[0]);
                let eye: [Value; 3] = if i.op == Op::TexM3x3Spec {
                    from_fn(|c| self.src(b, &s[1], c))
                } else {
                    from_fn(|r| self.coordinate(b, stage + r - 2, 3))
                };
                let [x, y, z] = mirrored(b, n, eye);
                some(self.sampled(b, stage, [x, y, z, zero], Lod::Auto))
            }
            _ => [None; 4],
        }
    }

    /// `texkill`: gone where one of the first three (from model 2 on, of
    /// those named) is below zero.
    fn kill(&mut self, b: &mut Builder, d: &Dst) {
        let model = self.program.model;
        let mask = if model < 0x20 { 7 } else { d.mask };
        let r = Src::plain(d.file, d.number);
        let zero = b.zero();
        let mut gone = b.bool(false);
        for c in (0..4).filter(|c| mask >> c & 1 != 0) {
            let v = if d.file == File::Texture { self.coordinate(b, d.number.into(), c) } else { self.src(b, &r, c) };
            let below = b.cmp(Cmp::Lt, v, zero);
            gone = b.bin(Bin::Or, gone, below);
        }
        b.op(0, shader::Op::Discard(gone));
    }

    /// The pixel's depth is z / w, 1 where w is 0.
    fn depth(&mut self, b: &mut Builder, z: Value, w: Value) {
        let (zero, one) = (b.zero(), b.f32(1.0));
        let none = b.cmp(Cmp::Eq, w, zero);
        let depth = b.bin(Bin::Div, z, w);
        let depth = b.select(none, one, depth);
        let depth = b.saturate(depth);
        self.set_depth(b, depth);
    }
}

/// `eye` thrown back by a surface whose normal is `n`, of any length:
/// 2 (n e / n n) n - e
fn mirrored(b: &mut Builder, n: [Value; 3], eye: [Value; 3]) -> [Value; 3] {
    let (along, square) = (b.dot(&n, &eye), b.dot(&n, &n));
    let over = b.un(Un::Rcp, square);
    let twice = b.mul(along, over);
    let twice = b.add(twice, twice);
    from_fn(|c| {
        let v = b.mul(twice, n[c]);
        b.sub(v, eye[c])
    })
}
