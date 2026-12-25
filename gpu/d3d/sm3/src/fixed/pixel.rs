//! The texture stages: each combines what came before with a texture and the
//! vertices' colours, for red, green and blue and for alpha.

use super::key::looks;
use super::*;
use crate::bind::{self, Numbers, Texture};
use crate::code::{Code, Four};
use crate::decode::Shape;
use crate::device::{ta, top};
use crate::ends::{COLORS, COORDINATES, Inputs, all, sample};
use crate::state::PixelState;
use crate::{Linked, Reason};
use core::array::from_fn;
use core::mem::offset_of;
use core::ops::Range;
use opos_gputypes::front::{Places, Refused};
use opos_gputypes::shader::{Bin, Lod, Stage, Value};
use opos_shader::Builder;

/// Writes the pixel shader that does what these stages say. It reads a
/// [`PixelState`] at b1, and textures and samplers by their stages' numbers.
pub fn fixed_pixel(key: &FixedPixel, places: &Places) -> Result<Linked, Refused> {
    let known = |c: &Combine| c.op <= top::LERP && c.args.iter().all(|a| a & ta::SELECT <= ta::FULL);
    if !key.stages.iter().all(|s| known(&s.color) && known(&s.alpha)) {
        return Err(Reason::Argument.into());
    }
    let mut textures = [None; 8];
    for (n, t) in textures.iter_mut().enumerate().filter(|(n, _)| key.reads(*n)) {
        *t = Some(bind::texture(places, n as u32)?);
    }
    let state = bind::numbers(places, bind::STATE)?;
    let mut b = Builder::new(Stage::Pixel);
    let mut m = Maker { key, state, textures, inputs: Inputs { key: &key.pixel, handed: Vec::new() }, colors: [None; 2], texels: [None; 8], bump: None };
    let color = m.stages(&mut b);
    let color = m.inputs.last(&mut b, &state, color, true);
    for (c, v) in (0..).zip(color) {
        b.output(0, c, None, v);
    }
    Linked::new(b, &m.inputs.handed)
}

struct Maker<'a> {
    key: &'a FixedPixel,
    state: Numbers,
    textures: [Option<Texture>; 8],
    inputs: Inputs<'a>,
    /// What was read already.
    colors: [Option<Four>; 2],
    texels: [Option<Four>; 8],
    /// Which stage's coordinates are moved, how far, and what its texture is
    /// lit by.
    bump: Option<(usize, [Value; 2], Option<Value>)>,
}

/// What a stage finds.
#[derive(Clone, Copy)]
struct Here {
    stage: usize,
    /// None: still the first colour.
    current: Option<Four>,
    temp: Four,
}

impl Maker<'_> {
    /// One of the vertices' two colours.
    fn color(&mut self, b: &mut Builder, n: u8) -> Four {
        if let Some(v) = self.colors[usize::from(n)] {
            return v;
        }
        let v = from_fn(|c| {
            let v = self.inputs.get(b, COLORS + n, semantic(Usage::Color, n), c, false);
            b.saturate(v)
        });
        self.colors[usize::from(n)] = Some(v);
        v
    }

    /// What the texture of a stage has at its coordinates.
    fn texel(&mut self, b: &mut Builder, n: usize) -> Four {
        let zero = b.zero();
        let Some(from) = self.textures.get(n).copied().flatten() else { return [zero, zero, zero, b.f32(1.0)] };
        if let Some(v) = self.texels[n] {
            return v;
        }
        let key = &self.key.pixel;
        let (shape, shadow, projected) = (key.shape(n as u32), key.shadow >> n & 1 != 0, key.projected >> n & 1 != 0);
        let sizes = if shape == Shape::Flat && !shadow { 2 } else { 3 };
        let mut get = |b: &mut Builder, c: usize| self.inputs.get(b, COORDINATES + n as u8, semantic(Usage::TexCoord, n as u8), c, false);
        let mut at: Four = from_fn(|c| if c < sizes { get(b, c) } else { zero });
        if projected {
            let w = get(b, 3);
            for v in &mut at[..sizes] {
                *v = b.bin(Bin::Div, *v, w);
            }
        }
        let bump = self.bump.filter(|bump| bump.0 == n);
        if let Some((_, by, _)) = bump {
            for (v, by) in at.iter_mut().zip(by) {
                *v = b.add(*v, by);
            }
        }
        let mut v = sample(b, from, shape, shadow, at, Lod::Auto);
        if let Some((_, _, Some(light))) = bump {
            for v in &mut v[..3] {
                *v = b.mul(*v, light);
            }
        }
        self.texels[n] = Some(v);
        v
    }

    fn current(&mut self, b: &mut Builder, here: &Here) -> Four {
        here.current.unwrap_or_else(|| self.color(b, 0))
    }

    /// An argument without what its other bits do to it.
    fn argument(&mut self, b: &mut Builder, here: &Here, arg: u8) -> Four {
        match arg & ta::SELECT {
            ta::DIFFUSE => self.color(b, 0),
            ta::CURRENT => self.current(b, here),
            ta::TEXTURE => self.texel(b, here.stage),
            ta::TFACTOR => self.state.load(b, offset_of!(PixelState, factor), 4),
            ta::SPECULAR => self.color(b, 1),
            ta::TEMP => here.temp,
            ta::CONSTANT => self.state.load(b, offset_of!(PixelState, constants) + 16 * here.stage, 4),
            // A texture that is not there, as an alpha.
            _ => all(b.f32(1.0)),
        }
    }

    /// The components `parts` of what an operation makes; the others are 0.
    fn combine(&mut self, b: &mut Builder, here: &Here, how: &Combine, parts: Range<usize>) -> Four {
        let looks = looks(how.op);
        let zero = b.zero();
        let args: [Four; 3] = from_fn(|n| if looks[n] { self.argument(b, here, how.args[n]) } else { [zero; 4] });
        let arg = |b: &mut Builder, n: usize, c: usize| {
            let v = args[n][if how.args[n] & ta::ALPHAREPLICATE != 0 { 3 } else { c }];
            if how.args[n] & ta::COMPLEMENT != 0 { b.rest(v) } else { v }
        };
        if how.op == top::DOTPRODUCT3 {
            let [x, y]: [[Value; 3]; 2] = [1, 2].map(|n| from_fn(|c| {
                let v = arg(b, n, c);
                b.plus(v, -0.5)
            }));
            let v = b.dot(&x, &y);
            let v = b.times(v, 4.0);
            return all(b.saturate(v));
        }
        // What blends the two is the same for all components.
        let by = match how.op {
            top::BLENDDIFFUSEALPHA => Some(self.color(b, 0)[3]),
            top::BLENDTEXTUREALPHA | top::BLENDTEXTUREALPHAPM => Some(self.texel(b, here.stage)[3]),
            top::BLENDFACTORALPHA => Some(self.state.load(b, offset_of!(PixelState, factor), 4)[3]),
            top::BLENDCURRENTALPHA => Some(self.current(b, here)[3]),
            top::MODULATEALPHA_ADDCOLOR | top::MODULATECOLOR_ADDALPHA | top::MODULATEINVALPHA_ADDCOLOR | top::MODULATEINVCOLOR_ADDALPHA => Some(arg(b, 1, 3)),
            _ => None,
        };
        let next = (how.op == top::PREMODULATE).then(|| self.texel(b, here.stage + 1));
        let mut made = [zero; 4];
        for c in parts {
            let [x, y, z] = [1, 2, 0].map(|n| if looks[n] { arg(b, n, c) } else { zero });
            let by = by.unwrap_or(x);
            let v = match how.op {
                top::SELECTARG1 => x,
                top::SELECTARG2 => y,
                top::MODULATE => b.mul(x, y),
                top::MODULATE2X | top::MODULATE4X => {
                    let v = b.mul(x, y);
                    b.times(v, if how.op == top::MODULATE2X { 2.0 } else { 4.0 })
                }
                top::ADD => b.add(x, y),
                top::ADDSIGNED | top::ADDSIGNED2X => {
                    let v = b.add(x, y);
                    let v = b.plus(v, -0.5);
                    if how.op == top::ADDSIGNED { v } else { b.times(v, 2.0) }
                }
                top::SUBTRACT => b.sub(x, y),
                top::ADDSMOOTH | top::BLENDTEXTUREALPHAPM => {
                    let rest = b.rest(by);
                    b.mad(rest, y, x)
                }
                top::BLENDDIFFUSEALPHA | top::BLENDTEXTUREALPHA | top::BLENDFACTORALPHA | top::BLENDCURRENTALPHA => b.mix(by, x, y),
                top::PREMODULATE => next.map_or(x, |t| b.mul(x, t[c])),
                top::MODULATEALPHA_ADDCOLOR => b.mad(by, y, x),
                top::MODULATECOLOR_ADDALPHA => b.mad(x, y, by),
                top::MODULATEINVALPHA_ADDCOLOR => {
                    let rest = b.rest(by);
                    b.mad(rest, y, x)
                }
                top::MODULATEINVCOLOR_ADDALPHA => {
                    let rest = b.rest(x);
                    b.mad(rest, y, by)
                }
                top::MULTIPLYADD => b.mad(x, y, z),
                top::LERP => b.mix(z, x, y),
                _ => x,
            };
            made[c] = b.saturate(v);
        }
        made
    }

    /// A stage that moves the next one's coordinates by its texture.
    fn bumped(&mut self, b: &mut Builder, n: usize, light: bool) {
        // One that is moved itself moves nothing.
        if self.bump.is_some_and(|bump| bump.0 == n) {
            return;
        }
        let by = self.texel(b, n);
        let m = self.state.load(b, offset_of!(PixelState, bump) + 16 * n, 4);
        let to = from_fn(|c| {
            let v = b.mul(by[0], m[c]);
            b.mad(by[1], m[2 + c], v)
        });
        let light = light.then(|| {
            let [scale, offset, ..] = self.state.load(b, offset_of!(PixelState, luminance) + 16 * n, 2);
            let v = b.mad(by[2], scale, offset);
            b.saturate(v)
        });
        self.bump = Some((n + 1, to, light));
    }

    /// All stages, and the second colour on top.
    fn stages(&mut self, b: &mut Builder) -> Four {
        let zero = b.zero();
        let key = self.key;
        let count = key.stages.iter().take_while(|s| s.color.op != 0).count();
        let mut here = Here { stage: 0, current: None, temp: [zero; 4] };
        for (n, s) in key.stages[..count].iter().enumerate() {
            here.stage = n;
            if matches!(s.color.op, top::BUMPENVMAP | top::BUMPENVMAPLUMINANCE) {
                // The last one gives nothing to anybody, not even to the picture.
                if n + 1 == count {
                    return [zero; 4];
                }
                self.bumped(b, n, s.color.op == top::BUMPENVMAPLUMINANCE);
                continue;
            }
            let mut made = self.combine(b, &here, &s.color, 0..3);
            if s.color.op != top::DOTPRODUCT3 {
                let alpha = if s.alpha.op == 0 { self.current(b, &here) } else { self.combine(b, &here, &s.alpha, 3..4) };
                made[3] = alpha[3];
            }
            // The last one's result is the picture's wherever it goes.
            if s.temp && n + 1 < count {
                here.temp = made;
            } else {
                here.current = Some(made);
            }
        }
        let color = self.current(b, &here);
        if !key.specular {
            return color;
        }
        let more = self.color(b, 1);
        from_fn(|c| {
            if c == 3 {
                return color[3];
            }
            let v = b.add(color[c], more[c]);
            b.saturate(v)
        })
    }
}
