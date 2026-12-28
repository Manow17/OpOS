//! DXBC of a [`Unit`]. ARCHITECTURE.md, "The HLSL compiler".
//!
//! * `select/`: the shader form as instructions of DXBC (`ins.rs`), each
//!   number in a temporary of its own.
//! * `tidy.rs`: without what is too much; `pack.rs`: the same done to several
//!   numbers is one instruction; `place.rs`: registers.
//! * `emit.rs`, `declare.rs`: the shader's words.
//! * `reflect.rs`, `signature.rs`, `count.rs`: the container's other parts.
//!
//! Nothing here looks at the source: what cannot be written is a mistake of
//! the front, and an error all the same.

mod count;
mod declare;
mod emit;
mod ins;
mod pack;
mod place;
mod reflect;
mod select;
mod signature;
mod tidy;

use crate::Unit;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use declare::Phase;
use opos_dxcontainer::{Part, names};
use opos_dxbc::{Code, File, Opcode, Token};
use opos_gputypes::front::{Class, Facts, Kind, Semantic, needs};
use opos_shader::{Shader, Stage};
use select::Got;

fn phase<'a>(unit: &Unit, shader: &'a Shader, patch: bool) -> Got<Phase<'a>> {
    let mut body = select::select(unit, shader, patch)?;
    tidy::tidy(&mut body);
    let bundles = pack::pack(&mut body);
    tidy::outputs(&mut body);
    let places = place::place(&body, &bundles)?;
    tidy::still(&mut body.code, &places);
    Ok(Phase { shader, code: body.code, places })
}

/// Whether the shader's words need the newer of two names.
fn is_new(unit: &Unit) -> bool {
    unit.facts.model[0] >= 5 || unit.facts.stage == Stage::Compute || unit.facts.resources.iter().any(|r| matches!(r.kind, Kind::Raw | Kind::Structured { .. })) || signature::has_precision(unit)
}

/// Whether it reads a typed storage view of more than one component, which not
/// every device can.
fn reads_wide(unit: &Unit, code: &Code) -> bool {
    let views = || unit.facts.resources.iter().zip(&unit.names).filter(|r| r.0.class == Class::Access);
    let is_wide = |n: u32| {
        let view = if unit.facts.model == [5, 1] { views().nth(n as usize) } else { views().find(|(r, _)| n.wrapping_sub(r.first) < r.count) };
        view.is_some_and(|(_, named)| named.flags & COMPONENTS != 0)
    };
    code.tokens.iter().any(|t| matches!(t, Token::Do(i) if matches!(i.op, Opcode::LdUavTyped | Opcode::LdUavTypedS) && i.operands.iter().any(|o| o.file == File::Storage && is_wide(o.index[0].base))))
}

/// D3D_SIF_TEXTURE_COMPONENTS.
const COMPONENTS: u32 = 12;

/// Whether a layer or a viewport comes from another shader than the geometry shader.
fn has_layers(f: &Facts) -> bool {
    const LAYER_AND_VIEWPORT: core::ops::RangeInclusive<u32> = 4..=5;
    let any = |all: &[Semantic]| all.iter().any(|s| LAYER_AND_VIEWPORT.contains(&s.system));
    match f.stage {
        Stage::Vertex => any(&f.outputs),
        Stage::Hull | Stage::Domain => any(&f.inputs) || any(&f.outputs),
        Stage::Geometry => any(&f.inputs),
        _ => false,
    }
}

fn container(unit: &Unit, asked: u32) -> Got<Vec<u8>> {
    let whole = |s: &Shader| {
        let mut s = s.clone();
        opos_shader_passes::optimize(&mut s);
        s
    };
    let (shader, patch) = (whole(&unit.shader), unit.patch.as_ref().map(whole));
    let mut phases = Vec::from([phase(unit, &shader, false)?]);
    if let Some(p) = &patch {
        phases.push(phase(unit, p, true)?);
    }
    let code = declare::code(unit, &phases);
    let mut parts = Vec::from([(names::RDEF, reflect::reflect(unit, asked))]);
    parts.extend(signature::signatures(unit));
    parts.push((if is_new(unit) { names::SHEX } else { names::SHDR }, opos_dxbc::encode(&code)));
    let required = count::required(&code, reads_wide(unit, &code), has_layers(&unit.facts));
    if required != 0 {
        parts.push((names::SFI0, u64::from(required).to_le_bytes().to_vec()));
    }
    let words = count::count(&code, unit.facts.needs & needs::SAMPLE_RATE != 0);
    parts.push((names::STAT, words.iter().flat_map(|w| w.to_le_bytes()).collect()));
    let parts: Vec<Part> = parts.iter().map(|(name, data)| Part { name: *name, data }).collect();
    Ok(opos_dxcontainer::write(&parts))
}

/// `asked`: D3DCOMPILE_*, which the shader says of itself.
pub fn write(unit: &Unit, asked: u32) -> Result<Vec<u8>, String> {
    container(unit, asked).map_err(|what| format!("internal error: {what}\n"))
}
