//! The listing of a program, letter by letter as Microsoft's disassembler
//! writes it: programs show it, and tests compare the two.

use crate::token::*;
use crate::{Opcode, Reads};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Display, Formatter, Write};
use opos_gputypes::shader::Stage;

/// No line is moved in further than this.
const DEEP: usize = 32;
const LETTERS: [char; 4] = ['x', 'y', 'z', 'w'];

fn letters(mask: u8) -> impl Iterator<Item = char> {
    LETTERS.into_iter().enumerate().filter(move |(k, _)| mask >> k & 1 != 0).map(|(_, l)| l)
}

fn register(file: File) -> &'static str {
    match file {
        File::Temp => "r",
        File::Input => "v",
        File::Output => "o",
        File::IndexableTemp => "x",
        File::Immediate32 => "l",
        File::Immediate64 => "d",
        File::Sampler => "s",
        File::Resource => "t",
        File::ConstantBuffer => "cb",
        File::ImmediateConstantBuffer => "icb",
        File::Label => "label",
        File::PrimitiveId => "vPrim",
        File::OutputDepth => "oDepth",
        File::Null => "null",
        File::Rasterizer => "rasterizer",
        File::OutputCoverage => "oMask",
        File::Stream => "m",
        File::FunctionBody => "fb",
        File::FunctionTable => "ft",
        File::Interface => "fp",
        File::FunctionInput => "fi",
        File::FunctionOutput => "fo",
        File::OutputControlPointId => "vOutputControlPointID",
        File::ForkInstanceId => "vForkInstanceID",
        File::JoinInstanceId => "vJoinInstanceID",
        File::InputControlPoint => "vicp",
        File::OutputControlPoint => "vocp",
        File::PatchConstant => "vpc",
        File::DomainPoint => "vDomain",
        File::This => "this",
        File::Storage => "u",
        File::Shared => "g",
        File::ThreadId => "vThreadID",
        File::ThreadGroupId => "vThreadGroupID",
        File::ThreadIdInGroup => "vThreadIDInGroup",
        File::InputCoverage => "vCoverage",
        File::ThreadIndexInGroup => "vThreadIDInGroupFlattened",
        File::GsInstanceId => "vGSInstanceID",
        File::OutputDepthGe => "oDepthGE",
        File::OutputDepthLe => "oDepthLE",
        File::CycleCounter => "vCycleCounter",
        File::OutputStencil => "oStencilRef",
        File::InnerCoverage => "vInnerCoverage",
    }
}

/// What the numbers of a literal are taken for.
#[derive(Clone, Copy, PartialEq)]
enum Literal {
    Float,
    Int,
    Double,
    /// The instruction only moves them; they may be anything.
    Any,
}

/// How an operand's surroundings show it.
#[derive(Clone, Copy)]
struct Style {
    literal: Literal,
    /// The precision of the result, where the operand is a number of its kind.
    result: Option<u8>,
    ranges: bool,
    hex: bool,
}

/// Beyond this an integer is easier to read by its bits.
const GREAT: i32 = 10_000;

struct Number(u32, Literal, bool);

impl Display for Number {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Number(w, literal, hex) = *self;
        let float = f32::from_bits(w);
        let small = (-GREAT..=GREAT).contains(&(w as i32));
        match literal {
            _ if hex => write!(f, "0x{w:08x}"),
            Literal::Float | Literal::Double => decimal(float.into(), 1 << 29, f),
            _ if small => write!(f, "{}", w as i32),
            Literal::Any if float.is_normal() || w == 1 << 31 => decimal(float.into(), 1 << 29, f),
            _ => write!(f, "0x{w:08x}"),
        }
    }
}

/// As C's `%f` of old wrote it, down to what is no number. `least`: the value
/// of a number's lowest bit, in units of a double's.
fn decimal(n: f64, least: u64, f: &mut Formatter) -> fmt::Result {
    let quiet = n.to_bits() >> 51 & 1 != 0;
    let bare = n.to_bits() & ((1 << 51) - least) == 0;
    f.write_str(if !n.is_finite() && n.is_sign_negative() { "-" } else { "" })?;
    match n {
        _ if n.is_infinite() => f.write_str("1.#INF00"),
        _ if n.is_nan() && n.is_sign_negative() && quiet && bare => f.write_str("1.#IND00"),
        _ if n.is_nan() => f.write_str("1.#QNAN0"),
        _ => write!(f, "{n:.6}"),
    }
}

/// What operand `k` of an instruction is, if it is a literal.
fn literal(op: Opcode, k: usize) -> Literal {
    use Opcode::*;
    match op {
        Mov | MovC | SwapC | StoreUavTyped => Literal::Any,
        StoreRaw if k >= 2 => Literal::Any,
        StoreStructured if k >= 3 => Literal::Any,
        Gather4PoC | Gather4PoCS => Literal::Int, // what is compared, too
        Gather4Po if k == 2 => Literal::Int, // texels
        Gather4PoS if k == 3 => Literal::Int,
        _ if k < op.operands().0 => Literal::Int, // places
        _ => match op.reads() {
            Reads::Float => Literal::Float,
            Reads::Int => Literal::Int,
            Reads::Double => Literal::Double,
        },
    }
}

/// Whether operand `k` is a number of the result's kind, whose precision the
/// listing says beside its own.
fn converts(op: Opcode, k: usize) -> bool {
    use Opcode::*;
    match op {
        MovC => k > 1,
        IShl | IShr | UShr | Bfi => k == 1,
        Mov | Add | Mul | Mad | Div | Min | Max | Dp2 | Dp3 | Dp4 | Exp | Log | Sqrt | Rsq | Rcp | Frc | RoundNe | RoundNi | RoundPi | RoundZ | SinCos => true,
        IAdd | IMad | IMul | UMul | UMad | UDiv | IMin | IMax | UMin | UMax | INeg | And | Or | Xor | Not => true,
        DerivRtx | DerivRty | DerivRtxCoarse | DerivRtxFine | DerivRtyCoarse | DerivRtyFine => true,
        _ => false,
    }
}

fn precision(p: u8) -> &'static str {
    match p {
        precision::FLOAT16 => "min16f",
        precision::FLOAT10 => "min2_8f",
        precision::SINT16 => "min16i",
        precision::UINT16 => "min16u",
        _ => "def32",
    }
}

struct Shown<'a>(&'a Operand, Style);

impl Display for Shown<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Shown(o, style) = *self;
        if o.negate {
            f.write_char('-')?;
        }
        if o.absolute {
            f.write_char('|')?;
        }
        match o.file {
            File::Immediate32 => {
                f.write_str("l(")?;
                let between = if style.literal == Literal::Any { "," } else { ", " };
                for (k, &w) in o.words.iter().enumerate() {
                    write!(f, "{}{}", if k > 0 { between } else { "" }, Number(w, style.literal, style.hex))?;
                }
                f.write_char(')')?;
            }
            File::Immediate64 => {
                f.write_str("d(")?;
                if style.hex {
                    o.words.iter().enumerate().try_for_each(|(k, &w)| write!(f, "{}0x{w:08x}", if k > 0 { ", " } else { "" }))?;
                    return f.write_char(')');
                }
                for (k, w) in o.words.as_chunks::<2>().0.iter().enumerate() {
                    f.write_str(if k > 0 { ", " } else { "" })?;
                    decimal(f64::from_bits(u64::from(w[1]) << 32 | u64::from(w[0])), 1, f)?;
                    f.write_char('l')?;
                }
                f.write_char(')')?;
            }
            file => {
                let name = register(file);
                // A resource is called by the number of its range, then by its register.
                let ranged = style.ranges && matches!(file, File::Resource | File::Sampler | File::Storage | File::ConstantBuffer);
                if ranged {
                    name.chars().try_for_each(|c| f.write_char(c.to_ascii_uppercase()))?;
                } else {
                    f.write_str(name)?;
                }
                // Where the first index is a plain number it belongs to the name.
                let joined = !matches!(file, File::ImmediateConstantBuffer | File::This | File::InputControlPoint | File::OutputControlPoint) && !(file == File::Input && o.index.len() > 1);
                for (k, i) in o.index.iter().enumerate() {
                    match &i.plus {
                        None if k == 0 && joined => write!(f, "{}", i.base)?,
                        None => write!(f, "[{}]", i.base)?,
                        Some(p) => write!(f, "[{} + {}]", Shown(p, Style { result: None, ..style }), i.base)?,
                    }
                }
            }
        }
        match o.select {
            _ if matches!(o.file, File::Immediate32 | File::Immediate64) => {}
            Select::None | Select::One => {}
            Select::Mask(0) => {}
            Select::Mask(m) => {
                f.write_char('.')?;
                letters(m).try_for_each(|l| f.write_char(l))?;
            }
            Select::Swizzle(s) => {
                f.write_char('.')?;
                s.iter().try_for_each(|&k| f.write_char(LETTERS[usize::from(k & 3)]))?;
            }
            Select::Of(k) => write!(f, ".{}", LETTERS[usize::from(k & 3)])?,
        }
        if o.absolute {
            f.write_char('|')?;
        }
        match style.result {
            Some(result) if result != o.precision => write!(f, " {{{} as {}}}", precision(o.precision), precision(result))?,
            _ if o.precision != 0 => write!(f, " {{{}}}", precision(o.precision))?,
            _ => {}
        }
        f.write_str(if o.non_uniform { " { nonuniform }" } else { "" })
    }
}

fn dimension(d: Dimension) -> &'static str {
    match d {
        Dimension::Unknown => "unknown",
        Dimension::Buffer => "buffer",
        Dimension::Texture1D => "texture1d",
        Dimension::Texture2D => "texture2d",
        Dimension::Texture2DMs => "texture2dms",
        Dimension::Texture3D => "texture3d",
        Dimension::Cube => "texturecube",
        Dimension::Texture1DArray => "texture1darray",
        Dimension::Texture2DArray => "texture2darray",
        Dimension::Texture2DMsArray => "texture2dmsarray",
        Dimension::CubeArray => "texturecubearray",
        Dimension::Raw => "raw_buffer",
        Dimension::Structured => "structured_buffer",
    }
}

struct Returns([Return; 4]);

impl Display for Returns {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        for (k, r) in self.0.iter().enumerate() {
            f.write_str(if k == 0 { "(" } else { "," })?;
            f.write_str(match r {
                Return::Unorm => "unorm",
                Return::Snorm => "snorm",
                Return::Sint => "sint",
                Return::Uint => "uint",
                Return::Float => "float",
                Return::Mixed => "mixed",
                Return::Double => "double",
                Return::Continued => "<continued>",
                Return::Unused => "unused",
            })?;
        }
        f.write_char(')')
    }
}

fn name(n: Name) -> &'static str {
    match n {
        Name::Undefined => "undefined",
        Name::Position => "position",
        Name::ClipDistance => "clip_distance",
        Name::CullDistance => "cull_distance",
        Name::RenderTargetArrayIndex => "rendertarget_array_index",
        Name::ViewportArrayIndex => "viewport_array_index",
        Name::VertexId => "vertex_id",
        Name::PrimitiveId => "primitive_id",
        Name::InstanceId => "instance_id",
        Name::IsFrontFace => "is_front_face",
        Name::SampleIndex => "sampleIndex",
        Name::QuadU0Edge => "finalQuadUeq0EdgeTessFactor",
        Name::QuadV0Edge => "finalQuadVeq0EdgeTessFactor",
        Name::QuadU1Edge => "finalQuadUeq1EdgeTessFactor",
        Name::QuadV1Edge => "finalQuadVeq1EdgeTessFactor",
        Name::QuadUInside => "finalQuadUInsideTessFactor",
        Name::QuadVInside => "finalQuadVInsideTessFactor",
        Name::TriUEdge => "finalTriUeq0EdgeTessFactor",
        Name::TriVEdge => "finalTriVeq0EdgeTessFactor",
        Name::TriWEdge => "finalTriWeq0EdgeTessFactor",
        Name::TriInside => "finalTriInsideTessFactor",
        Name::LineDetail => "finalLineDetailTessFactor",
        Name::LineDensity => "finalLineDensityTessFactor",
    }
}

struct Registers<'a>(&'a str, &'a Range, bool);

impl Display for Registers<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Registers(letter, r, ranges) = *self;
        if !ranges {
            return write!(f, "{letter}{}", r.id);
        }
        letter.chars().try_for_each(|c| f.write_char(c.to_ascii_uppercase()))?;
        write!(f, "{}[{}:", r.id, r.low)?;
        if r.high == u32::MAX { f.write_str("*]") } else { write!(f, "{}]", r.high) }
    }
}

struct Space<'a>(&'a Range, bool);

impl Display for Space<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        if self.1 { write!(f, ", space={}", self.0.space) } else { Ok(()) }
    }
}

struct Storage(u32);

impl Display for Storage {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        for (bit, text) in [(storage::COHERENT, "_glc"), (storage::ORDERED, "_rov"), (storage::COUNTER, "_opc")] {
            f.write_str(if self.0 & bit != 0 { text } else { "" })?;
        }
        Ok(())
    }
}

struct List<'a>(&'a str, &'a [u32]);

impl Display for List<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_char('{')?;
        for (k, n) in self.1.iter().enumerate() {
            write!(f, "{}{}{n}", if k > 0 { ", " } else { "" }, self.0)?;
        }
        f.write_char('}')
    }
}

fn given(g: Given) -> (&'static str, &'static str, &'static str) {
    match g {
        Given::Plain => ("", "", ""),
        Given::Made(n) => ("_sgv", ", ", name(n)),
        Given::Read(n) => ("_siv", ", ", name(n)),
    }
}

fn declare(d: &Declare, ranges: bool, f: &mut dyn Write) -> fmt::Result {
    let style = Style { literal: Literal::Int, result: None, ranges, hex: false };
    let pick = |names: &[&'static str], n: u32| names.get(n as usize).copied().unwrap_or("undefined");
    match d {
        Declare::Flags(w) => {
            f.write_str("dcl_globalFlags")?;
            let all = [
                "refactoringAllowed",
                "enableDoublePrecisionFloatOps",
                "forceEarlyDepthStencil",
                "enableRawAndStructuredBuffers",
                "skipOptimization",
                "enableMinimumPrecision",
                "enable11_1DoubleExtensions",
                "enable11_1ShaderExtensions",
                "allResourcesBound",
            ];
            let mut first = true;
            if w >> 11 & 0x1ff == 0 {
                f.write_str("none")?;
            }
            for (_, text) in all.iter().enumerate().filter(|(k, _)| w >> (11 + k) & 1 != 0) {
                write!(f, "{}{text}", if first { " " } else { " | " })?;
                first = false;
            }
            Ok(())
        }
        Declare::Resource { range, dimension: d, samples, returns } => {
            write!(f, "dcl_resource_{}", dimension(*d))?;
            if matches!(d, Dimension::Texture2DMs | Dimension::Texture2DMsArray) {
                write!(f, "({samples})")?;
            }
            write!(f, " {} {}{}", Returns(*returns), Registers("t", range, ranges), Space(range, ranges))
        }
        Declare::ResourceRaw(range) => write!(f, "dcl_resource_raw {}{}", Registers("t", range, ranges), Space(range, ranges)),
        Declare::ResourceStructured { range, stride } => write!(f, "dcl_resource_structured {}, {stride}{}", Registers("t", range, ranges), Space(range, ranges)),
        Declare::Storage { range, dimension: d, returns, flags } => write!(f, "dcl_uav_typed_{}{} {} {}{}", dimension(*d), Storage(*flags), Returns(*returns), Registers("u", range, ranges), Space(range, ranges)),
        Declare::StorageRaw { range, flags } => write!(f, "dcl_uav_raw{} {}{}", Storage(*flags), Registers("u", range, ranges), Space(range, ranges)),
        Declare::StorageStructured { range, stride, flags } => write!(f, "dcl_uav_structured{} {}, {stride}{}", Storage(*flags), Registers("u", range, ranges), Space(range, ranges)),
        Declare::ConstantBuffer { range, size, dynamic } => {
            let how = if *dynamic { "dynamicIndexed" } else { "immediateIndexed" };
            write!(f, "dcl_constantbuffer {}[{size}], {how}{}", Registers("CB", range, ranges), Space(range, ranges))
        }
        Declare::Sampler { range, mode } => write!(f, "dcl_sampler {}, mode_{}{}", Registers("s", range, ranges), pick(&["default", "comparison", "mono"], (*mode).into()), Space(range, ranges)),
        Declare::Input { register, interpolation, given: g } => {
            let (more, comma, name) = given(*g);
            write!(f, "dcl_input{}{more}", if interpolation.is_some() { "_ps" } else { "" })?;
            f.write_str(match interpolation {
                None | Some(Interpolation::Undefined) => "",
                Some(Interpolation::Constant) => " constant",
                Some(Interpolation::Linear) => " linear",
                Some(Interpolation::LinearCentroid) => " linear centroid",
                Some(Interpolation::LinearNoPerspective) => " linear noperspective",
                Some(Interpolation::LinearNoPerspectiveCentroid) => " linear noperspective centroid",
                Some(Interpolation::LinearSample) => " linear sample",
                Some(Interpolation::LinearNoPerspectiveSample) => " linear noperspective sample",
            })?;
            write!(f, " {}{comma}{name}", Shown(register, style))
        }
        Declare::Output { register, given: g } => {
            let (more, comma, name) = given(*g);
            write!(f, "dcl_output{more} {}{comma}{name}", Shown(register, style))
        }
        Declare::IndexRange { first, count } => write!(f, "dcl_indexrange {} {count}", Shown(first, style)),
        Declare::Temps(n) => write!(f, "dcl_temps {n}"),
        Declare::IndexableTemp { register, size, components } => write!(f, "dcl_indexableTemp x{register}[{size}], {components}"),
        Declare::GsInput(n) if *n >= 8 => write!(f, "dcl_inputprimitive patch{} ", n - 7),
        Declare::GsInput(n) => write!(f, "dcl_inputprimitive {} ", pick(&["undefined", "point", "line", "triangle", "undefined", "undefined", "lineadj", "triangleadj"], *n)),
        Declare::GsOutput(n) => write!(f, "dcl_outputtopology {} ", pick(&["undefined", "pointlist", "linelist", "linestrip", "trianglelist", "trianglestrip"], *n)),
        Declare::MostVertices(n) => write!(f, "dcl_maxout {n}"),
        Declare::GsInstances(n) => write!(f, "dcl_gsinstances {n}"),
        Declare::Stream(o) => write!(f, "dcl_stream {}", Shown(o, style)),
        Declare::FunctionBody(n) => write!(f, "dcl_function_body fb{n}"),
        Declare::FunctionTable { id, bodies } => write!(f, "dcl_function_table ft{id} = {}", List("fb", bodies)),
        Declare::Interface { id, dynamic, functions, count, tables } => write!(f, "dcl_interface{} fp{id}[{count}][{functions}] = {}", if *dynamic { "_dynamicindexed" } else { "" }, List("ft", tables)),
        Declare::InputPoints(n) => write!(f, "dcl_input_control_point_count {n}"),
        Declare::OutputPoints(n) => write!(f, "dcl_output_control_point_count {n}"),
        Declare::Domain(n) => write!(f, "dcl_tessellator_domain {}", pick(&["domain_undefined", "domain_isoline", "domain_tri", "domain_quad"], *n)),
        Declare::Partitioning(n) => write!(f, "dcl_tessellator_partitioning {}", pick(&["partitioning_undefined", "partitioning_integer", "partitioning_pow2", "partitioning_fractional_odd", "partitioning_fractional_even"], *n)),
        Declare::TessellatorOutput(n) => write!(f, "dcl_tessellator_output_primitive {}", pick(&["output_undefined", "output_point", "output_line", "output_triangle_cw", "output_triangle_ccw"], *n)),
        Declare::GreatestFactor(n) => write!(f, "dcl_hs_max_tessfactor l({:?})", f32::from_bits(*n)),
        Declare::ForkInstances(n) => write!(f, "dcl_hs_fork_phase_instance_count {n}"),
        Declare::JoinInstances(n) => write!(f, "dcl_hs_join_phase_instance_count {n}"),
        Declare::Group([x, y, z]) => write!(f, "dcl_thread_group {x}, {y}, {z}"),
        Declare::SharedRaw { register, bytes } => write!(f, "dcl_tgsm_raw g{register}, {bytes}"),
        Declare::SharedStructured { register, stride, count } => write!(f, "dcl_tgsm_structured g{register}, {stride}, {count}"),
    }
}

fn inst(i: &Inst, ranges: bool, hex: bool, f: &mut dyn Write) -> fmt::Result {
    f.write_str(i.op.name())?;
    match i.op {
        Opcode::BreakC | Opcode::CallC | Opcode::ContinueC | Opcode::RetC | Opcode::If | Opcode::Discard => f.write_str(if i.nonzero() { "_nz" } else { "_z" })?,
        Opcode::ResInfo | Opcode::SampleInfo => {}
        Opcode::Sync => {
            for (bit, text) in [(sync::STORAGE, "_uglobal"), (sync::STORAGE_GROUP, "_ugroup"), (sync::SHARED, "_g"), (sync::THREADS, "_t")] {
                f.write_str(if i.sync() & bit != 0 { text } else { "" })?;
            }
        }
        _ if i.saturate() => f.write_str("_sat")?,
        _ => {}
    }
    f.write_str(if i.offset.is_some() { "_aoffimmi" } else { "" })?;
    f.write_str(if i.resource.is_some() { "_indexable" } else { "" })?;
    // The mark for precise components has other meanings in instructions of flow.
    match i.precise() {
        0 => {}
        _ if i.op == Opcode::Sync => {}
        15 => f.write_str(" [precise]")?,
        m => {
            f.write_str(" [precise(")?;
            letters(m).try_for_each(|l| f.write_char(l))?;
            f.write_str(")]")?;
        }
    }
    if let Some([x, y, z]) = i.offset {
        write!(f, "({x},{y},{z})")?;
    }
    if let Some((d, stride)) = i.resource {
        write!(f, "({}", dimension(d))?;
        if d == Dimension::Structured {
            write!(f, ", stride={stride}")?;
        }
        f.write_char(')')?;
    }
    if let Some(r) = i.returns {
        write!(f, "{}", Returns(r))?;
    }
    match i.op {
        Opcode::ResInfo => f.write_str(["", "_rcpFloat", "_uint", "_?"][i.returns_as() as usize])?,
        Opcode::SampleInfo => f.write_str(if i.returns_as() & 1 != 0 { "_uint" } else { "" })?,
        _ => {}
    }
    let to = i.op.operands().0;
    for (k, o) in i.operands.iter().enumerate() {
        let result = if k >= to && converts(i.op, k) { i.operands.first().map(|to| to.precision) } else { None };
        write!(f, "{}{}", if k == 0 { " " } else { ", " }, Shown(o, Style { literal: literal(i.op, k), result, ranges, hex }))?;
        if i.op == Opcode::InterfaceCall {
            write!(f, "[{}]", i.function)?;
        }
    }
    Ok(())
}

/// What a line of the listing is of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineOf {
    Version,
    Declaration,
    Instruction,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line {
    pub of: LineOf,
    /// Where in the bytecode it stands, in bytes.
    pub at: usize,
    /// More than one line for constants; without the last line's end.
    pub text: String,
}

/// Rows of four words, one below the other.
fn constants(words: &[u32], hex: bool, f: &mut dyn Write) -> fmt::Result {
    f.write_str("dcl_immediateConstantBuffer { ")?;
    for (k, w) in words.as_chunks::<4>().0.iter().enumerate() {
        let w = w.map(|w| Number(w, Literal::Any, hex));
        write!(f, "{}{{ {}, {}, {}, {}}}", if k > 0 { ",\n                              " } else { "" }, w[0], w[1], w[2], w[3])?;
    }
    f.write_str(" }")
}

impl Code {
    /// The listing, line by line. `hex`: numbers by their bits.
    pub fn lines(&self, hex: bool) -> Vec<Line> {
        let stage = match self.stage {
            Stage::Pixel => "ps",
            Stage::Vertex => "vs",
            Stage::Geometry => "gs",
            Stage::Hull => "hs",
            Stage::Domain => "ds",
            Stage::Compute => "cs",
        };
        let mut all = Vec::with_capacity(self.tokens.len() + 1);
        all.push(Line { of: LineOf::Version, at: 0, text: alloc::format!("{stage}_{}_{}", self.major, self.minor) });
        let (mut deep, mut at) = (0usize, 8);
        for t in &self.tokens {
            let mut text = String::new();
            // A String takes everything.
            let (of, _) = match t {
                Token::Do(i) => {
                    if matches!(i.op, Opcode::EndIf | Opcode::EndLoop | Opcode::EndSwitch | Opcode::Else) {
                        deep = deep.saturating_sub(1);
                    }
                    (0..deep.min(DEEP)).for_each(|_| text.push_str("  "));
                    let done = inst(i, self.has_ranges(), hex, &mut text);
                    if i.operands.is_empty() && i.op != Opcode::Sync {
                        text.push(' ');
                    }
                    if matches!(i.op, Opcode::If | Opcode::Loop | Opcode::Switch | Opcode::Else) {
                        deep += 1;
                    }
                    (if i.op == Opcode::HsDecls { LineOf::Declaration } else { LineOf::Instruction }, done)
                }
                Token::Declare(d) => (LineOf::Declaration, declare(d, self.has_ranges(), &mut text)),
                Token::Constants(words) => (LineOf::Declaration, constants(words, hex, &mut text)),
                Token::Data(class, words) => (LineOf::Declaration, write!(text, "data {class}, {} words", words.len())),
            };
            all.push(Line { of, at, text });
            at += 4 * crate::encode::token(t, self.has_ranges()).len();
        }
        all
    }

    /// The listing.
    pub fn show(&self) -> String {
        let mut all = String::new();
        self.lines(false).iter().for_each(|l| {
            all.push_str(&l.text);
            all.push('\n');
        });
        all
    }
}
