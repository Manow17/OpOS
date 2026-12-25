//! Registers, and where numbers lie in constant buffers and structured ones.

use super::{Binds, Check, Register};
use crate::names::Name;
use crate::report::{Got, Span};
use crate::tree::{Resource, Role, V};
use crate::types::{Kind, NO_END, Scalar, Shape, Ty, Type, Types};
use alloc::vec::Vec;
use opos_gputypes::front::Class;

/// A constant buffer has registers of four words.
const ROW: u32 = 16;

fn up(n: u32, to: u32) -> u32 {
    n.saturating_add(to - 1) / to * to
}

/// How a matrix lies: so many lines of so many numbers.
pub fn lines(rows: u8, columns: u8, row: bool) -> (u32, u32) {
    if row { (rows.into(), columns.into()) } else { (columns.into(), rows.into()) }
}

/// From one line of a matrix, or element of an array, to the next.
fn pitch(bytes: u32) -> u32 {
    up(bytes, ROW)
}

/// From one element of an array in a constant buffer to the next.
pub fn stride(types: &Types, of: Ty) -> u32 {
    pitch(extent(types, of).1)
}

/// From one line of a matrix in a constant buffer to the next.
pub fn line_stride(s: Scalar, numbers: u32) -> u32 {
    pitch(numbers * s.bytes())
}

/// What a value takes in a constant buffer, up to the end of its last number.
pub fn bytes(types: &Types, t: Ty) -> u32 {
    extent(types, t).0
}

/// The same, and what it takes with the room that textures at its end leave free.
fn extent(types: &Types, t: Ty) -> (u32, u32) {
    let one = match types.get(t) {
        Type::Number(s, Shape::Matrix { rows, columns, row }) => {
            let (lines, each) = lines(rows, columns, row);
            (lines - 1) * line_stride(s, each) + each * s.bytes()
        }
        Type::Number(s, shape) => shape.count() as u32 * s.bytes(),
        Type::Array(_, NO_END) => 0,
        Type::Array(of, n) => {
            let (each, room) = extent(types, of);
            let before = pitch(room).saturating_mul(n - 1);
            return (before.saturating_add(each), before.saturating_add(room));
        }
        Type::Struct(_) => {
            let mut p = Packer::default();
            for m in types.members(t) {
                p.place(types, m.ty);
            }
            return (p.end, p.at);
        }
        _ => 0,
    };
    (one, one)
}

/// Puts one value after the other into a constant buffer.
#[derive(Clone, Copy, Default)]
pub struct Packer {
    /// Behind the last one.
    pub at: u32,
    /// Behind the last number.
    end: u32,
    /// What the last number was: those of less precision share no register with others.
    class: u8,
}

/// The first and the last kind of number in a value.
fn ends(types: &Types, t: Ty) -> Option<(Scalar, Scalar)> {
    match types.get(t) {
        Type::Number(s, _) => Some((s, s)),
        Type::Array(of, _) => ends(types, of),
        Type::Struct(_) => {
            let members = types.members(t);
            let first = members.iter().find_map(|m| ends(types, m.ty))?.0;
            Some((first, members.iter().rev().find_map(|m| ends(types, m.ty))?.1))
        }
        _ => None,
    }
}

fn class(s: Scalar) -> u8 {
    match s {
        Scalar::Min16Float | Scalar::Min16Int | Scalar::Min16Uint => 1,
        Scalar::Min10Float => 2,
        Scalar::Min12Int => 3,
        _ => 0,
    }
}

impl Packer {
    /// Where a value of type `t` goes.
    pub fn place(&mut self, types: &Types, t: Ty) -> u32 {
        let Some((first, last)) = ends(types, t) else {
            // Nothing, but all but a texture by itself still begins a register.
            if types.object(t).is_none() {
                self.at = up(self.at, ROW);
            }
            return self.at;
        };
        let (size, room) = extent(types, t);
        let alone = match types.get(t) {
            Type::Number(_, Shape::Matrix { rows, columns, row }) => lines(rows, columns, row).0 > 1,
            Type::Number(..) => false,
            _ => true,
        };
        let mut at = up(self.at, first.bytes());
        if at % ROW != 0 && (alone || at % ROW + size > ROW || class(first) != self.class) {
            at = up(at, ROW);
        }
        (self.at, self.end, self.class) = (at.saturating_add(room), at.saturating_add(size), class(last));
        at
    }
}

/// Size and alignment of a value in a structured buffer, where everything
/// lies as close as it can.
pub fn tight(types: &Types, t: Ty) -> (u32, u32) {
    match types.get(t) {
        Type::Number(s, shape) => (shape.count() as u32 * s.bytes(), s.bytes()),
        Type::Array(of, n) if n != NO_END => {
            let (size, align) = tight(types, of);
            (size.saturating_mul(n), align)
        }
        Type::Struct(_) => {
            let (mut at, mut most) = (0, 4);
            for m in types.members(t) {
                let (size, align) = tight(types, m.ty);
                (at, most) = (up(at, align).saturating_add(size), most.max(align));
            }
            (up(at, most), most)
        }
        _ => (0, 1),
    }
}

/// Where each member of a struct lies in a structured buffer.
pub fn tight_members(types: &Types, t: Ty) -> Vec<u32> {
    let mut at = 0;
    let place = |m: &crate::types::Member| {
        let (size, align) = tight(types, m.ty);
        let here = up(at, align);
        at = here + size;
        here
    };
    types.members(t).iter().map(place).collect()
}

/// Where each member of a struct lies in a constant buffer.
pub fn members(types: &Types, t: Ty) -> Vec<u32> {
    let mut p = Packer::default();
    types.members(t).iter().map(|m| p.place(types, m.ty)).collect()
}

/// `t12`: the letter and the number.
fn split(word: &str) -> Option<(u8, u32)> {
    let (first, rest) = (*word.as_bytes().first()?, word.get(1..)?);
    if !rest.is_empty() && !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((first.to_ascii_lowercase(), if rest.is_empty() { 0 } else { rest.parse().ok()? }))
}

/// `x`, `y`, `z`, `w`: how far into a register, in bytes.
fn component(word: &str) -> Option<u32> {
    let one = |set: &str| (word.len() == 1).then(|| set.find(word)).flatten();
    one("xyzw").or_else(|| one("rgba")).map(|n| n as u32 * 4)
}

impl Check<'_> {
    /// Whether a register is meant for this shader: `register(ps_5_0, t0)`.
    fn meant(&self, r: &Register) -> bool {
        r.profile.is_none_or(|p| {
            let p = self.names.str(p);
            p == self.profile || self.profile.starts_with(p) && self.profile.as_bytes().get(p.len()) == Some(&b'_')
        })
    }

    /// Letter, number and space of `register(t3, space1)`.
    fn register(&mut self, r: &Register) -> Got<(u8, u32, u32)> {
        let word = self.names.text(r.name);
        let Some((letter, number)) = split(&word) else {
            return Err(self.report.error(r.at, 3530, format_args!("register {word} not valid")));
        };
        let more = match r.index {
            None => 0,
            Some(e) => match self.whole(e) {
                Some(n @ 0..=0xffff) => n as u32,
                _ => {
                    let at = self.at(e);
                    return Err(self.report.error(at, 3530, format_args!("register offset must be a literal scalar expression")));
                }
            },
        };
        let space = match r.space {
            None => 0,
            Some(s) => {
                let text = self.names.text(s);
                let number = text.strip_prefix("space").and_then(|n| n.parse::<u32>().ok());
                match number {
                    _ if self.model < (5, 1) => return Err(self.report.error(r.at, 3721, format_args!("space is only supported for shader targets 5.1 and higher"))),
                    Some(n) if n < 0xffff_fff0 => n,
                    _ => return Err(self.report.error(r.at, 3530, format_args!("register space {text} not valid"))),
                }
            }
        };
        Ok((letter, number.saturating_add(more), space))
    }

    /// Whether a register of a texture, buffer or sampler is among them.
    pub fn holds(&self, binds: &Binds) -> bool {
        binds.registers.iter().any(|r| self.meant(r) && split(&self.names.text(r.name)).is_some_and(|n| !matches!(n.0, b'b' | b'c')))
    }

    /// Of a constant buffer.
    pub fn buffer_register(&mut self, _: Span, texture: bool, binds: &Binds) -> Got<Option<(u32, u32)>> {
        let mut found = None;
        for r in binds.registers.iter().filter(|r| self.meant(r)).cloned().collect::<Vec<_>>() {
            match self.register(&r)? {
                (b'b', n, space) if !texture => found = Some((n, space)),
                (b't', n, space) if texture => found = Some((n, space)),
                (b'c', ..) => {}
                _ => {
                    let what = if texture { "expected 't' or 'c' binding" } else { "expected 'b' or 'c' binding" };
                    return Err(self.report.error(r.at, 3530, format_args!("invalid register specification, {what}")));
                }
            }
        }
        Ok(found)
    }

    /// Of a texture, buffer or sampler; the second: an old sampler's texture.
    #[allow(clippy::type_complexity)]
    pub fn resource_registers(&mut self, _: Span, kind: Kind, binds: &Binds) -> Got<(Option<(u32, u32)>, Option<(u32, u32)>)> {
        let own = if kind.is_sampler() { b's' } else if kind.is_access() { b'u' } else { b't' };
        let (mut found, mut texture) = (None, None);
        for r in binds.registers.iter().filter(|r| self.meant(r)).cloned().collect::<Vec<_>>() {
            let (letter, n, space) = self.register(&r)?;
            match letter {
                l if l == own => found = Some((n, space)),
                b't' if kind.is_old_sampler() => texture = Some((n, space)),
                b's' if own == b't' => {}
                _ => {
                    let own = own as char;
                    return Err(self.report.error(r.at, 3530, format_args!("invalid register specification, expected '{own}' binding")));
                }
            }
        }
        Ok((found, texture))
    }

    /// The textures, buffers and samplers of a variable, or in it: those of one
    /// class in a struct have registers one after the other.
    pub fn resources_of(&mut self, v: V, binds: &Binds, coherent: bool) -> Got<()> {
        let (at, ty) = (self.p.var(v).at, self.p.var(v).ty);
        if let Some(o) = self.p.types.object_in(ty) {
            let (register, texture) = self.resource_registers(at, o.kind, binds)?;
            self.p.resources.push(Resource { var: v, register, texture, coherent, parts: Vec::new(), other: None });
            return Ok(());
        }
        let name = self.names.text(self.p.var(v).name);
        if self.model.0 < 5 {
            return Err(self.report.error(at, 3000, format_args!("'{name}': textures, buffers and samplers in structs outside of functions need shader model 5")));
        }
        let mut all = Vec::new();
        self.p.types.objects(ty, 0, &mut all);
        if all.iter().any(|o| matches!(o.1.kind, Kind::ConstantBuffer | Kind::TextureBuffer)) {
            return Err(self.report.error(at, 3000, format_args!("'{name}': constant buffers in structs are not supported")));
        }
        for (class, letter) in [(Class::View, b't'), (Class::Access, b'u'), (Class::Sampler, b's')] {
            let parts: Vec<_> = all.iter().filter(|o| o.1.kind.class() == class).copied().collect();
            if parts.is_empty() {
                continue;
            }
            let (mut register, mut other) = (None, None);
            for r in binds.registers.iter().filter(|r| self.meant(r)).cloned().collect::<Vec<_>>() {
                match self.register(&r)? {
                    (l, n, space) if l == letter => register = Some((n, space)),
                    _ => other = other.or(Some(r.name)),
                }
            }
            self.p.resources.push(Resource { var: v, register, texture: None, coherent, parts, other: other.filter(|_| register.is_none()) });
        }
        Ok(())
    }

    /// `packoffset(c2.y)`, or `register(c2)` outside of a buffer.
    pub fn offset_of(&mut self, v: V, binds: &Binds) -> Got<()> {
        let mut found: Option<(u32, Name, Option<Name>, Span)> = None;
        if let Some((name, part, at)) = binds.offset {
            let word = self.names.text(name);
            match split(&word) {
                Some((b'c', n)) => found = Some((n, name, part.map(|p| p.0), at)),
                _ => {
                    self.report.error(at, 3541, format_args!("invalid packoffset location '{word}'"));
                    return Err(self.report.error(at, 3530, format_args!("register {word} not valid")));
                }
            }
        }
        for r in binds.registers.iter().filter(|r| self.meant(r)).cloned().collect::<Vec<_>>() {
            if let (b'c', n, _) = self.register(&r)? {
                found = Some((n, r.name, None, r.at));
            }
        }
        let Some((register, name, part, at)) = found else { return Ok(()) };
        let part_text = part.map(|p| self.names.text(p));
        let more = part_text.as_ref().map_or(Some(0), |p| component(p));
        let ty = self.p.var(v).ty;
        // It has to lie as it would by itself.
        let good = more.filter(|&m| {
            let mut p = Packer { at: m, end: 0, class: ends(&self.p.types, ty).map_or(0, |e| class(e.0)) };
            register < 1 << 20 && p.place(&self.p.types, ty) == m
        });
        let Some(more) = good else {
            let (word, dot) = (self.names.text(name), if part.is_some() { "." } else { "" });
            let part = part_text.unwrap_or_default();
            return Err(self.report.error(at, 3530, format_args!("register or offset bind {word}{dot}{part} not valid")));
        };
        if let Role::Constant { offset, .. } = &mut self.p.vars[v.0 as usize].role {
            *offset = register * ROW + more;
        }
        Ok(())
    }

    fn offset(&self, v: V) -> u32 {
        match self.p.var(v).role {
            Role::Constant { offset, .. } => offset,
            _ => u32::MAX,
        }
    }

    /// Gives every member of buffer `n` its place.
    pub fn lay_out(&mut self, n: u32) {
        if self.p.buffers[n as usize].whole.is_some() {
            return;
        }
        let all = self.p.buffers[n as usize].members.clone();
        // Any register but a buffer's holds a member in its place; one without
        // a number of its own comes behind those before it.
        let (mut fixed, mut free): (Vec<V>, Vec<V>) = all.into_iter().partition(|&v| self.offset(v) != u32::MAX || self.placed.contains(&v));
        if n != 0 && !fixed.is_empty() {
            for &v in &free {
                let at = self.p.var(v).at;
                self.report.error(at, 3530, format_args!("cannot mix packoffset elements with nonpackoffset elements in a cbuffer"));
            }
        }
        let mut p = Packer::default();
        for &v in fixed.iter().chain(&free) {
            let ty = self.p.var(v).ty;
            if self.offset(v) != u32::MAX {
                p = Packer { at: p.at.max(self.offset(v).saturating_add(bytes(&self.p.types, ty))), ..Packer::default() };
                continue;
            }
            let place = p.place(&self.p.types, ty);
            if let Role::Constant { offset, .. } = &mut self.p.vars[v.0 as usize].role {
                *offset = place;
            }
        }
        fixed.retain(|v| matches!(self.p.var(*v).role, Role::Constant { .. }));
        free.retain(|v| matches!(self.p.var(*v).role, Role::Constant { .. }));
        fixed.extend(free);
        let b = &mut self.p.buffers[n as usize];
        (b.bytes, b.members) = (up(p.at, ROW), fixed);
    }
}
