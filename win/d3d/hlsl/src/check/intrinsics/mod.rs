//! The functions of the language: which there are, what they take and give
//! (`signature.rs` says how that is written down), and which one a call means.
//!
//! What a function may only do in some stages or profiles is said by the
//! lowering: fxc has nothing against it in code that is never reached.

pub mod signature;

use super::Check;
use super::known::form;
use crate::names::Name;
use crate::report::{Got, Span};
use crate::tree::{E, Known, What};
use crate::types::{Scalar, Shape, Ty};
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::{Bin, Type, Un, arith};
use signature::Fit;

struct Row {
    which: Intrinsic,
    name: &'static str,
    /// A letter for the kind of number (`=`: that of the arguments, `v`: void),
    /// then a shape: none for that of the arguments, `~` the same but a single
    /// one is a scalar, `.` a scalar, `T` transposed, or a vector's length.
    gives: &'static str,
    /// One for each way to call it.
    lines: &'static [&'static str],
}

macro_rules! intrinsics {
    ($($id:ident $name:literal $gives:literal [$($line:literal),*])*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Intrinsic { $($id),* }
        const TABLE: &[Row] = &[$(Row { which: Intrinsic::$id, name: $name, gives: $gives, lines: &[$($line),*] }),*];
    };
}

intrinsics! {
    Acos "acos" "=" ["F"]  Asin "asin" "=" ["F"]  Atan "atan" "=" ["F"]  Ceil "ceil" "=" ["F"]  Cos "cos" "=" ["F"]  Cosh "cosh" "=" ["F"]  Degrees "degrees" "=" ["F"]  Exp "exp" "=" ["F"]
    Exp2 "exp2" "=" ["F"]  Floor "floor" "=" ["F"]  Frac "frac" "=" ["F"]  Fwidth "fwidth" "=" ["F"]  Log "log" "=" ["F"]  Log10 "log10" "=" ["F"]  Log2 "log2" "=" ["F"]
    Radians "radians" "=" ["F"]  Round "round" "=" ["F"]  Rsqrt "rsqrt" "=" ["F"]  Sin "sin" "=" ["F"]  Sinh "sinh" "=" ["F"]  Sqrt "sqrt" "=" ["F"]  Tan "tan" "=" ["F"]
    Tanh "tanh" "=" ["F"]  Trunc "trunc" "=" ["F"]  Ddx "ddx" "=" ["F"]  DdxCoarse "ddx_coarse" "=" ["F"]  DdxFine "ddx_fine" "=" ["F"]  Ddy "ddy" "=" ["F"]  DdyCoarse "ddy_coarse" "=" ["F"]
    DdyFine "ddy_fine" "=" ["F"]  Abs "abs" "=" ["N"]  Sign "sign" "n" ["N"]  Rcp "rcp" "=" ["R"]  Saturate "saturate" "=" ["R"]  All "all" "b." ["B"]  Any "any" "b." ["B"]
    IsFinite "isfinite" "b" ["h"]  IsInf "isinf" "b" ["h"]  IsNan "isnan" "b" ["h"]  Atan2 "atan2" "=" ["F F"]  Fmod "fmod" "=" ["F F"]  Ldexp "ldexp" "=" ["F F"]  Pow "pow" "=" ["F F"]
    Step "step" "=" ["F F"]  Max "max" "=" ["N N"]  Min "min" "=" ["N N"]  Clamp "clamp" "=" ["N N N"]  Mad "mad" "=" ["N N N"]  Lerp "lerp" "=" ["F F F"]
    Smoothstep "smoothstep" "=" ["F F F"]  Fma "fma" "=" ["d! d! d!"]  Frexp "frexp" "=" ["h >h:exp"]  Modf "modf" "=" ["F >F:ip"]  Sincos "sincos" "v" ["F >F:s >F:c"]
    Cross "cross" "=3" ["F3 F3"]  Distance "distance" "=." ["FM FM"]  Dot "dot" "=." ["NM NM"]  Dst "dst" "=4" ["N4 N4"]  Length "length" "=." ["FM"]  Lit "lit" "=4" ["F. F. F."]
    Normalize "normalize" "=" ["FM"]  Noise "noise" "=." ["FM"]  Reflect "reflect" "=" ["FM FM"]  Refract "refract" "=" ["FM FM h~"]  Faceforward "faceforward" "=" ["FM FM FM"]
    Determinant "determinant" "=." ["FNxN"]  Transpose "transpose" "=T" ["BNxM"]  Mul "mul" "=" ["N N", "N NK", "N NLxK", "NM N", "NM NM", "NM NMxK", "NNxM N", "NNxM NM", "NNxM NMxK"]
    AsDouble "asdouble" "d" ["u! u!"]  AsFloat "asfloat" "f" ["W!"]  AsInt "asint" "n" ["W!"]  AsUint "asuint" "u" ["d >u:x >u:y", "W!"]  F16ToF32 "f16tof32" "f~" ["u"]
    F32ToF16 "f32tof16" "u~" ["F"]  CountBits "countbits" "u" ["u"]  FirstBitLow "firstbitlow" "u" ["u"]  ReverseBits "reversebits" "u" ["u"]  FirstBitHigh "firstbithigh" "u" ["i"]
    AddUint64 "AddUint64" "u" ["uM uM"]  Msad4 "msad4" "u4" ["u. u2 u4"]  ColorToBytes "D3DCOLORtoUBYTE4" "n4" ["h4"]  Clip "clip" "v" ["h"]
    AccessMapped "CheckAccessFullyMapped" "b." ["u!."]  NonUniform "NonUniformResourceIndex" "=" ["B"]  AtCentroid "EvaluateAttributeCentroid" "=" ["N"]
    AtSample "EvaluateAttributeAtSample" "=" ["N u."]  AtSnapped "EvaluateAttributeSnapped" "=" ["N n2"]  TargetSamples "GetRenderTargetSampleCount" "u1" [""]
    TargetSamplePosition "GetRenderTargetSamplePosition" "f2" ["n1"]  AllMemoryBarrier "AllMemoryBarrier" "v" [""]  AllMemoryBarrierSync "AllMemoryBarrierWithGroupSync" "v" [""]
    DeviceMemoryBarrier "DeviceMemoryBarrier" "v" [""]  DeviceMemoryBarrierSync "DeviceMemoryBarrierWithGroupSync" "v" [""]  GroupMemoryBarrier "GroupMemoryBarrier" "v" [""]
    GroupMemoryBarrierSync "GroupMemoryBarrierWithGroupSync" "v" [""]  InterlockedAdd "InterlockedAdd" "v" ["@i. u.", "@i. u. >i.:original"]
    InterlockedAnd "InterlockedAnd" "v" ["@i. u.", "@i. u. >i.:original"]  InterlockedOr "InterlockedOr" "v" ["@i. u.", "@i. u. >i.:original"]
    InterlockedXor "InterlockedXor" "v" ["@i. u.", "@i. u. >i.:original"]  InterlockedMax "InterlockedMax" "v" ["@i. i.", "@i. i. >i.:original"]
    InterlockedMin "InterlockedMin" "v" ["@i. i.", "@i. i. >i.:original"]  InterlockedCompareExchange "InterlockedCompareExchange" "v" ["@i. u. u. >i.:original"]
    InterlockedCompareStore "InterlockedCompareStore" "v" ["@i. u. u."]  InterlockedExchange "InterlockedExchange" "v" ["@W. W. >W.:original"]  Printf "printf" "v" ["x Y"]
    Errorf "errorf" "v" ["x Y"]  Abort "abort" "v" [""]  SourceMark "source_mark" "v" [""]
    Quad2DAvg "Process2DQuadTessFactorsAvg" "v" ["h4 h2 >h4:RoundedEdgeFactors >h2:RoundedInsideFactors >h2:UnroundedInsideFactors"]
    QuadAvg "ProcessQuadTessFactorsAvg" "v" ["h4 h1 >h4:RoundedEdgeFactors >h2:RoundedInsideFactors >h2:UnroundedInsideFactors"]
    TriAvg "ProcessTriTessFactorsAvg" "v" ["h3 h1 >h3:RoundedEdgeFactors >h1:RoundedInsideFactor >h1:UnroundedInsideFactor"]
    Quad2DMax "Process2DQuadTessFactorsMax" "v" ["h4 h2 >h4:RoundedEdgeFactors >h2:RoundedInsideFactors >h2:UnroundedInsideFactors"]
    QuadMax "ProcessQuadTessFactorsMax" "v" ["h4 h1 >h4:RoundedEdgeFactors >h2:RoundedInsideFactors >h2:UnroundedInsideFactors"]
    TriMax "ProcessTriTessFactorsMax" "v" ["h3 h1 >h3:RoundedEdgeFactors >h1:RoundedInsideFactor >h1:UnroundedInsideFactor"]
    Quad2DMin "Process2DQuadTessFactorsMin" "v" ["h4 h2 >h4:RoundedEdgeFactors >h2:RoundedInsideFactors >h2:UnroundedInsideFactors"]
    QuadMin "ProcessQuadTessFactorsMin" "v" ["h4 h1 >h4:RoundedEdgeFactors >h2:RoundedInsideFactors >h2:UnroundedInsideFactors"]
    TriMin "ProcessTriTessFactorsMin" "v" ["h3 h1 >h3:RoundedEdgeFactors >h1:RoundedInsideFactor >h1:UnroundedInsideFactor"]
    Isoline "ProcessIsolineTessFactors" "v" ["h1 h1 >h1:RoundedDetailFactorr >h1:RoundedDensityFactor"]  Tex1D "tex1D" "f4" ["s1 F.", "s1 F1 F1 F1"]  Tex1DBias "tex1Dbias" "f4" ["s1 F4"]
    Tex1DLod "tex1Dlod" "f4" ["s1 F4"]  Tex1DProj "tex1Dproj" "f4" ["s1 F4"]  Tex1DGrad "tex1Dgrad" "f4" ["s1 F1 F1 F1"]  Tex2D "tex2D" "f4" ["s2 F2", "s2 F2 F2 F2"]
    Tex2DBias "tex2Dbias" "f4" ["s2 F4"]  Tex2DLod "tex2Dlod" "f4" ["s2 F4"]  Tex2DProj "tex2Dproj" "f4" ["s2 F4"]  Tex2DGrad "tex2Dgrad" "f4" ["s2 F2 F2 F2"]
    Tex3D "tex3D" "f4" ["s3 F3", "s3 F3 F3 F3"]  Tex3DBias "tex3Dbias" "f4" ["s3 F4"]  Tex3DLod "tex3Dlod" "f4" ["s3 F4"]  Tex3DProj "tex3Dproj" "f4" ["s3 F4"]
    Tex3DGrad "tex3Dgrad" "f4" ["s3 F3 F3 F3"]  TexCube "texCUBE" "f4" ["s4 F3", "s4 F3 F3 F3"]  TexCubeBias "texCUBEbias" "f4" ["s4 F4"]  TexCubeLod "texCUBElod" "f4" ["s4 F4"]
    TexCubeProj "texCUBEproj" "f4" ["s4 F4"]  TexCubeGrad "texCUBEgrad" "f4" ["s4 F3 F3 F3"]
}

impl Intrinsic {
    /// The table has the same order.
    pub fn name(self) -> &'static str {
        TABLE.get(self as usize).map_or("", |r| r.name)
    }

    /// Whether it asks for the slopes between neighbouring pixels, called with so many arguments.
    pub fn needs_slopes(self, count: usize) -> bool {
        use Intrinsic::*;
        match self {
            Ddx | DdxCoarse | DdxFine | Ddy | DdyCoarse | DdyFine | Fwidth => true,
            // Not those that get their slopes or a mip.
            _ => self.name().starts_with("tex") && !self.name().ends_with("lod") && count < 4,
        }
    }
}

/// A call of an intrinsic function; None: none has this name.
pub fn resolve(c: &mut Check, at: Span, name: Name, args: Vec<E>) -> Got<Option<E>> {
    let Some(row) = TABLE.iter().find(|r| r.name == c.names.str(name)) else { return Ok(None) };
    signature::limit(c, at, name, args.len(), false)?;
    let found = match row.which {
        Intrinsic::Mul => product(c, &args).map(|f| ("N N", f)),
        _ => row.lines.iter().find_map(|&line| signature::fit(c, line, &args).map(|f| (line, f))),
    };
    let made = match &found {
        Some((line, fit)) => signature::convert(c, at, name, line, &args, fit)?.map(|args| (fit, args)),
        None => None,
    };
    let Some((fit, args)) = made else {
        return Err(signature::refuse(c, at, name, args.len(), None, row.lines.iter().copied()));
    };
    if row.which.needs_slopes(args.len()) {
        c.note_slopes();
    }
    let split = row.which == Intrinsic::AsUint && args.len() == 3; // a double's halves go to parameters
    let ty = if split { Ty::VOID } else { result(c, row.gives, fit) };
    let known = fold(c, row.which, &args);
    let e = c.expr(at, ty, What::Intrinsic(row.which, args));
    c.p.exprs[e.0 as usize].known = known;
    Ok(Some(e))
}

fn result(c: &mut Check, gives: &str, fit: &Fit) -> Ty {
    let (letter, shape) = gives.split_at(1);
    let scalar = match letter {
        "v" => return Ty::VOID,
        "b" => Scalar::Bool,
        "n" => Scalar::Int,
        "u" => Scalar::Uint,
        "f" => Scalar::Float,
        "d" => Scalar::Double,
        _ => fit.scalar,
    };
    let shape = match (shape, fit.shape) {
        (".", _) => Shape::One,
        ("~", s) if s.count() == 1 => Shape::One,
        ("T", Shape::Matrix { rows, columns, row }) => Shape::Matrix { rows: columns, columns: rows, row },
        ("1", _) => Shape::Vector(1),
        ("2", _) => Shape::Vector(2),
        ("3", _) => Shape::Vector(3),
        ("4", _) => Shape::Vector(4),
        (_, s) => s,
    };
    c.p.types.number(scalar, shape)
}

/// How two arguments of `mul` meet: nine ways, by their shapes.
fn product(c: &Check, args: &[E]) -> Option<Fit> {
    let &[a, b] = args else { return None };
    let ((s, x), (t, y)) = (c.numeric(a)?, c.numeric(b)?);
    let scalar = match signature::join(s, t).settled() {
        Scalar::Bool => Scalar::Float,
        s => s,
    };
    let matrix = |rows, columns| Shape::Matrix { rows, columns, row: false };
    let (left, right, shape) = match (x, y) {
        (Shape::One, y) => (x, y, y),
        (x, Shape::One) => (x, y, x),
        (Shape::Vector(n), Shape::Vector(m)) => (Shape::Vector(n.min(m)), Shape::Vector(n.min(m)), Shape::One),
        (Shape::Vector(n), Shape::Matrix { rows, columns, .. }) => (Shape::Vector(n.min(rows)), matrix(n.min(rows), columns), Shape::Vector(columns)),
        (Shape::Matrix { rows, columns, .. }, Shape::Vector(n)) => (matrix(rows, n.min(columns)), Shape::Vector(n.min(columns)), Shape::Vector(rows)),
        (Shape::Matrix { rows, columns, .. }, Shape::Matrix { rows: r, columns: k, .. }) => (matrix(rows, columns.min(r)), matrix(columns.min(r), k), matrix(rows, k)),
    };
    let to = vec![Some((scalar, signature::lying_as(left, x))), Some((scalar, signature::lying_as(right, y)))];
    Some(Fit { to, scalar, shape: signature::lying_as(shape, matrix(1, 1)) })
}

/// The value where all arguments are known: of those that work component by
/// component, so that they can count an array's elements.
fn fold(c: &Check, which: Intrinsic, args: &[E]) -> Option<Known> {
    use Intrinsic::*;
    let (s, _) = c.numeric(*args.first()?)?;
    let t = form(s);
    let values: Vec<&Known> = args.iter().map(|&e| c.p.expr(e).known.as_ref()).collect::<Option<_>>()?;
    let of = |n: usize, k: usize| values.get(n).and_then(|v| v.get(k)).copied();
    let (least, most) = if s.is_unsigned() { (Bin::MinU, Bin::MaxU) } else { (Bin::Min, Bin::Max) };
    let one = match which {
        Abs if s.is_unsigned() => None,
        Abs => Some(Un::Abs),
        Ceil => Some(Un::Ceil),
        Floor | Round => Some(Un::Floor),
        Trunc => Some(Un::Trunc),
        Frac => Some(Un::Fract),
        Sqrt => Some(Un::Sqrt),
        Exp2 => Some(Un::Exp2),
        Log2 => Some(Un::Log2),
        Sin => Some(Un::Sin),
        Cos => Some(Un::Cos),
        Saturate if t == Type::F32 => Some(Un::Saturate),
        Min | Max | Clamp => None,
        _ => return None,
    };
    (0..values.first()?.len()).map(|k| {
        let x = of(0, k)?;
        Some(match (which, one) {
            (Min, _) => arith::binary(least, t, of(1, k)?, x),
            (Max, _) => arith::binary(most, t, of(1, k)?, x),
            (Clamp, _) => arith::binary(least, t, arith::binary(most, t, of(1, k)?, x), of(2, k)?),
            // Of a constant fxc rounds a half up, not to the even number.
            (Round, _) => arith::unary(Un::Floor, t, arith::binary(Bin::Add, t, x, 0.5f32.to_bits().into())),
            (_, Some(op)) => arith::unary(op, t, x),
            _ => x,
        })
    }).collect()
}
