//! Types by their names.

use super::{Check, Meaning, Mods};
use crate::names::{Name, kw};
use crate::report::{Got, Span};
use crate::tree::E;
use crate::types::{DEEPEST, Kind, LEAVES, NO_END, Norm, Object, Scalar, Shape, Ty, Type};

/// `float4x3`: the kind of number, and what follows.
fn numbered(word: &str) -> Option<(Scalar, Shape)> {
    let scalar = Scalar::NAMED.iter().copied().filter(|s| word.starts_with(s.name())).max_by_key(|s| s.name().len());
    let (scalar, rest) = match scalar {
        Some(s) => (s, &word[s.name().len()..]),
        None => return None,
    };
    let count = |b: u8| (b'1'..=b'4').contains(&b).then(|| b - b'0');
    let shape = match *rest.as_bytes() {
        [] => Shape::One,
        [n] => Shape::Vector(count(n)?),
        [r, b'x', c] => Shape::Matrix { rows: count(r)?, columns: count(c)?, row: false },
        _ => return None,
    };
    Some((scalar, shape))
}

const KINDS: [Kind; 34] = [
    Kind::Buffer, Kind::Texture1D, Kind::Texture1DArray, Kind::Texture2D, Kind::Texture2DArray, Kind::Texture2DMS, Kind::Texture2DMSArray, Kind::Texture3D, Kind::TextureCube,
    Kind::TextureCubeArray, Kind::ByteAddressBuffer, Kind::StructuredBuffer, Kind::RWBuffer, Kind::RWTexture1D, Kind::RWTexture1DArray, Kind::RWTexture2D, Kind::RWTexture2DArray,
    Kind::RWTexture3D, Kind::RWByteAddressBuffer, Kind::RWStructuredBuffer, Kind::AppendStructuredBuffer, Kind::ConsumeStructuredBuffer, Kind::SamplerState,
    Kind::SamplerComparisonState, Kind::Sampler, Kind::Sampler1D, Kind::Sampler2D, Kind::Sampler3D, Kind::SamplerCube, Kind::OldTexture, Kind::PointStream, Kind::LineStream,
    Kind::TriangleStream, Kind::InputPatch,
];

impl Check<'_> {
    pub fn type_named(&mut self, name: Name) -> Option<Ty> {
        match self.find(name) {
            Some(Meaning::Type(t)) => return Some(*t),
            Some(_) => return None,
            None => {}
        }
        if let Some(&known) = self.built.get(&name) {
            return known.map(|t| self.packed(t));
        }
        let word = self.names.text(name);
        let ty = match &*word {
            "void" => Some(Ty::VOID),
            // Older than the language: in letters of any size.
            w if w.eq_ignore_ascii_case("string") => Some(Ty::TEXT),
            w if w.eq_ignore_ascii_case("float") => Some(Ty::FLOAT),
            w if w.eq_ignore_ascii_case("dword") => Some(Ty::UINT),
            w => numbered(w).map(|(s, shape)| self.p.types.number(s, shape)),
        };
        self.built.insert(name, ty);
        ty.map(|t| self.packed(t))
    }

    /// A matrix as `#pragma pack_matrix` has it now.
    fn packed(&mut self, t: Ty) -> Ty {
        match self.p.types.get(t) {
            Type::Number(s, Shape::Matrix { rows, columns, .. }) if self.pack_rows => self.p.types.number(s, Shape::Matrix { rows, columns, row: true }),
            _ => t,
        }
    }

    pub fn kind_named(&self, name: Name) -> Option<(Kind, bool)> {
        if self.find(name).is_some() {
            return None;
        }
        let word = self.names.str(name);
        let (word, ordered) = match word.strip_prefix("RasterizerOrdered") {
            Some(rest) => (rest, true),
            None => (word, false),
        };
        let fits = |k: &Kind| {
            let name = k.name();
            if ordered { k.is_access() && name.strip_prefix("RW") == Some(word) } else { name == word }
        };
        let more = [Kind::OutputPatch, Kind::ConstantBuffer, Kind::TextureBuffer];
        let kind = KINDS.iter().chain(&more).copied().find(fits).or(match word {
            _ if ordered => None,
            w if w.eq_ignore_ascii_case("texture") => Some(Kind::OldTexture),
            "samplerCUBE" => Some(Kind::SamplerCube),
            _ => None,
        })?;
        Some((kind, ordered))
    }

    pub fn object(&mut self, at: Span, (kind, ordered): (Kind, bool), of: Option<(Ty, Norm)>, count: Option<E>) -> Got<Ty> {
        let bare = kind.is_sampler() || matches!(kind, Kind::ByteAddressBuffer | Kind::RWByteAddressBuffer | Kind::OldTexture);
        let float4 = self.p.types.vector(Scalar::Float, 4);
        let (of, norm) = match of {
            _ if bare => (Ty::VOID, Norm::None),
            Some(of) => of,
            None if kind.is_texture() && !kind.is_access() || kind == Kind::Buffer => (float4, Norm::None),
            None => {
                let name = kind.name();
                return Err(self.report.error(at, 3000, format_args!("syntax error: '{name}' needs a type in < >")));
            }
        };
        let typed = kind.is_texture() || matches!(kind, Kind::Buffer | Kind::RWBuffer);
        if typed {
            let good = match self.p.types.numeric(of) {
                None => self.p.types.leaves(of) <= 4 && !self.p.types.has_objects(of) && of != Ty::VOID,
                Some((s, shape)) => shape.count() as u32 * s.bytes() <= 16,
            };
            if !good {
                let kind = kind.name();
                return Err(self.report.error(at, 3037, format_args!("elements of typed buffers and textures must fit in four 32-bit quantities ('{kind}')")));
            }
        } else if !bare && (of == Ty::VOID || self.p.types.has_objects(of) || of == Ty::TEXT) {
            return Err(self.report.error(at, 3124, format_args!("object element type cannot be an object type")));
        }
        let count = match count {
            None => 0,
            Some(e) => match self.whole(e) {
                Some(0) if !kind.is_patch() => return Err(self.report.error(at, 3020, format_args!("sample count must be non-zero"))),
                Some(n @ 0..=0xffff) => n as u32,
                _ => {
                    let at = self.at(e);
                    return Err(self.report.error(at, 3058, format_args!("sample count and number of control points must be literal scalar expressions")));
                }
            },
        };
        if kind.is_patch() && !(1..=32).contains(&count) {
            return Err(self.report.error(at, 3000, format_args!("a patch has 1 to 32 control points")));
        }
        Ok(self.p.types.of(Type::Object(Object { kind, of, count, norm, ordered })))
    }

    fn extent(&mut self, e: Option<E>) -> Option<u8> {
        e.map_or(Some(4), |e| self.whole(e).and_then(|n| u8::try_from(n).ok())).filter(|n| (1..=4).contains(n))
    }

    fn scalar_of(&self, of: Ty) -> Option<Scalar> {
        self.p.types.numeric(of).filter(|n| n.1 == Shape::One).map(|n| n.0)
    }

    pub fn vector(&mut self, at: Span, of: Ty, n: Option<E>) -> Got<Ty> {
        let Some(s) = self.scalar_of(of) else { return Err(self.report.error(at, 3122, format_args!("vector element type must be a scalar type"))) };
        let Some(n) = self.extent(n) else { return Err(self.report.error(at, 3052, format_args!("vector dimension must be between 1 and 4"))) };
        Ok(self.p.types.number(s, Shape::Vector(n)))
    }

    pub fn matrix(&mut self, at: Span, of: Ty, rows: Option<E>, columns: Option<E>) -> Got<Ty> {
        let Some(s) = self.scalar_of(of) else { return Err(self.report.error(at, 3123, format_args!("matrix element type must be a scalar type"))) };
        let (Some(rows), Some(columns)) = (self.extent(rows), self.extent(columns)) else {
            return Err(self.report.error(at, 3053, format_args!("matrix dimensions must be between 1 and 4")));
        };
        Ok(self.p.types.number(s, Shape::Matrix { rows, columns, row: self.pack_rows }))
    }

    /// With the words that change a type.
    pub fn modified(&mut self, at: Span, ty: Ty, mods: &Mods) -> Got<Ty> {
        let mut ty = ty;
        if mods.has(kw::UNSIGNED) {
            ty = match self.p.types.numeric(ty) {
                Some((Scalar::Int, shape)) => self.p.types.number(Scalar::Uint, shape),
                _ => return Err(self.report.error(at, 3085, format_args!("unsigned can not be used with type"))),
            };
        }
        let row = if mods.has(kw::ROW_MAJOR) { true } else if mods.has(kw::COLUMN_MAJOR) { false } else { return Ok(ty) };
        Ok(self.turned(ty, row))
    }

    /// The matrices of a type, arrays of them too, in that order.
    fn turned(&mut self, ty: Ty, row: bool) -> Ty {
        match self.p.types.get(ty) {
            Type::Number(s, Shape::Matrix { rows, columns, .. }) => self.p.types.number(s, Shape::Matrix { rows, columns, row }),
            Type::Array(of, n) => {
                let of = self.turned(of, row);
                self.p.types.of(Type::Array(of, n))
            }
            _ => ty,
        }
    }

    pub fn array(&mut self, at: Span, ty: Ty, counts: &[Option<E>]) -> Got<Ty> {
        let mut ty = ty;
        for (k, count) in counts.iter().enumerate().rev() {
            let n = match count {
                None if k == 0 => NO_END,
                None => return Err(self.report.error(at, 3074, format_args!("implicit array missing initial value"))),
                &Some(e) => {
                    let (s, one) = (self.numeric(e), self.whole(e));
                    match one {
                        Some(n) if s.is_some_and(|(s, _)| !s.is_float()) => match n {
                            1..=0x10000 => n as u32,
                            _ => return Err(self.report.error(at, 3059, format_args!("array dimension must be between 1 and 65536"))),
                        },
                        _ => return Err(self.report.error(at, 3058, format_args!("array dimensions must be literal scalar expressions"))),
                    }
                }
            };
            if ty == Ty::VOID {
                return Err(self.report.error(at, 3076, format_args!("arrays of void are not allowed")));
            }
            ty = self.p.types.of(Type::Array(ty, n));
            self.bounded(at, ty)?;
        }
        Ok(ty)
    }

    /// A type that can still be walked and copied.
    pub fn bounded(&mut self, at: Span, ty: Ty) -> Got<()> {
        if self.p.types.depth(ty) > DEEPEST {
            return Err(self.report.error(at, 3000, format_args!("arrays and structs nest too deep")));
        }
        if self.p.types.leaves(ty) > LEAVES {
            return Err(self.report.error(at, 3059, format_args!("a type is too large")));
        }
        Ok(())
    }

    /// `called`: what its element is called, for an array's name.
    pub fn typedef(&mut self, at: Span, name: Name, ty: Ty, called: Option<Name>) -> Got<()> {
        if self.here(name).is_some_and(|m| *m != Meaning::Type(ty)) {
            let text = self.names.text(name);
            return Err(self.report.error(at, 3003, format_args!("redefinition of '{text}'")));
        }
        self.put(name, Meaning::Type(ty));
        let called = if matches!(self.p.types.get(ty), Type::Array(..)) { called } else { Some(name) };
        self.typedefs.insert(name, called);
        Ok(())
    }

    /// Whether a type stands for numbers only.
    pub fn plain(&self, ty: Ty) -> bool {
        ty != Ty::VOID && ty != Ty::TEXT && !self.p.types.has_objects(ty)
    }
}
