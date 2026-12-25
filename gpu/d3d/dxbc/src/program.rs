//! A shader that was read: what is known of it before anything is bound.

use crate::declared::{Declared, Seen};
use crate::links::{self, Links};
use crate::token::{Code, File, Interpolation, Name, Token, flags, storage};
use crate::tree::{self, Tree};
use crate::{Declare, Opcode, decode, translate};
use opos_dxcontainer::Container;
use opos_gputypes::front::{Class, Facts, Front, Places, Refused, limit, needs};
use opos_gputypes::shader::Stage;

#[derive(Clone, PartialEq, Debug)]
pub struct Program {
    code: Code,
    pub(crate) tree: Tree,
    pub(crate) declared: Declared,
    pub(crate) links: Links,
    facts: Facts,
}

/// Reads a container (`DXBC`) with bytecode of models 4.0 to 5.1. The sum in its
/// header is the caller's to check: Direct3D 11 refuses a wrong one, 12 does not.
pub fn parse(bytes: &[u8]) -> Result<Program, Refused> {
    if bytes.len() > limit::BYTES {
        return Err(Refused::Large("a container of more than 16 MiB"));
    }
    let container = Container::read(bytes).map_err(|_| Refused::Broken("no sound container"))?;
    let tokens = container.tokens().ok_or(Refused::Broken("no bytecode of models 4 and 5"))?;
    let code = decode(tokens).map_err(|e| Refused::Broken(e.what))?;
    let tree = tree::grow(&code)?;
    let mut declared = Declared::read(&code)?;
    let (links, [inputs, outputs, patch]) = links::read(code.stage, &container, &declared)?;
    let mut needs = 0;
    for t in &code.tokens {
        needs |= match t {
            Token::Declare(d) => declaration(code.stage, d),
            Token::Do(i) => {
                if matches!(i.op, Opcode::ImmAtomicAlloc | Opcode::ImmAtomicConsume)
                    && let Some(id) = i.operands[1].index.first()
                {
                    let mut all = declared.seen.iter_mut();
                    let _ = all.find(|s: &&mut Seen| s.class == Class::Access && s.range.id == id.base).map(|s| s.fact.counter = true);
                }
                instruction(i.op)
            }
            _ => 0,
        };
    }
    let facts = Facts { stage: code.stage, model: [code.major, code.minor], group: declared.group, resources: declared.seen.iter().map(|s| s.fact.clone()).collect(), inputs, outputs, patch, needs };
    Ok(Program { code, tree, declared, links, facts })
}

fn instruction(op: Opcode) -> u32 {
    use Opcode::*;
    match op {
        DAdd | DMax | DMin | DMul | DEq | DGe | DLt | DNe | DMov | DMovC | DtoF | FtoD | DDiv | DFma | DRcp | DtoI | DtoU | ItoD | UtoD => needs::DOUBLES,
        Gather4S | Gather4CS | Gather4PoS | Gather4PoCS | LdS | LdMsS | LdUavTypedS | LdRawS | LdStructuredS | SampleLS | SampleCLzS | SampleClS | SampleBClS | SampleDClS | SampleCClS | CheckAccessFullyMapped => needs::TILED,
        _ => 0,
    }
}

fn declaration(stage: Stage, d: &Declare) -> u32 {
    match d {
        Declare::Flags(f) => [(flags::EARLY_DEPTH, needs::EARLY), (flags::DOUBLES, needs::DOUBLES)].iter().filter(|(bit, _)| f & bit != 0).map(|(_, need)| need).sum(),
        Declare::Storage { flags, .. } | Declare::StorageRaw { flags, .. } | Declare::StorageStructured { flags, .. } if flags & storage::ORDERED != 0 => needs::ORDERED,
        Declare::Output { register, given } => match (register.file, given) {
            (File::OutputDepthGe, _) => needs::DEPTH_MORE,
            (File::OutputDepthLe, _) => needs::DEPTH_LESS,
            (File::OutputStencil, _) => needs::STENCIL,
            (_, crate::Given::Read(Name::RenderTargetArrayIndex | Name::ViewportArrayIndex)) if matches!(stage, Stage::Vertex | Stage::Domain) => needs::LAYER,
            _ => 0,
        },
        Declare::Input { interpolation: Some(Interpolation::LinearSample | Interpolation::LinearNoPerspectiveSample), .. } => needs::SAMPLE_RATE,
        Declare::Input { given: crate::Given::Made(Name::SampleIndex) | crate::Given::Read(Name::SampleIndex), interpolation: Some(_), .. } => needs::SAMPLE_RATE,
        _ => 0,
    }
}

impl Program {
    pub fn code(&self) -> &Code {
        &self.code
    }

    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// The shader in the form, for registers bound as `places` says.
    pub fn translate(&self, places: &Places) -> Result<Front, Refused> {
        translate::translate(self, places)
    }
}
