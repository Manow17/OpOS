//! The listing of a program, in the words of Microsoft's disassembler, so that
//! the two can be compared line by line.

use crate::token::*;
use crate::{Opcode, Reads};
use alloc::string::String;
use core::fmt::{self, Display, Formatter, Write};
use opos_gputypes::shader::Stage;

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

/// How an operand's surroundings show it.
#[derive(Clone, Copy)]
struct Style {
    reads: Reads,
    ranges: bool,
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
                for (k, &w) in o.words.iter().enumerate() {
                    f.write_str(if k > 0 { ", " } else { "" })?;
                    match style.reads {
                        Reads::Int => write!(f, "{}", w as i32)?,
                        _ => write!(f, "{:?}", f32::from_bits(w))?,
                    }
                }
                f.write_char(')')?;
            }
            File::Immediate64 => {
                f.write_str("d(")?;
                for (k, w) in o.words.as_chunks::<2>().0.iter().enumerate() {
                    write!(f, "{}{:?}l", if k > 0 { ", " } else { "" }, f64::from_bits(u64::from(w[1]) << 32 | u64::from(w[0])))?;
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
                        Some(p) => write!(f, "[{} + {}]", Shown(p, style), i.base)?,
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
        f.write_str(match o.precision {
            precision::FLOAT16 => " {min16f}",
            precision::FLOAT10 => " {min2_8f}",
            precision::SINT16 => " {min16i}",
            precision::UINT16 => " {min16u}",
            _ => "",
        })?;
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
            return write!(f, "{}{}", if letter == "CB" { "cb" } else { letter }, r.id);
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
    let style = Style { reads: Reads::Int, ranges };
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
        Declare::GsInput(n) if *n >= 8 => write!(f, "dcl_inputprimitive patch{}", n - 7),
        Declare::GsInput(n) => write!(f, "dcl_inputprimitive {}", pick(&["undefined", "point", "line", "triangle", "undefined", "undefined", "lineadj", "triangleadj"], *n)),
        Declare::GsOutput(n) => write!(f, "dcl_outputtopology {}", pick(&["undefined", "pointlist", "linelist", "linestrip", "trianglelist", "trianglestrip"], *n)),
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

fn inst(i: &Inst, ranges: bool, f: &mut dyn Write) -> fmt::Result {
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
        // Offsets and places are integers, whatever is read there.
        let reads = if k >= to { i.op.reads() } else { Reads::Int };
        write!(f, "{}{}", if k == 0 { " " } else { ", " }, Shown(o, Style { reads, ranges }))?;
        if i.op == Opcode::InterfaceCall {
            write!(f, "[{}]", i.function)?;
        }
    }
    Ok(())
}

impl Display for Code {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let stage = match self.stage {
            Stage::Pixel => "ps",
            Stage::Vertex => "vs",
            Stage::Geometry => "gs",
            Stage::Hull => "hs",
            Stage::Domain => "ds",
            Stage::Compute => "cs",
        };
        writeln!(f, "{stage}_{}_{}", self.major, self.minor)?;
        let mut deep = 0usize;
        for t in &self.tokens {
            match t {
                Token::Do(i) => {
                    if matches!(i.op, Opcode::EndIf | Opcode::EndLoop | Opcode::EndSwitch | Opcode::Else) {
                        deep = deep.saturating_sub(1);
                    }
                    (0..deep.min(32)).try_for_each(|_| f.write_str("  "))?;
                    inst(i, self.has_ranges(), f)?;
                    if matches!(i.op, Opcode::If | Opcode::Loop | Opcode::Switch | Opcode::Else) {
                        deep += 1;
                    }
                }
                Token::Declare(d) => declare(d, self.has_ranges(), f)?,
                Token::Constants(words) => {
                    f.write_str("dcl_immediateConstantBuffer {")?;
                    for (k, w) in words.as_chunks::<4>().0.iter().enumerate() {
                        let w = w.map(f32::from_bits);
                        write!(f, "{} {{{:?}, {:?}, {:?}, {:?}}}", if k > 0 { "," } else { "" }, w[0], w[1], w[2], w[3])?;
                    }
                    f.write_str(" }")?;
                }
                Token::Data(class, words) => write!(f, "data {class}, {} words", words.len())?,
            }
            f.write_char('\n')?;
        }
        Ok(())
    }
}

impl Code {
    /// The listing.
    pub fn show(&self) -> String {
        alloc::format!("{self}")
    }
}
