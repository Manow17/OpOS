//! Types, and the words before them.

use super::expr::How;
use super::{Parser, TYPES};
use crate::check::Mods;
use crate::names::{Name, kw};
use crate::pre::lex::reach;
use crate::report::{Got, Span};
use crate::token::{Punct, Tok};
use crate::tree::E;
use crate::types::{Kind, Norm, Shape, Ty, Type};
use alloc::vec::Vec;

/// Words before the type of a variable or function.
pub const DECLARED: &[Name] = &[
    kw::STATIC, kw::CONST, kw::UNIFORM, kw::EXTERN, kw::GROUPSHARED, kw::SHARED, kw::VOLATILE, kw::PRECISE, kw::INLINE, kw::EXPORT, kw::GLOBALLYCOHERENT,
    kw::ROW_MAJOR, kw::COLUMN_MAJOR, kw::SNORM, kw::UNORM, kw::UNSIGNED, kw::LINEAR, kw::CENTROID, kw::NOINTERPOLATION, kw::NOPERSPECTIVE, kw::SAMPLE,
];
pub const PASSED: &[Name] = &[
    kw::IN, kw::OUT, kw::INOUT, kw::UNIFORM, kw::CONST, kw::PRECISE, kw::GLOBALLYCOHERENT, kw::ROW_MAJOR, kw::COLUMN_MAJOR, kw::SNORM, kw::UNORM, kw::UNSIGNED,
    kw::LINEAR, kw::CENTROID, kw::NOINTERPOLATION, kw::NOPERSPECTIVE, kw::SAMPLE, kw::POINT, kw::LINE, kw::TRIANGLE, kw::LINEADJ, kw::TRIANGLEADJ,
];
/// In a cast or a typedef.
pub const BARE: &[Name] = &[kw::CONST, kw::ROW_MAJOR, kw::COLUMN_MAJOR, kw::SNORM, kw::UNORM, kw::UNSIGNED];
/// In `< >`.
const HELD: &[Name] = &[kw::SNORM, kw::UNORM, kw::UNSIGNED];

/// What `Kind<...>` takes.
#[derive(PartialEq)]
enum Takes {
    Nothing,
    /// With or without `<float4>`.
    MayHave,
    One,
    /// `<float4, 4>`: the number may be left out.
    Samples,
    Points,
}

fn takes(kind: Kind) -> Takes {
    match kind {
        k if k.is_sampler() || matches!(k, Kind::OldTexture | Kind::ByteAddressBuffer | Kind::RWByteAddressBuffer) => Takes::Nothing,
        k if k.is_multisampled() => Takes::Samples,
        k if k.is_patch() => Takes::Points,
        k if k == Kind::Buffer || k.is_texture() && !k.is_access() => Takes::MayHave,
        _ => Takes::One,
    }
}

impl Parser<'_, '_> {
    /// `vector` and `matrix`: true for the second.
    fn is_shape(&self, name: Name) -> Option<bool> {
        let matrix = match self.check.names.str(name) {
            "vector" | "Vector" | "VECTOR" => false,
            "matrix" | "Matrix" | "MATRIX" => true,
            _ => return None,
        };
        // Only the small ones are taken: the others may be names of variables.
        let free = !self.locals.contains(&name) && matches!(self.peek(), Tok::Name(_) | Tok::Punct(Punct::Less));
        (free || self.reserved.contains(&name)).then_some(matrix)
    }

    fn type_named(&mut self, name: Name) -> Option<Ty> {
        let name = self.meant(name);
        self.check.type_named(name)
    }

    fn kind_named(&mut self, name: Name) -> Option<(Kind, bool)> {
        // Direct3D 9's names for the same.
        let now = match self.check.names.str(name) {
            "texture1D" => "Texture1D",
            "texture2D" => "Texture2D",
            "texture3D" => "Texture3D",
            "textureCUBE" => "TextureCube",
            // Before shader model 5.1 they are names like any other.
            "ConstantBuffer" | "TextureBuffer" if !self.reserved.contains(&name) => return None,
            _ => return self.check.kind_named(name),
        };
        let now = self.check.names.of(now);
        self.check.kind_named(now)
    }

    /// Whether the word that is there is a type, or begins one.
    pub fn is_type(&mut self) -> bool {
        let Some(n) = self.word() else { return false };
        matches!(n, kw::STRUCT | kw::CLASS) || self.is_shape(n).is_some() || self.type_named(n).is_some() || self.kind_named(n).is_some()
    }

    /// Whether a word stands before a type here. Some of them are names too.
    pub fn is_mod(&self, allowed: &[Name]) -> bool {
        self.word().is_some_and(|n| allowed.contains(&n) && (self.reserved.contains(&n) || matches!(self.peek(), Tok::Name(_))))
    }

    pub fn mods(&mut self, allowed: &[Name]) -> Got<Mods> {
        let mut mods = Mods::default();
        while self.is_mod(allowed) {
            let (Some(word), at) = (self.word(), self.at()) else { break };
            if let Some(first) = mods.at(word) {
                return Err(self.error(reach(first, at), 3048, format_args!("duplicate usages specified")));
            }
            mods.words.push((word, at));
            self.bump();
        }
        Ok(mods)
    }

    /// A type with the words before it. `named`: a struct may have a name here.
    pub fn full_type(&mut self, mods: &Mods, named: bool) -> Got<Ty> {
        self.typed(mods, named, false)
    }

    fn typed(&mut self, mods: &Mods, named: bool, strict: bool) -> Got<Ty> {
        // After these only numbers' types may come.
        let strict = strict || mods.words.last().is_some_and(|w| HELD.contains(&w.0));
        let (ty, at) = self.ty(named, strict)?;
        let Some(&(_, first)) = mods.words.first() else { return Ok(ty) };
        let at = reach(first, at);
        if mods.has(kw::ROW_MAJOR) && mods.has(kw::COLUMN_MAJOR) {
            return Err(self.error(at, 3048, format_args!("matrix types cannot be both column_major and row_major")));
        }
        if (mods.has(kw::ROW_MAJOR) || mods.has(kw::COLUMN_MAJOR)) && !self.is_matrix(ty) {
            return Err(self.error(at, 3077, format_args!("non-matrix types cannot be declared 'row_major' or 'column_major'")));
        }
        for (word, text) in [(kw::SNORM, "snorm"), (kw::UNORM, "unorm")] {
            if mods.has(word) && !self.check.p.types.numeric(ty).is_some_and(|(s, _)| s.is_float()) {
                return Err(self.error(at, 3085, format_args!("{text} can not be used with type")));
            }
        }
        self.check.modified(at, ty, mods)
    }

    /// A matrix, or an array of some.
    fn is_matrix(&self, ty: Ty) -> bool {
        let (types, mut ty) = (&self.check.p.types, ty);
        while let Type::Array(of, _) = types.get(ty) {
            ty = of;
        }
        types.numeric(ty).is_some_and(|n| matches!(n.1, Shape::Matrix { .. }))
    }

    /// A type, and where it stands. `strict`: a word that is none is a token
    /// too many, not a name that nobody knows.
    pub fn ty(&mut self, named: bool, strict: bool) -> Got<(Ty, Span)> {
        let (Some(name), at) = (self.word(), self.at()) else { return Err(self.unexpected()) };
        self.types += 1;
        if self.types > TYPES {
            return Err(self.error(at, 3000, format_args!("syntax error: nesting is too deep")));
        }
        let made = if matches!(name, kw::STRUCT | kw::CLASS) {
            let made = self.structure(named)?;
            self.called = None;
            made
        } else if let Some(matrix) = self.is_shape(name) {
            self.shape(matrix)?
        } else if let Some(ty) = self.type_named(name) {
            self.bump();
            let name = self.meant(name);
            self.called = self.check.typedefs.get(&name).copied().flatten();
            (ty, at)
        } else if let Some(kind) = self.kind_named(name) {
            self.object(kind)?
        } else if strict || self.reserved.contains(&name) {
            return Err(self.unexpected());
        } else {
            return Err(self.unrecognized(at, name));
        };
        self.types -= 1;
        Ok(made)
    }

    /// What stands in `< >`.
    fn held(&mut self) -> Got<(Ty, Norm)> {
        let mods = self.mods(HELD)?;
        let ty = self.typed(&mods, false, true)?;
        let norm = if mods.has(kw::SNORM) { Norm::Snorm } else if mods.has(kw::UNORM) { Norm::Unorm } else { Norm::None };
        Ok((ty, norm))
    }

    /// `vector<float, 4>`, `matrix<float, 4, 4>`, or the word alone.
    fn shape(&mut self, matrix: bool) -> Got<(Ty, Span)> {
        let mut at = self.at();
        self.bump();
        self.called = None;
        let (mut of, mut counts) = (Ty::FLOAT, [None, None]);
        if self.eat(Punct::Less) {
            of = self.held()?.0;
            for count in counts.iter_mut().take(1 + usize::from(matrix)) {
                self.expect(Punct::Comma)?;
                *count = Some(self.expr(How::Sum)?.0);
            }
            at = reach(at, self.expect(Punct::Greater)?);
            self.called = Some(self.check.names.of("<anonymous>"));
        }
        let ty = if matrix { self.check.matrix(at, of, counts[0], counts[1])? } else { self.check.vector(at, of, counts[0])? };
        Ok((ty, at))
    }

    fn object(&mut self, kind: (Kind, bool)) -> Got<(Ty, Span)> {
        let mut at = self.at();
        self.bump();
        self.called = None;
        let takes = takes(kind.0);
        let (mut of, mut count) = (None, None);
        if takes != Takes::Nothing && self.eat(Punct::Less) {
            of = Some(self.held()?);
            if takes == Takes::Points || takes == Takes::Samples && self.is(Punct::Comma) {
                self.expect(Punct::Comma)?;
                count = Some(self.expr(How::Sum)?.0);
            }
            at = reach(at, self.expect(Punct::Greater)?);
        } else if !matches!(takes, Takes::Nothing | Takes::MayHave) {
            return Err(self.unexpected());
        }
        Ok((self.check.object(at, kind, of, count)?, at))
    }

    /// `[2][3]`, as written; None: `[]`.
    pub fn counts(&mut self) -> Got<Vec<Option<E>>> {
        let mut counts = Vec::new();
        while self.eat(Punct::OpenSquare) {
            if self.eat(Punct::CloseSquare) {
                counts.push(None);
                continue;
            }
            counts.push(Some(self.expr(How::Item)?.0));
            self.expect(Punct::CloseSquare)?;
        }
        Ok(counts)
    }
}
