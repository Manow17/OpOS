//! Textures and typed buffers: samples, texels, sizes.

use super::super::ins::{Arg, Ins, Reg, Src, To};
use super::super::reflect::input;
use super::{Got, Select};
use crate::Unit;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{Dimension, File, Opcode, Return};
use opos_gputypes::Dimension as Shape;
use opos_gputypes::front::{Class, Kind, Number, Resource};
use opos_shader::{Bound, Inst, Lod, Op, Value};

/// `resinfo` and `sampleinfo` give whole numbers.
const SIZES_WHOLE: u32 = 2 << 11;
const COUNT_WHOLE: u32 = 1 << 11;

/// What kind of resource DXBC calls it.
pub fn dimension(kind: &Kind) -> Dimension {
    match *kind {
        Kind::Texture { dimension, array, samples } => match (dimension, array, samples) {
            (Shape::D1, false, _) => Dimension::Texture1D,
            (Shape::D1, true, _) => Dimension::Texture1DArray,
            (Shape::D2, false, false) => Dimension::Texture2D,
            (Shape::D2, true, false) => Dimension::Texture2DArray,
            (Shape::D2, false, true) => Dimension::Texture2DMs,
            (Shape::D2, true, true) => Dimension::Texture2DMsArray,
            (Shape::D3, ..) => Dimension::Texture3D,
            (Shape::Cube, false, _) => Dimension::Cube,
            (Shape::Cube, true, _) => Dimension::CubeArray,
        },
        Kind::Buffer => Dimension::Buffer,
        Kind::Raw => Dimension::Raw,
        Kind::Structured { .. } => Dimension::Structured,
        Kind::Constants { .. } | Kind::Sampler { .. } => Dimension::Unknown,
    }
}

/// What a view's texels are.
pub fn returns(unit: &Unit, r: &Resource) -> [Return; 4] {
    let named = unit.facts.resources.iter().position(|x| core::ptr::eq(x, r)).and_then(|n| unit.names.get(n));
    match r.number {
        // Its variables may be of any type.
        _ if named.is_some_and(|b| b.kind == input::TABLE_BUFFER) => super::memory::MIXED,
        Number::Unknown => super::memory::MIXED,
        Number::Float => [Return::Float; 4],
        Number::Uint => [Return::Uint; 4],
        Number::Sint => [Return::Sint; 4],
        Number::Unorm => [Return::Unorm; 4],
        Number::Snorm => [Return::Snorm; 4],
        Number::Double => [Return::Double, Return::Continued, Return::Double, Return::Continued],
    }
}

/// A texture's register, its kind, and what its texels are.
struct Texture {
    reg: Reg,
    dimension: Dimension,
    returns: [Return; 4],
    writable: bool,
    /// Bytes of a structure.
    stride: u32,
}

impl Select<'_> {
    fn texture_of(&mut self, b: &Bound) -> Got<Texture> {
        let unit = self.unit;
        let (reg, r): (Reg, &Resource) = self.bound(b)?;
        let stride = if let Kind::Structured { stride } = r.kind { stride } else { 0 };
        Ok(Texture { reg, dimension: dimension(&r.kind), returns: returns(unit, r), writable: r.class == Class::Access, stride })
    }

    fn sampler_of(&mut self, b: &Bound) -> Got<Reg> {
        Ok(self.bound(b)?.0)
    }

    /// Coordinates as DXBC has them: the layer behind the others, then `last`
    /// up to the end.
    fn coordinates(&mut self, d: Dimension, at: &[Value; 4], last: Option<Src>, whole: bool) -> Got<Arg> {
        let n = d.coordinates();
        let mut all = Vec::with_capacity(4);
        for &v in at[..n.min(3)].iter().chain(d.layered().then_some(&at[3])) {
            all.push(if whole { self.src(v)? } else { self.signed(v)? });
        }
        if let Some(last) = last {
            all.resize(4, last);
        }
        Ok(Arg::Four(all))
    }

    /// An instruction that gives a texel, or whatever has four parts.
    fn texel(&mut self, i: &Inst, op: Opcode, t: &Texture, from: impl FnOnce(Arg) -> Vec<Arg>, parts: impl Fn(u32) -> u32) -> Option<&mut Ins> {
        let asked = self.asked(i);
        if asked.is_empty() {
            return None;
        }
        let to = self.results(i, &asked);
        let own = Arg::Each(asked.iter().map(|&k| Src::reg(t.reg, parts(k))).collect());
        let says = self.says();
        let ins = self.ins(op, vec![to], from(own));
        if says && op != Opcode::Lod && op != Opcode::SampleInfo {
            ins.resource = Some((t.dimension, t.stride));
            ins.returns = Some(if t.dimension == Dimension::Raw || t.dimension == Dimension::Structured { super::memory::MIXED } else { t.returns });
        }
        Some(ins)
    }

    fn sample(&mut self, i: &Inst) -> Got<()> {
        use Opcode as O;
        let Op::Sample { view, sampler, at, lod, least, offset, compare } = &i.op else { return Ok(()) };
        let (t, s) = (self.texture_of(view)?, self.sampler_of(sampler)?);
        let at = self.coordinates(t.dimension, at, None, false)?;
        let zero = matches!(lod, Lod::Exact(v) if self.known(*v) == Some(0));
        let op = match (lod, compare, least) {
            (Lod::Auto, None, None) => O::Sample,
            (Lod::Auto, None, Some(_)) => O::SampleClS,
            (Lod::Auto, Some(_), None) => O::SampleC,
            (Lod::Auto, Some(_), Some(_)) => O::SampleCClS,
            (Lod::Bias(_), None, None) => O::SampleB,
            (Lod::Bias(_), None, Some(_)) => O::SampleBClS,
            (Lod::Exact(_), None, None) => O::SampleL,
            (Lod::Exact(_), Some(_), None) if zero => O::SampleCLz,
            (Lod::Gradient(..), None, None) => O::SampleD,
            (Lod::Gradient(..), None, Some(_)) => O::SampleDClS,
            _ => return Err("a sample that DXBC does not have"),
        };
        let mut rest = Vec::new();
        if let Some(c) = compare {
            rest.push(Arg::One(self.signed(*c)?));
        }
        match lod {
            Lod::Bias(v) => rest.push(Arg::One(self.signed(*v)?)),
            Lod::Exact(v) if !zero || compare.is_none() => rest.push(Arg::One(self.signed(*v)?)),
            Lod::Gradient(x, y) => {
                for slope in [x, y] {
                    let all = slope[..t.dimension.coordinates()].iter().map(|&v| self.signed(v)).collect::<Got<Vec<Src>>>()?;
                    rest.push(Arg::Four(all));
                }
            }
            _ => {}
        }
        if let Some(v) = least {
            rest.push(Arg::One(self.signed(*v)?));
        }
        let offset = moved(offset);
        if let Some(ins) = self.texel(i, op, &t, |own| [at, own, Arg::Whole(s)].into_iter().chain(rest).collect(), |k| k) {
            ins.offset = offset;
            if least.is_some() {
                ins.to.push(To::Nowhere);
            }
        }
        Ok(())
    }

    fn gather(&mut self, i: &Inst) -> Got<()> {
        let Op::Gather { view, sampler, at, channel, offset, compare } = &i.op else { return Ok(()) };
        let (t, s) = (self.texture_of(view)?, self.sampler_of(sampler)?);
        let mut from = vec![self.coordinates(t.dimension, at, None, false)?];
        // An instruction's own offset has four bits.
        let far = offset.iter().any(|o| !(-8..8).contains(o));
        if far {
            from.push(Arg::Four(offset[..2].iter().map(|&o| Src::word(i32::from(o) as u32)).collect()));
        }
        let op = match (far, compare) {
            (false, None) => Opcode::Gather4,
            (false, Some(_)) => Opcode::Gather4C,
            (true, None) => Opcode::Gather4Po,
            (true, Some(_)) => Opcode::Gather4PoC,
        };
        let compare = compare.map(|c| self.signed(c)).transpose()?;
        let offset = if far { None } else { moved(offset) };
        let channel = *channel;
        let all = |own| from.into_iter().chain([own, Arg::Channel(s, channel)]).chain(compare.map(Arg::One)).collect();
        if let Some(ins) = self.texel(i, op, &t, all, |k| k) {
            ins.offset = offset;
        }
        Ok(())
    }

    fn fetch(&mut self, i: &Inst, view: &Bound, at: &[Value; 4], lod: Value, sample: Value) -> Got<()> {
        let t = self.texture_of(view)?;
        let many = matches!(t.dimension, Dimension::Texture2DMs | Dimension::Texture2DMsArray);
        let has_mips = !t.writable && !many && t.dimension != Dimension::Buffer;
        let last = if has_mips { Some(self.src(lod)?) } else { None };
        let at = self.coordinates(t.dimension, at, last, true)?;
        let op = if t.writable { Opcode::LdUavTyped } else if many { Opcode::LdMs } else { Opcode::Ld };
        let sample = if many { Some(Arg::One(self.src(sample)?)) } else { None };
        self.texel(i, op, &t, |own| [at, own].into_iter().chain(sample).collect(), |k| k);
        Ok(())
    }

    fn size(&mut self, i: &Inst, view: &Bound, lod: Value) -> Got<()> {
        let t = self.texture_of(view)?;
        let d = t.dimension;
        if matches!(d, Dimension::Buffer | Dimension::Raw | Dimension::Structured) {
            for k in 1..u32::from(i.count) {
                self.put_one(Value(i.first.0 + k), Src::word(0));
            }
            let one = Inst { count: 1, ..i.clone() };
            self.texel(&one, Opcode::BufInfo, &t, |own| vec![own], |k| k);
            return Ok(());
        }
        let lod = self.src(lod)?;
        // Width, height and depth, then the layers; in the form those are third.
        let sizes = d.coordinates().min(if matches!(d, Dimension::Cube | Dimension::CubeArray) { 2 } else { 3 }) as u32;
        let layers = if d.layered() { sizes } else { 2 };
        if let Some(ins) = self.texel(i, Opcode::ResInfo, &t, |own| vec![Arg::One(lod), own], |k| if k == 2 { layers } else if k == 1 && sizes == 1 { 2 } else { k }) {
            ins.controls = SIZES_WHOLE;
        }
        Ok(())
    }

    /// Whether the operation was one of these.
    pub fn texture(&mut self, i: &Inst) -> Got<bool> {
        match &i.op {
            Op::Sample { .. } => self.sample(i)?,
            Op::Gather { .. } => self.gather(i)?,
            Op::Fetch { view, at, lod, sample } => self.fetch(i, view, at, *lod, *sample)?,
            Op::Write { view, at, values } => {
                let t = self.texture_of(view)?;
                let at = self.coordinates(t.dimension, at, None, true)?;
                let values = self.srcs(values)?;
                self.ins(Opcode::StoreUavTyped, vec![To::Reg(t.reg, vec![0, 1, 2, 3])], vec![at, Arg::Each(values)]);
            }
            Op::AtomicTexel { op, view, at, value, compare } => {
                let t = self.texture_of(view)?;
                let at = self.coordinates(t.dimension, at, None, true)?;
                self.change(i, *op, t.reg, at, *value, *compare)?;
            }
            Op::Size { view, lod } => self.size(i, view, *lod)?,
            Op::LodOf { view, sampler, at, slopes: None } => {
                let (t, s) = (self.texture_of(view)?, self.sampler_of(sampler)?);
                let all = at[..t.dimension.coordinates()].iter().map(|&v| self.signed(v)).collect::<Got<Vec<Src>>>()?;
                self.texel(i, Opcode::Lod, &t, |own| vec![Arg::Four(all), own, Arg::Whole(s)], |k| k);
            }
            Op::Samples { view } => {
                let t = match view {
                    Some(v) => self.texture_of(v)?,
                    None => Texture { reg: Reg::new(File::Rasterizer, &[]), dimension: Dimension::Unknown, returns: super::memory::MIXED, writable: false, stride: 0 },
                };
                if let Some(ins) = self.texel(i, Opcode::SampleInfo, &t, |own| vec![own], |k| k) {
                    ins.controls = COUNT_WHOLE;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn moved(offset: &[i8; 3]) -> Option<[i8; 3]> {
    (*offset != [0; 3]).then_some(*offset)
}
