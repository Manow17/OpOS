//! A vertex's colours from the lights and the material.

use super::vertex::{Maker, length};
use super::*;
use crate::code::{Code, Four};
use core::array::from_fn;
use core::mem::offset_of;
use opos_gputypes::shader::{Bin, Cmp, Un, Value};
use opos_shader::Builder;

/// What comes from a light at a vertex.
struct Ray {
    /// Towards the light, of length 1.
    towards: [Value; 3],
    /// How much of it arrives; None: all.
    force: Option<Value>,
}

impl Maker<'_> {
    /// Row `row` of a light.
    fn light(&self, b: &mut Builder, n: usize, row: usize) -> Four {
        self.state.load(b, offset_of!(FixedState, lights) + n * size_of::<LightState>() + row, 4)
    }

    /// A colour of the material: its own at byte `byte`, or the vertex's.
    fn material(&self, b: &mut Builder, from: Source, byte: usize) -> Four {
        match from {
            Source::Material => self.state.load(b, byte, 4),
            Source::Color1 => from_fn(|c| self.read(b, register::DIFFUSE, c)),
            Source::Color2 => from_fn(|c| self.read(b, register::SPECULAR, c)),
        }
    }

    fn ray(&self, b: &mut Builder, n: usize, kind: Kind, at: [Value; 3]) -> Ray {
        let direction = self.light(b, n, offset_of!(LightState, direction));
        let against = [direction[0], direction[1], direction[2]];
        if kind == Kind::Directional {
            return Ray { towards: b.unit(against), force: None };
        }
        let position = self.light(b, n, offset_of!(LightState, position));
        let way: [Value; 3] = from_fn(|c| b.sub(position[c], at[c]));
        let towards = b.unit(way);
        let far = length(b, &way);

        let fall = self.light(b, n, offset_of!(LightState, attenuation));
        let v = b.mad(fall[2], far, fall[1]);
        let v = b.mad(v, far, fall[0]);
        let force = b.un(Un::Rcp, v);
        let (range, zero) = (self.light(b, n, offset_of!(LightState, diffuse))[3], b.zero());
        let near = b.cmp(Cmp::Le, far, range);
        let mut force = b.select(near, force, zero);

        if kind == Kind::Spot {
            let axis = b.unit(against);
            let cosine = b.dot(&towards, &axis);
            let edge = self.light(b, n, offset_of!(LightState, ambient))[3];
            let falloff = self.light(b, n, offset_of!(LightState, specular))[3];
            let into = b.sub(cosine, edge);
            // The PC's GPU and WARP do not stop at 1 in the inner cone.
            let v = b.mul(into, position[3]);
            let v = b.power(v, falloff);
            let v = b.mul(force, v);
            let inside = b.cmp(Cmp::Lt, zero, into);
            force = b.select(inside, v, zero);
        }
        Ray { towards, force: Some(force) }
    }

    /// The two colours; no second one without D3DRS_SPECULARENABLE.
    pub fn lit(&self, b: &mut Builder, l: &Lighting, at: [Value; 3], normal: [Value; 3]) -> (Four, Option<Four>) {
        let (zero, one) = (b.zero(), b.f32(1.0));
        let [red, green, blue, power] = self.state.load(b, offset_of!(FixedState, all), 4);
        let (mut ambient, mut diffuse, mut specular) = ([red, green, blue], [zero; 3], [zero; 3]);
        let viewer = if l.specular && self.key.local {
            let back = at.map(|v| b.un(Un::Neg, v));
            b.unit(back)
        } else {
            [zero, zero, b.f32(-1.0)]
        };

        for (n, kind) in l.lights.into_iter().enumerate().filter(|l| l.1 != Kind::None) {
            let Ray { towards, force } = self.ray(b, n, kind, at);
            let add = |b: &mut Builder, to: &mut [Value; 3], by: Option<Value>, row: usize| {
                let color = self.light(b, n, row);
                for (to, v) in to.iter_mut().zip(color) {
                    let v = by.map_or(v, |by| b.mul(v, by));
                    *to = b.add(*to, v);
                }
            };
            let scaled = |b: &mut Builder, v: Value| force.map_or(v, |f| b.mul(v, f));

            add(b, &mut ambient, force, offset_of!(LightState, ambient));
            let facing = b.dot(&normal, &towards);
            let faces = b.cmp(Cmp::Lt, zero, facing);
            let v = scaled(b, facing);
            let v = b.select(faces, v, zero);
            add(b, &mut diffuse, Some(v), offset_of!(LightState, diffuse));
            if l.specular {
                let half: [Value; 3] = from_fn(|c| b.add(towards[c], viewer[c]));
                let half = b.unit(half);
                let shine = b.dot(&normal, &half);
                let shines = b.cmp(Cmp::Lt, zero, shine);
                let both = b.bin(Bin::And, faces, shines);
                let v = b.power(shine, power);
                let v = scaled(b, v);
                let v = b.select(both, v, zero);
                add(b, &mut specular, Some(v), offset_of!(LightState, specular));
            }
        }

        let own = |b: &mut Builder, from: Source, byte: usize| self.material(b, from, byte);
        let by_ambient = own(b, l.from.ambient, offset_of!(FixedState, ambient));
        let by_diffuse = own(b, l.from.diffuse, offset_of!(FixedState, diffuse));
        let emissive = own(b, l.from.emissive, offset_of!(FixedState, emissive));
        let first = from_fn(|c| {
            let v = if c == 3 {
                by_diffuse[3]
            } else {
                let v = b.mul(by_ambient[c], ambient[c]);
                let v = b.mad(by_diffuse[c], diffuse[c], v);
                b.add(v, emissive[c])
            };
            b.saturate(v)
        });
        let second = l.specular.then(|| {
            let by = own(b, l.from.specular, offset_of!(FixedState, specular));
            from_fn(|c| {
                let v = b.mul(by[c], if c == 3 { one } else { specular[c] });
                b.saturate(v)
            })
        });
        (first, second)
    }
}
