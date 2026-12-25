//! What the functions and methods of HLSL take, in a small language of its
//! own, from which both the choice and fxc's list of what is possible come.
//!
//! A parameter is a letter for the kinds of number it takes, then a shape:
//!
//! * `N` any number, `B` that or bool, `F` floats without double, `R` with it,
//!   `h` float or half, `W` those or whole ones, `i` int or uint, `u`, `n`, `d`
//!   uint, int and double alone; an exclamation mark after the letter: only
//!   what is one of these already.
//! * `S`, `C` samplers of Direct3D 10, `s1` to `s4` of 9 (`s4`: cubes), `Z` is
//!   `S` with fxc's own mistake in its name; `x` a text, `y` anything, `Y` any
//!   number of anything.
//! * no shape: all shapes, the same for all parameters; `M` vectors, the same
//!   length for all; `NxN` and `NxM` matrices; a number: a vector so long;
//!   `.` a scalar and nothing else; `~`: as `1`, but not written.
//! * `>` in front: `out`; `@`: a place that is worked on, as it is; `:name` behind.
//!
//! Parameters that take floats have one kind of number together, the widest of
//! their arguments; `W` and whole ones each their own. Measured with fxc.

use crate::check::Check;
use crate::check::convert::narrows;
use crate::names::Name;
use crate::report::{Got, Span, Stop};
use crate::tree::{E, What};
use crate::types::{Kind, Scalar, Shape, Ty};
use alloc::string::String;
use alloc::vec::Vec;

use Scalar::*;

const NUMBERS: &[Scalar] = &[Float, Half, Double, Min10Float, Min16Float, Int, Uint, Min12Int, Min16Int, Min16Uint, Bool];
const REALS: &[Scalar] = &[Float, Half, Double, Min10Float, Min16Float];
const FLOATS: &[Scalar] = &[Float, Half, Min10Float, Min16Float];
const WORDS: &[Scalar] = &[Float, Half, Int, Uint];

/// More arguments no function of fxc's can have.
const MOST: usize = 9;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dims { Any, Alone, Vector, Fixed(u8), Square, Matrix }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Param<'a> {
    letter: u8,
    /// Nothing is converted into the kind it takes.
    strict: bool,
    out: bool,
    /// The argument stays what it is.
    keep: bool,
    dims: Dims,
    shown: &'a str, // the shape as written
    name: &'a str,
}

/// The parameters of a line.
pub fn params(line: &str) -> impl Iterator<Item = Param<'_>> {
    line.split_ascii_whitespace().map(param)
}

fn param(text: &str) -> Param<'_> {
    let (text, name) = text.split_once(':').unwrap_or((text, ""));
    let (out, text) = text.strip_prefix('>').map_or((false, text), |t| (true, t));
    let (keep, text) = text.strip_prefix('@').map_or((false, text), |t| (true, t));
    let letter = text.bytes().next().unwrap_or(b'y');
    let rest = text.get(1..).unwrap_or("");
    let (strict, shape) = rest.strip_prefix('!').map_or((false, rest), |t| (true, t));
    let (dims, shown) = match shape {
        "." => (Dims::Alone, ""),
        "~" => (Dims::Fixed(1), ""),
        "M" => (Dims::Vector, shape),
        "NxN" => (Dims::Square, shape),
        "NxM" => (Dims::Matrix, shape),
        "1" => (Dims::Fixed(1), shape),
        "2" => (Dims::Fixed(2), shape),
        "3" => (Dims::Fixed(3), shape),
        "4" => (Dims::Fixed(4), shape),
        _ => (Dims::Any, shape),
    };
    Param { letter, strict, out, keep, dims, shown, name }
}

impl Param<'_> {
    pub fn is_out(&self) -> bool {
        self.out
    }

    fn takes(&self) -> &'static [Scalar] {
        match self.letter {
            b'N' => &NUMBERS[..10],
            b'B' => NUMBERS,
            b'F' => FLOATS,
            b'R' => REALS,
            b'h' => &WORDS[..2],
            b'W' => WORDS,
            b'i' => &WORDS[2..],
            b'n' => &WORDS[2..3],
            b'u' => &WORDS[3..],
            b'd' => &REALS[2..3],
            _ => &[],
        }
    }

    fn text(&self) -> String {
        let mut s = String::from(if self.out { "out " } else { "" });
        match self.letter {
            b'S' => s += "SamplerState",
            b'C' => s += "SamplerComparisonState",
            b'Z' => s += "sampler1D",
            b's' => s += match self.shown {
                "1" => "sampler1D",
                "2" => "sampler2D",
                "3" => "sampler3D",
                _ => "samplerCUBE",
            },
            b'x' => s += "string",
            b'y' | b'Y' => s += "<unknown>",
            _ => {
                for (k, t) in self.takes().iter().enumerate() {
                    s += if k == 0 { "" } else { "|" };
                    s += t.name();
                    s += self.shown;
                }
            }
        }
        if !self.name.is_empty() {
            s += " ";
            s += self.name;
        }
        s
    }

    fn takes_object(&self, c: &Check, e: E) -> bool {
        let Some(o) = c.p.types.object(c.ty(e)) else { return false };
        match self.letter {
            b'S' | b'Z' => matches!(o.kind, Kind::SamplerState | Kind::Sampler),
            b'C' => o.kind == Kind::SamplerComparisonState,
            _ => matches!((o.kind, self.shown), (Kind::Sampler | Kind::SamplerState, _) | (Kind::Sampler1D, "1") | (Kind::Sampler2D, "2") | (Kind::Sampler3D, "3") | (Kind::SamplerCube, "4")),
        }
    }

    /// The kind a number of kind `s` becomes here; None: it cannot.
    fn becomes(&self, s: Scalar) -> Option<Scalar> {
        let takes = self.takes();
        if takes.contains(&s) || takes.contains(&s.settled()) {
            return Some(s.settled());
        }
        if self.strict {
            // A whole number that is written out is a float or a double as well.
            return takes.first().copied().filter(|&t| t != Double && (s == LitInt || s == LitFloat && t.is_float()));
        }
        takes.first().copied()
    }

    /// Whether the two have one kind of number together.
    fn goes_with(&self, other: &Param) -> bool {
        let group = |p: &Param| if p.letter == b'h' { b'F' } else { p.letter };
        group(self) == group(other) && !b"Wiund".contains(&self.letter)
    }
}

/// The kind of number two of them have together, where a function takes both.
pub fn join(a: Scalar, b: Scalar) -> Scalar {
    // Whole numbers and floats from narrow to wide; `half` goes with none but itself.
    const ORDER: [Scalar; 9] = [Min12Int, Min16Int, Min16Uint, Int, Uint, Min10Float, Min16Float, Float, Double];
    let at = |s| ORDER.iter().position(|&o| o == s).unwrap_or(0);
    match (a, b) {
        _ if a == b => a,
        (LitFloat, s) | (s, LitFloat) => match s {
            LitInt | Bool => if s == Bool { Float } else { LitFloat },
            s if s.is_float() => s,
            _ => Float,
        },
        (LitInt, Bool) | (Bool, LitInt) => LitInt,
        (LitInt, s) | (s, LitInt) => s,
        (Half, Double) | (Double, Half) => Double,
        (Half, _) | (_, Half) => Float,
        (Bool, s) | (s, Bool) => s,
        (Int, Min16Uint) | (Min16Uint, Int) => Uint,
        _ => if at(a) > at(b) { a } else { b },
    }
}

/// How arguments fit a line: what each number becomes (None: it is none), and
/// what all of them have together.
pub struct Fit {
    pub to: Vec<Option<(Scalar, Shape)>>,
    /// Of the parameters with the first one's letter.
    pub scalar: Scalar,
    pub shape: Shape,
}

/// How the matrices lie that functions answer with.
const BY_COLUMNS: Shape = Shape::Matrix { rows: 1, columns: 1, row: false };

/// The shape all have; scalars take any. None: a vector meets a matrix.
fn joined(shapes: impl Iterator<Item = Shape>) -> Option<Shape> {
    let mut all = Shape::One;
    for s in shapes {
        all = match (all, s) {
            (a, Shape::One) => a,
            (Shape::One, Shape::Matrix { rows, columns, .. }) => Shape::Matrix { rows, columns, row: false },
            (Shape::One, s) => s,
            (Shape::Vector(a), Shape::Vector(b)) => Shape::Vector(a.min(b)),
            (Shape::Matrix { rows, columns, .. }, Shape::Matrix { rows: r, columns: c, .. }) => Shape::Matrix { rows: rows.min(r), columns: columns.min(c), row: false },
            _ => return None,
        };
    }
    Some(all)
}

/// A matrix lies in memory as it did before.
pub fn lying_as(shape: Shape, before: Shape) -> Shape {
    match (shape, before) {
        (Shape::Matrix { rows, columns, .. }, Shape::Matrix { row, .. }) => Shape::Matrix { rows, columns, row },
        _ => shape,
    }
}

/// Whether something can be written there; a number that is written out counts,
/// since it has an error of its own.
fn gives_way(c: &Check, e: E) -> bool {
    let e = c.p.expr(e);
    match e.kind {
        _ if e.place => true,
        What::Convert(of) => c.p.expr(of).place,
        What::Constant => c.p.types.numeric(e.ty).is_some_and(|(s, _)| s.is_literal()),
        _ => false,
    }
}

/// None: the arguments do not fit.
pub fn fit(c: &Check, line: &str, args: &[E]) -> Option<Fit> {
    let list: Vec<Param> = params(line).collect();
    let open = list.last().is_some_and(|p| p.letter == b'Y');
    if args.len() != list.len() && !(open && args.len() + 1 >= list.len()) {
        return None;
    }
    let mut kinds: Vec<Option<(Scalar, Shape)>> = Vec::with_capacity(args.len());
    for (p, &e) in list.iter().zip(args) {
        kinds.push(match p.letter {
            b'y' | b'Y' => None,
            b'x' if c.ty(e) == Ty::TEXT => None,
            b'x' => return None,
            b'S' | b'C' | b'Z' | b's' => {
                if !p.takes_object(c, e) {
                    return None;
                }
                None
            }
            _ => {
                let (s, shape) = c.numeric(e)?;
                let fits = match (p.dims, shape) {
                    (_, Shape::One) | (Dims::Any, _) | (Dims::Vector, Shape::Vector(_)) | (Dims::Square | Dims::Matrix, Shape::Matrix { .. }) => true,
                    (Dims::Fixed(n), Shape::Vector(have)) => have >= n,
                    _ => false,
                };
                if !fits || p.out && !gives_way(c, e) {
                    return None;
                }
                Some((s, shape))
            }
        });
    }
    let shape = joined(list.iter().zip(&kinds).filter(|(p, _)| !matches!(p.dims, Dims::Alone | Dims::Fixed(_))).filter_map(|(_, k)| k.map(|k| k.1)))?;
    let shared = |of: &Param| list.iter().zip(&kinds).filter(|(p, _)| p.goes_with(of)).filter_map(|(_, k)| k.map(|k| k.0)).reduce(join);
    let mut to = Vec::with_capacity(args.len());
    for (p, k) in list.iter().zip(&kinds) {
        let Some((own, have)) = *k else {
            to.push(None);
            continue;
        };
        let scalar = p.becomes(shared(p).unwrap_or(own))?;
        let shape = match (p.dims, shape) {
            (Dims::Alone, _) => Shape::One,
            (Dims::Fixed(n), _) => Shape::Vector(n),
            (Dims::Vector, Shape::One) => Shape::Vector(1),
            (Dims::Square | Dims::Matrix, Shape::One) => Shape::Matrix { rows: 1, columns: 1, row: false },
            (Dims::Square, Shape::Matrix { rows, columns, .. }) => {
                let n = rows.min(columns);
                Shape::Matrix { rows: n, columns: n, row: false }
            }
            _ => shape,
        };
        to.push(Some((scalar, lying_as(shape, have))));
    }
    to.resize(args.len(), None);
    // What the first has says what the result has.
    let first = list.iter().zip(&to).find_map(|(p, t)| t.map(|t| (t.0, if matches!(p.dims, Dims::Alone | Dims::Fixed(_)) { shape } else { t.1 })));
    let (scalar, shape) = first.unwrap_or((Float, shape));
    Some(Fit { to, scalar, shape: lying_as(shape, BY_COLUMNS) })
}

/// An argument for `out`, for a value of kind `to`.
fn out(c: &mut Check, at: Span, name: Name, e: E, to: (Scalar, Shape)) -> Got<E> {
    if c.p.expr(e).kind == What::Constant {
        return Err(c.report.error(at, 3025, format_args!("l-value specifies const object")));
    }
    let Some((s, have)) = c.numeric(e) else { return Ok(e) };
    let ty = c.p.types.number(to.0, lying_as(to.1, have));
    let same = match (have, to.1) {
        (Shape::Matrix { rows, columns, .. }, Shape::Matrix { rows: r, columns: k, .. }) => (rows, columns) == (r, k),
        (a, b) => a == b || a.count() == 1 && b.count() == 1,
    };
    let who = c.names.text(name);
    if !same {
        let (from, to) = (c.type_name(ty), c.type_name(c.ty(e)));
        let how = if have == Shape::One { "convert" } else { "implicitly convert" };
        return Err(c.report.error(at, 3017, format_args!("'{who}': cannot {how} output parameter from '{from}' to '{to}'")));
    }
    if narrows(to.0, s) {
        c.report.warning(at, 3205, format_args!("'{who}': conversion from larger type to smaller, possible loss of data"))?;
    }
    c.out_argument(e, ty)
}

/// The arguments as the function takes them. None: one has no conversion.
pub fn convert(c: &mut Check, at: Span, name: Name, line: &str, args: &[E], fit: &Fit) -> Got<Option<Vec<E>>> {
    let mut all = Vec::with_capacity(args.len());
    let mut list = params(line);
    for (&e, to) in args.iter().zip(&fit.to) {
        let (writes, keep) = list.next().map_or((false, false), |p| (p.out, p.keep));
        if keep && c.p.expr(e).place {
            c.writes(at, e)?;
        }
        all.push(match *to {
            Some(_) if keep => e,
            None => e,
            Some(to) if writes => out(c, at, name, e, to)?,
            Some((scalar, shape)) => {
                let ty = c.p.types.number(scalar, shape);
                match c.converted(at, e, ty, Some(name))? {
                    Some(e) => e,
                    None => return Ok(None),
                }
            }
        });
    }
    Ok(Some(all))
}

/// Too many arguments for any.
pub fn limit(c: &mut Check, at: Span, name: Name, count: usize, method: bool) -> Got<()> {
    if count <= MOST {
        return Ok(());
    }
    let (who, what) = (c.names.text(name), if method { "methods" } else { "functions" });
    Err(c.report.error(at, 3013, format_args!("'{who}': intrinsic {what} are limited to no more than {MOST} parameters ({count} given)")))
}

/// Nothing fits: the list of what would. `of`: a method's object and a dot.
pub fn refuse<'a>(c: &mut Check, at: Span, name: Name, count: usize, of: Option<&str>, lines: impl Iterator<Item = &'a str>) -> Stop {
    let (who, what) = (c.names.text(name), if of.is_some() { "method" } else { "function" });
    c.report.error(at, 3013, format_args!("'{who}': no matching {count} parameter intrinsic {what}"));
    let mut last = c.report.error(at, 3013, format_args!("Possible intrinsic {what}s are:"));
    for line in lines {
        let mut words = String::new();
        for (k, p) in params(line).enumerate() {
            words += if k == 0 { "" } else { ", " };
            words += &p.text();
        }
        last = c.report.error(at, 3013, format_args!("    {}{who}({words})", of.unwrap_or("")));
    }
    last
}
