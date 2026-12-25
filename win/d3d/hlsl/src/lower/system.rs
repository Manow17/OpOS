//! System values: which there are, who takes and gives them, and as what.

use super::signature::{Leaf, Side};
use crate::check::Entry;
use crate::report::{Got, Report};
use crate::types::Scalar;
use alloc::format;
use alloc::string::String;
use opos_gputypes::shader::{self, Domain, Stage, SysValue};

/// The system values: name, D3D_NAME's number (0: as the container has it).
pub const SYSTEM: [(&str, u32); 26] = [
    ("SV_Position", 1),
    ("SV_ClipDistance", 2),
    ("SV_CullDistance", 3),
    ("SV_RenderTargetArrayIndex", 4),
    ("SV_ViewportArrayIndex", 5),
    ("SV_VertexID", 6),
    ("SV_PrimitiveID", 7),
    ("SV_InstanceID", 8),
    ("SV_IsFrontFace", 9),
    ("SV_SampleIndex", 10),
    ("SV_TessFactor", 11),
    ("SV_InsideTessFactor", 12),
    ("SV_Target", 0),
    ("SV_Depth", 0),
    ("SV_DepthGreaterEqual", 0),
    ("SV_DepthLessEqual", 0),
    ("SV_Coverage", 0),
    ("SV_StencilRef", 0),
    ("SV_GSInstanceID", 0),
    ("SV_OutputControlPointID", 0),
    ("SV_DomainLocation", 0),
    ("SV_DispatchThreadID", 0),
    ("SV_GroupID", 0),
    ("SV_GroupThreadID", 0),
    ("SV_GroupIndex", 0),
    ("SV_InnerCoverage", 0),
];

/// Which system values a stage takes and gives.
pub fn allowed(entry: &Entry, side: Side, name: &str) -> bool {
    let stage = entry.stage;
    if entry.model.0 < 5 && matches!(name, "SV_DepthGreaterEqual" | "SV_DepthLessEqual") {
        return false;
    }
    let raster = ["SV_Position", "SV_ClipDistance", "SV_CullDistance"];
    let layers = ["SV_RenderTargetArrayIndex", "SV_ViewportArrayIndex"];
    let list: &[&str] = match (stage, side) {
        (Stage::Vertex, Side::In) => &["SV_VertexID", "SV_InstanceID"],
        (Stage::Pixel, Side::In) => &["SV_IsFrontFace", "SV_SampleIndex", "SV_PrimitiveID", "SV_Coverage", "SV_InnerCoverage", "SV_RenderTargetArrayIndex", "SV_ViewportArrayIndex"],
        (Stage::Pixel, _) => return ["SV_Target", "SV_Depth", "SV_DepthGreaterEqual", "SV_DepthLessEqual", "SV_Coverage", "SV_StencilRef"].contains(&name),
        (Stage::Geometry, Side::In) => &["SV_PrimitiveID", "SV_GSInstanceID", "SV_InstanceID", "SV_VertexID"],
        (Stage::Geometry, _) => &["SV_PrimitiveID", "SV_IsFrontFace"],
        (Stage::Hull, Side::In) => &["SV_PrimitiveID", "SV_OutputControlPointID", "SV_InstanceID", "SV_VertexID"],
        (Stage::Hull | Stage::Domain, Side::Patch) => &["SV_TessFactor", "SV_InsideTessFactor", "SV_PrimitiveID", "SV_DomainLocation"],
        (Stage::Domain, Side::In) => &["SV_PrimitiveID", "SV_DomainLocation"],
        (Stage::Compute, _) => return ["SV_DispatchThreadID", "SV_GroupID", "SV_GroupThreadID", "SV_GroupIndex"].contains(&name),
        _ => &[],
    };
    list.contains(&name) || stage != Stage::Compute && (stage, side) != (Stage::Vertex, Side::In) && (raster.contains(&name) || layers.contains(&name) && (side != Side::Patch || stage == Stage::Hull || stage == Stage::Domain))
}

/// System values that come from no signature's register.
pub fn made(stage: Stage, side: Side, name: &str) -> Option<[SysValue; 4]> {
    use SysValue::*;
    let one = |v| [v; 4];
    Some(match (stage, side, name) {
        (Stage::Compute, _, "SV_GroupID") => [GroupX, GroupY, GroupZ, GroupZ],
        (Stage::Compute, _, "SV_GroupThreadID") => [LocalX, LocalY, LocalZ, LocalZ],
        (Stage::Pixel, Side::In, "SV_Coverage" | "SV_InnerCoverage") => one(Coverage),
        (Stage::Geometry, Side::In, "SV_GSInstanceID") => one(InvocationId),
        (Stage::Hull, _, "SV_OutputControlPointID") => one(InvocationId),
        (Stage::Hull | Stage::Domain, Side::In | Side::Patch, "SV_PrimitiveID") => one(PrimitiveId),
        (Stage::Domain, _, "SV_DomainLocation") => [DomainX, DomainY, DomainZ, DomainZ],
        _ => return None,
    })
}

/// System values that have an element in the signature, but no slot in the form.
pub fn read(stage: Stage, side: Side, name: &str) -> Option<[SysValue; 4]> {
    use SysValue::*;
    let one = |v| [v; 4];
    Some(match (stage, side, name) {
        (Stage::Pixel, Side::In, "SV_Position") => [PositionX, PositionY, PositionZ, PositionW],
        (Stage::Vertex, Side::In, "SV_VertexID") => one(VertexId),
        (Stage::Vertex, Side::In, "SV_InstanceID") => one(InstanceId),
        (Stage::Pixel | Stage::Geometry, Side::In, "SV_PrimitiveID") => one(PrimitiveId),
        (Stage::Pixel, Side::In, "SV_IsFrontFace") => one(FrontFace),
        (Stage::Pixel, Side::In, "SV_SampleIndex") => one(SampleIndex),
        _ => return None,
    })
}

/// The tessellation factors' numbers differ by domain.
pub fn factor(system: u32, domain: Option<Domain>, index: u32) -> u32 {
    match (system, domain) {
        (11, Some(Domain::Triangle)) => 13,
        (12, Some(Domain::Triangle)) => 14,
        (11, Some(Domain::Line)) => if index == 0 { 16 } else { 15 },
        (11..=16, _) => system,
        _ => 0, // the others are plain values between patches
    }
}

pub fn domain_of(shape: &shader::Shape) -> Option<Domain> {
    match shape {
        shader::Shape::Hull { tess, .. } => Some(tess.domain),
        shader::Shape::Domain { domain, .. } => Some(*domain),
        _ => None,
    }
}

/// The names of Direct3D 9, for shaders compiled in its way.
pub fn old_name(stage: Stage, side: Side, name: &str) -> Option<(&'static str, u32)> {
    let is = |n: &str| name.eq_ignore_ascii_case(n);
    match (stage, side) {
        (Stage::Pixel, Side::Out) if is("COLOR") => Some(("SV_Target", 0)),
        (Stage::Pixel, Side::Out) if is("DEPTH") => Some(("SV_Depth", 0)),
        (Stage::Vertex, Side::Out) if is("POSITION") || is("POSITIONT") => Some(("SV_Position", 1)),
        (Stage::Pixel, Side::In) if is("VPOS") => Some(("SV_Position", 1)),
        _ => None,
    }
}

/// What a hull shader is told beside its control points: by its own parameters
/// or by those of the function that runs once a patch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Told { No, Point, Patch }

/// Which signature a message is about: `hs_5_0 patch constant output`.
pub fn whose(entry: &Entry, side: Side, told: Told) -> String {
    let word = if side == Side::In || entry.stage == Stage::Domain { "input" } else { "output" };
    let part = match (entry.stage, side, told) {
        (Stage::Hull, Side::Patch, _) | (_, _, Told::Patch) => "patch constant ",
        (Stage::Hull, ..) => "control point ",
        _ => "",
    };
    format!("{} {part}{word}", entry.profile)
}

/// How many edge factors and inner ones a patch has.
fn factors(domain: Option<Domain>) -> (u32, u32) {
    match domain {
        Some(Domain::Triangle) => (3, 1),
        Some(Domain::Line) => (2, 0),
        _ => (4, 2),
    }
}

/// Whether the factors are all there.
pub fn has_factors<'l>(entry: &Entry, leaves: impl Iterator<Item = (&'l Leaf, &'static str)>) -> bool {
    let (mut edges, mut inner) = (0, 0);
    for (l, name) in leaves {
        match name {
            "SV_TessFactor" => edges += l.rows,
            "SV_InsideTessFactor" => inner += l.rows,
            _ => {}
        }
    }
    (edges, inner) == factors(domain_of(&entry.shape))
}

/// Whether a system value has a type and an index it can have. `nth`: its
/// element's number; `word`: input or output, as fxc calls it here.
pub fn fits(report: &mut Report, entry: &Entry, side: Side, word: &str, l: &Leaf, name: &str, nth: usize) -> Got<()> {
    let (stage, profile, model) = (entry.stage, &entry.profile, entry.model);
    let domain = domain_of(&entry.shape);
    let index = if l.index == 0 { String::new() } else { format!("{}", l.index) };
    let legal = match name {
        "SV_Target" => 8,
        "SV_ClipDistance" | "SV_CullDistance" => 2,
        "SV_TessFactor" => factors(domain).0,
        "SV_InsideTessFactor" => factors(domain).1,
        _ => 1,
    };
    if !entry.old() && l.index.saturating_add(l.rows) > legal {
        if legal > 0 {
            report.error(l.from, 4502, format_args!("invalid {word} semantic '{}{index}': Legal indices are in [0,{}]", l.name, legal - 1));
        }
        return Err(report.error(l.from, 4502, format_args!("invalid {} semantic '{}{index}'", whose(entry, side, l.told), l.name)));
    }
    if name == "SV_SampleIndex" && model < (4, 1) {
        return Err(report.error(l.from, 4502, format_args!("SV_SampleIndex isn't supported on {profile}")));
    }
    if name == "SV_Coverage" && side == Side::Out && model < (4, 1) {
        return Err(report.error(l.at, 4503, format_args!("SV_Coverage not supported on {profile}")));
    }
    if name == "SV_Coverage" && side == Side::In && model.0 < 5 {
        return Err(report.error(l.at, 4502, format_args!("SV_Coverage input not supported on {profile}")));
    }

    let inner = matches!(stage, Stage::Hull | Stage::Domain);
    let threads = stage == Stage::Compute;
    let whole = match name {
        "SV_SampleIndex" | "SV_RenderTargetArrayIndex" | "SV_ViewportArrayIndex" | "SV_VertexID" | "SV_InstanceID" | "SV_OutputControlPointID" | "SV_GSInstanceID" => true,
        "SV_PrimitiveID" => stage != Stage::Pixel,
        _ => threads,
    };
    let real = matches!(name, "SV_TessFactor" | "SV_InsideTessFactor" | "SV_DomainLocation");
    let most = match name {
        "SV_DispatchThreadID" | "SV_GroupID" | "SV_GroupThreadID" => 3,
        "SV_DomainLocation" => if domain == Some(Domain::Triangle) { 3 } else { 2 },
        "SV_GroupIndex" | "SV_OutputControlPointID" | "SV_GSInstanceID" | "SV_Depth" | "SV_DepthGreaterEqual" | "SV_DepthLessEqual" | "SV_TessFactor" | "SV_InsideTessFactor" => 1,
        "SV_PrimitiveID" if inner => 1,
        "SV_Coverage" if side == Side::Out => 1,
        _ => 4,
    };
    let wrong = if whole && (l.scalar.is_float() || threads && l.scalar == Scalar::Bool) {
        Some(", must be integral")
    } else if real && !l.scalar.is_float() {
        Some(", must be float")
    } else {
        (l.columns > most).then_some("")
    };
    if let Some(wrong) = wrong {
        return Err(report.error(l.from, 4555, format_args!("invalid type used for '{name}' {word} semantics{wrong}")));
    }

    // What the container's checker says, some of it with a place.
    let way = if side == Side::In { "Input" } else { "Output" };
    let unsigned = l.scalar.is_unsigned() || l.scalar == Scalar::Bool;
    let registers = matches!((stage, side), (Stage::Pixel | Stage::Geometry, Side::In) | (Stage::Vertex | Stage::Domain | Stage::Geometry, Side::Out)) || stage == Stage::Vertex;
    let wants = match name {
        "SV_Position" if registers && !(l.scalar.is_float() && l.columns == 4) => "float32 and mask must be xyzw",
        "SV_ClipDistance" | "SV_CullDistance" if registers && !l.scalar.is_float() => "float32",
        "SV_SampleIndex" | "SV_PrimitiveID" | "SV_IsFrontFace" | "SV_RenderTargetArrayIndex" | "SV_ViewportArrayIndex" | "SV_VertexID" | "SV_InstanceID" if registers && !(unsigned && l.columns == 1) => "a scalar uint",
        _ => "",
    };
    if !wants.is_empty() {
        if name == "SV_Position" && side == Side::Out && l.columns < 4 {
            report.error(l.at, 4577, format_args!("Not all elements of SV_Position were written"));
        }
        return Err(report.error(l.at, 4576, format_args!("{way} signature parameter  (1-based Entry {nth}) type must be {wants}. ")));
    }
    let wants = match name {
        "SV_Depth" | "SV_DepthGreaterEqual" | "SV_DepthLessEqual" if !l.scalar.is_float() => "float32",
        "SV_Coverage" if side == Side::Out && !unsigned => "uint32",
        _ => return Ok(()),
    };
    Err(report.plain(8000, format_args!("{way} signature parameter {name} (1-based Entry {}) type must be {wants}. ", nth + 1)))
}
