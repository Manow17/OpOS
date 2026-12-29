//! The parts of a container that say what a shader takes and gives.

use crate::{Unit, VariableKind};
use alloc::vec::Vec;
use opos_dxcontainer::{Component, Element, Form, MinPrecision, names, write_signature};
use opos_gputypes::front::{Number, Semantic};
use opos_gputypes::shader::Stage;

pub fn components(mask: u8) -> impl DoubleEndedIterator<Item = u32> {
    (0..4).filter(move |c| mask >> c & 1 != 0)
}

/// D3D_SVT_MIN8FLOAT to D3D_SVT_MIN16UINT.
const LEAST: core::ops::RangeInclusive<u32> = 51..=57;

/// Whether some number may have less than 32 bits, as far as a unit says.
pub fn has_precision(unit: &Unit) -> bool {
    fn is_least(k: &VariableKind) -> bool {
        LEAST.contains(&k.number) || k.members.iter().any(|m| is_least(&m.2))
    }
    let f = &unit.facts;
    [&f.inputs, &f.outputs, &f.patch].iter().any(|all| all.iter().any(|s| s.precision != 0)) || unit.constants.iter().flat_map(|b| &b.variables).any(|v| v.used && is_least(&v.kind))
}

fn element(s: &Semantic, input: bool) -> Element<'_> {
    Element {
        name: &s.name,
        index: s.index,
        system: s.system,
        component: match s.number {
            Number::Unknown => Component::Unknown,
            Number::Uint => Component::U32,
            Number::Sint => Component::I32,
            Number::Double => Component::F64,
            Number::Float | Number::Unorm | Number::Snorm => Component::F32,
        },
        register: s.register,
        mask: s.mask,
        used: if input { s.used } else { !s.used & 15 },
        stream: s.stream.into(),
        precision: match s.precision {
            1 => MinPrecision::Float16,
            2 => MinPrecision::Float10,
            4 => MinPrecision::Sint16,
            5 => MinPrecision::Uint16,
            _ => MinPrecision::Full,
        },
    }
}

/// Inputs, outputs, and a patch's constants, as Microsoft's compiler orders them.
pub fn signatures(unit: &Unit) -> Vec<(opos_dxcontainer::Name, Vec<u8>)> {
    let f = &unit.facts;
    let precise = has_precision(unit);
    let part = |all: &[Semantic], input: bool, [plain, more]: [opos_dxcontainer::Name; 2]| {
        let form = if precise { Form::Precise } else { Form::Plain };
        let elements: Vec<Element> = all.iter().map(|s| element(s, input)).collect();
        (if precise { more } else { plain }, write_signature(form, &elements))
    };
    let inputs = part(&f.inputs, true, [names::ISGN, names::ISG1]);
    let outputs = if f.stage == Stage::Geometry && f.model[0] >= 5 && !precise {
        let elements: Vec<Element> = f.outputs.iter().map(|s| element(s, false)).collect();
        (names::OSG5, write_signature(Form::Streams, &elements))
    } else {
        part(&f.outputs, false, [names::OSGN, names::OSG1])
    };
    let patch = part(&f.patch, f.stage == Stage::Domain, [names::PCSG, names::PSG1]);
    match f.stage {
        Stage::Hull => [inputs, outputs, patch].into(),
        Stage::Domain => [inputs, patch, outputs].into(),
        _ => [inputs, outputs].into(),
    }
}
