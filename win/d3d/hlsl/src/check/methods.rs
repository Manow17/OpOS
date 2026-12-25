//! The methods of textures, buffers and streams: which kind of object has
//! which, what they take (in the language of `intrinsics/signature.rs`), and
//! what they give.
//!
//! As with intrinsic functions, what a stage or profile lacks is said by the
//! lowering, and only of code that is reached.

use super::Check;
use super::intrinsics::{Intrinsic, signature};
use crate::names::Name;
use crate::report::{Got, Span};
use crate::tree::{E, What};
use crate::types::{Kind, Object, Scalar, Shape, Ty, Type};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Sample,
    SampleBias,
    SampleLevel,
    SampleGrad,
    SampleCmp,
    SampleCmpLevelZero,
    Gather { channel: u8, compare: bool },
    LevelOfDetail { clamped: bool },
    Load,
    /// `Load2` and so on, of raw memory, and `Load` there.
    LoadWords(u8),
    StoreWords(u8),
    GetDimensions,
    SamplePosition,
    /// Of raw memory: the function of that name.
    Interlocked(Intrinsic),
    /// `IncrementCounter`, `DecrementCounter`.
    Counter { up: bool },
    Append,
    Consume,
    RestartStrip,
}

impl Method {
    /// How many arguments stand before what may be left out: the offset, or
    /// what follows it where a kind has none.
    pub fn fixed(self, kind: Kind) -> usize {
        match self {
            Method::Load | Method::LoadWords(_) => 1 + usize::from(kind.is_multisampled()),
            Method::Sample => 2,
            Method::Gather { compare, .. } => 2 + usize::from(compare),
            Method::SampleGrad => 4,
            _ => 3,
        }
    }

    /// Whether an offset may be given to it.
    pub fn has_offset(self, kind: Kind) -> bool {
        let takes = matches!(self, Method::Sample | Method::SampleBias | Method::SampleLevel | Method::SampleGrad | Method::SampleCmp | Method::SampleCmpLevelZero | Method::Gather { .. } | Method::Load);
        takes && kind.is_texture() && !kind.is_access() && !is_cube(kind)
    }

    fn needs_slopes(self) -> bool {
        matches!(self, Method::Sample | Method::SampleBias | Method::SampleCmp | Method::LevelOfDetail { .. })
    }
}

const STATUS: &str = " >u!.:status";

pub fn is_cube(kind: Kind) -> bool {
    matches!(kind, Kind::TextureCube | Kind::TextureCubeArray)
}

/// `first`, then with each of `more` behind it, one after the other.
fn grown(first: String, more: &[&str]) -> Vec<String> {
    let mut lines = vec![first];
    for m in more {
        let line = format!("{}{m}", lines.last().map_or("", |l| l));
        lines.push(line);
    }
    lines
}

/// The method of that name, and each way to call it; None: it has none.
fn find(o: &Object, name: &str) -> Option<(Method, Vec<String>)> {
    let kind = o.kind;
    let raw = matches!(kind, Kind::ByteAddressBuffer | Kind::RWByteAddressBuffer);
    let sampled = kind.is_texture() && !kind.is_access() && !kind.is_multisampled();
    let one = |m, line: &str| Some((m, vec![String::from(line)]));
    match name {
        "GetDimensions" if kind.is_texture() || raw || kind.is_structured() || matches!(kind, Kind::Buffer | Kind::RWBuffer) => Some((Method::GetDimensions, dimensions(kind))),
        "GetSamplePosition" if kind.is_multisampled() => one(Method::SamplePosition, "n1"),
        "Load" if raw => Some((Method::LoadWords(1), grown("u.".into(), &[STATUS]))),
        "Load2" if raw => Some((Method::LoadWords(2), grown("u.".into(), &[STATUS]))),
        "Load3" if raw => Some((Method::LoadWords(3), grown("u.".into(), &[STATUS]))),
        "Load4" if raw => Some((Method::LoadWords(4), grown("u.".into(), &[STATUS]))),
        "Load" => load(kind).map(|lines| (Method::Load, lines)),
        "Store" if kind == Kind::RWByteAddressBuffer => one(Method::StoreWords(1), "u. u."),
        "Store2" if kind == Kind::RWByteAddressBuffer => one(Method::StoreWords(2), "u. u2"),
        "Store3" if kind == Kind::RWByteAddressBuffer => one(Method::StoreWords(3), "u. u3"),
        "Store4" if kind == Kind::RWByteAddressBuffer => one(Method::StoreWords(4), "u. u4"),
        "IncrementCounter" if kind == Kind::RWStructuredBuffer => one(Method::Counter { up: true }, ""),
        "DecrementCounter" if kind == Kind::RWStructuredBuffer => one(Method::Counter { up: false }, ""),
        "Append" if kind == Kind::AppendStructuredBuffer || kind.is_stream() => one(Method::Append, "y"),
        "Consume" if kind == Kind::ConsumeStructuredBuffer => one(Method::Consume, ""),
        "RestartStrip" if kind.is_stream() => one(Method::RestartStrip, ""),
        _ if kind == Kind::RWByteAddressBuffer => interlocked(name),
        _ if sampled => sample(kind, name).or_else(|| gather(kind, name)),
        _ => None,
    }
}

fn interlocked(name: &str) -> Option<(Method, Vec<String>)> {
    const ORIGINAL: &str = " >u.:original";
    let some = |which, lines| Some((Method::Interlocked(which), lines));
    let word = |which| some(which, grown("u. u.".into(), &[ORIGINAL]));
    let whole = |which| some(which, grown("u. i.".into(), &[ORIGINAL]));
    match name {
        "InterlockedAdd" => word(Intrinsic::InterlockedAdd),
        "InterlockedAnd" => word(Intrinsic::InterlockedAnd),
        "InterlockedOr" => word(Intrinsic::InterlockedOr),
        "InterlockedXor" => word(Intrinsic::InterlockedXor),
        "InterlockedMax" => whole(Intrinsic::InterlockedMax),
        "InterlockedMin" => whole(Intrinsic::InterlockedMin),
        "InterlockedExchange" => some(Intrinsic::InterlockedExchange, vec!["u. W. >W.:original".into()]),
        "InterlockedCompareExchange" => some(Intrinsic::InterlockedCompareExchange, vec!["u. u. u. >u.:original".into()]),
        "InterlockedCompareStore" => some(Intrinsic::InterlockedCompareStore, vec!["u. u. u.".into()]),
        _ => None,
    }
}

fn load(kind: Kind) -> Option<Vec<String>> {
    let n = kind.coordinates();
    let place = n + usize::from(kind.is_array());
    let offset = format!(" n{n}");
    Some(match kind {
        Kind::Buffer => grown("n1".into(), &[STATUS]),
        Kind::RWBuffer | Kind::StructuredBuffer | Kind::RWStructuredBuffer => grown("n.".into(), &[STATUS]),
        Kind::Texture2DMS | Kind::Texture2DMSArray => grown(format!("n{place} n1"), &[&offset, STATUS]),
        k if is_cube(k) || !k.is_texture() => return None,
        k if k.is_access() => grown(format!("n{place}"), &[STATUS]),
        // The mip stands behind.
        _ => grown(format!("n{}", place + 1), &[&offset, STATUS]),
    })
}

/// With the mip first, then without; as uints, then as floats.
fn dimensions(kind: Kind) -> Vec<String> {
    if kind.is_structured() {
        return vec![">u!.:count >u!.:stride".into()];
    }
    if !kind.is_texture() {
        return vec![">u!.:width".into()];
    }
    let mut names = vec!["width"];
    if kind.coordinates() > 1 {
        names.push("height");
    }
    if kind.is_array() {
        names.push("elements");
    } else if matches!(kind, Kind::Texture3D | Kind::RWTexture3D) {
        names.push("depth");
    }
    if kind.is_multisampled() {
        names.push("samples");
    }
    let outs = |letter: char, names: &[&str]| names.iter().map(|n| format!(">{letter}.:{n}")).collect::<Vec<_>>().join(" ");
    let plain = [outs('u', &names), outs('F', &names)];
    if kind.is_access() || kind.is_multisampled() {
        return plain.into();
    }
    names.push("levels");
    let mut lines = vec![format!("u. {}", outs('u', &names)), format!("u. {}", outs('F', &names))];
    lines.extend(plain);
    lines
}

fn sample(kind: Kind, name: &str) -> Option<(Method, Vec<String>)> {
    const CLAMP: &str = " F1";
    let (n, cube) = (kind.coordinates(), is_cube(kind));
    let place = n + usize::from(kind.is_array());
    let offset = format!(" n{n}");
    // What may stand behind; a cube has no offsets.
    let (all, exact) = ([offset.as_str(), CLAMP, STATUS], [offset.as_str(), STATUS]);
    let (all, exact) = (&all[usize::from(cube)..], &exact[usize::from(cube)..]);
    let compares = |all: &[&str]| {
        let mut lines = grown(format!("C F{place} F1"), all);
        if cube {
            lines[0] = format!("C F{place} F.");
        }
        lines
    };
    Some(match name {
        "Sample" => (Method::Sample, grown(format!("S F{place}"), all)),
        "SampleBias" => (Method::SampleBias, grown(format!("S F{place} F1"), all)),
        "SampleGrad" => (Method::SampleGrad, grown(format!("S F{place} F{n} F{n}"), all)),
        "SampleLevel" => (Method::SampleLevel, grown(format!("S F{place} F1"), exact)),
        "SampleCmp" if kind != Kind::Texture3D => (Method::SampleCmp, compares(all)),
        "SampleCmpLevelZero" if kind != Kind::Texture3D => (Method::SampleCmpLevelZero, compares(exact)),
        "CalculateLevelOfDetail" => (Method::LevelOfDetail { clamped: true }, vec![format!("{} F{n}", if kind == Kind::Texture1D { 'Z' } else { 'S' })]),
        "CalculateLevelOfDetailUnclamped" => (Method::LevelOfDetail { clamped: false }, vec![format!("S F{n}")]),
        _ => return None,
    })
}

/// `Gather`, `GatherRed`, `GatherCmpAlpha` ... in the order in which fxc lists
/// their forms, which is another one for almost each.
fn gather(kind: Kind, name: &str) -> Option<(Method, Vec<String>)> {
    let cube = is_cube(kind);
    if !cube && !matches!(kind, Kind::Texture2D | Kind::Texture2DArray) {
        return None;
    }
    let rest = name.strip_prefix("Gather")?;
    let (compare, color) = rest.strip_prefix("Cmp").map_or((false, rest), |c| (true, c));
    let channel = match color {
        "" | "Red" => 0,
        "Green" => 1,
        "Blue" => 2,
        "Alpha" => 3,
        _ => return None,
    };
    let place = kind.coordinates() + usize::from(kind.is_array());
    let base = if compare { format!("C F{place} F1") } else { format!("S F{place}") };
    let forms = if cube { ["", STATUS, "", "", ""] } else { ["", " n2", " n2 >u!.:status", " n2 n2 n2 n2", " n2 n2 n2 n2 >u!.:status"] };
    let order: &[usize] = match (cube, compare, color) {
        (true, false, "" | "Red" | "Green") | (true, true, "Red") => &[0, 1],
        (true, ..) => &[1, 0],
        (_, _, "") => &[0, 1, 2],
        (_, false, "Alpha") => &[0, 1, 2, 4, 3],
        (_, false, "Blue") => &[3, 2, 4, 0, 1],
        _ => &[0, 1, 3, 2, 4],
    };
    Some((Method::Gather { channel, compare }, order.iter().filter_map(|&k| forms.get(k)).map(|f| format!("{base}{f}")).collect()))
}

/// An object's type as messages about its methods have it.
fn object_name(c: &mut Check, o: Object) -> String {
    let ty = c.p.types.of(Type::Object(Object { count: 0, ..o }));
    let name = c.type_name(ty);
    match o.kind {
        Kind::Texture2DMSArray => name.replacen("Texture2DMSArray", "Texture2DArrayMS", 1),
        Kind::ByteAddressBuffer | Kind::RWByteAddressBuffer => name + "<uint>",
        _ => name,
    }
}

pub fn resolve(c: &mut Check, at: Span, of: E, name: Name, args: Vec<E>) -> Got<E> {
    let who = c.names.text(name);
    let ty = c.ty(of);
    let Some(o) = c.p.types.object(ty) else {
        if let Type::Struct(_) = c.p.types.get(ty) {
            let of = c.type_name(ty);
            return Err(c.report.error(at, 3088, format_args!("{of} does not have method '{who}'")));
        }
        let of = c.value_name(of);
        return Err(c.report.error(at, 3087, format_args!("{of} object does not have methods")));
    };
    if !(o.kind.is_texture() || o.kind.is_access() || o.kind.is_stream() || matches!(o.kind, Kind::Buffer | Kind::ByteAddressBuffer | Kind::StructuredBuffer)) {
        let of = c.type_name(ty);
        return Err(c.report.error(at, 3087, format_args!("{of} object does not have methods")));
    }
    let of_name = object_name(c, o);
    let Some((which, lines)) = find(&o, &who) else {
        return Err(c.report.error(at, 3088, format_args!("{of_name} object does not have method '{who}'")));
    };
    signature::limit(c, at, name, args.len(), true)?;
    let made = match choose(c, which, &lines, &args) {
        Some(line) => match signature::fit(c, line, &args) {
            Some(fit) => signature::convert(c, at, name, line, &args, &fit)?,
            None => None,
        },
        None => None,
    };
    let Some(mut args) = made else {
        return Err(signature::refuse(c, at, name, args.len(), Some(format!("{of_name}.").as_str()), lines.iter().map(|l| l.as_str())));
    };
    if let (Method::Append, Some(e)) = (which, args.first_mut()) {
        *e = c.needs(at, *e, o.of, Some(name))?;
    }
    if which.needs_slopes() {
        c.note_slopes();
    }
    // From 5.0 on a Gather's may be anything.
    let literal = which.has_offset(o.kind) && !(c.model.0 >= 5 && matches!(which, Method::Gather { .. }));
    if literal && args.get(which.fixed(o.kind)).is_some_and(|&e| c.p.expr(e).known.is_none()) {
        c.note_literal();
    }
    let ty = result(c, which, &o);
    Ok(c.expr(at, ty, What::Method(which, of, args)))
}

/// The first line that fits; GetDimensions gives floats where one is asked for.
fn choose<'a>(c: &Check, which: Method, lines: &'a [String], args: &[E]) -> Option<&'a str> {
    let mut fits = lines.iter().map(String::as_str).filter(|l| signature::fit(c, l, args).is_some());
    let first = fits.next()?;
    let floats = which == Method::GetDimensions && signature::params(first).zip(args).any(|(p, &e)| p.is_out() && c.numeric(e).is_some_and(|(s, _)| s.is_float()));
    fits.next().filter(|_| floats).or(Some(first))
}

fn result(c: &mut Check, which: Method, o: &Object) -> Ty {
    let element = c.p.types.numeric(o.of).map_or(Scalar::Float, |(s, _)| s);
    match which {
        Method::Sample | Method::SampleBias | Method::SampleLevel | Method::SampleGrad | Method::Load | Method::Consume => o.of,
        Method::SampleCmp | Method::SampleCmpLevelZero => Ty::FLOAT,
        Method::Gather { .. } => c.p.types.vector(element, 4),
        Method::LevelOfDetail { .. } => c.p.types.number(Scalar::Float, Shape::Vector(1)),
        Method::LoadWords(n) => c.p.types.vector(Scalar::Uint, n),
        Method::SamplePosition => c.p.types.vector(Scalar::Float, 2),
        Method::Counter { .. } => Ty::UINT,
        Method::StoreWords(_) | Method::GetDimensions | Method::Interlocked(_) | Method::Append | Method::RestartStrip => Ty::VOID,
    }
}
