//! `STAT`, which counts a shader's instructions, and `SFI0`, which says what a
//! device must be able to do for it. Microsoft documents what reflection says
//! of the numbers; where they are in the part, and which instruction counts as
//! what, was measured.

use alloc::vec::Vec;
use opos_dxbc::{Code, Declare, File, Inst, Opcode, Token, flags, storage};
use opos_shader::Stage;

/// Words of `STAT`.
mod word {
    pub const INSTRUCTIONS: usize = 0;
    pub const TEMPS: usize = 1;
    pub const CONSTANTS: usize = 2;
    pub const REGISTERS: usize = 3;
    pub const FLOAT: usize = 4;
    pub const INT: usize = 5;
    pub const UINT: usize = 6;
    pub const FLOW: usize = 7;
    pub const OPEN_FLOW: usize = 8;
    pub const ARRAYS: usize = 10;
    pub const ARRAY_MOVES: usize = 11;
    pub const CUTS: usize = 12;
    pub const VERTICES: usize = 13;
    pub const SAMPLES: usize = 14;
    pub const LOADS: usize = 15;
    pub const COMPARES: usize = 16;
    pub const BIASES: usize = 17;
    pub const GRADIENTS: usize = 18;
    pub const MOVES: usize = 19;
    pub const CHOICES: usize = 20;
    pub const CONVERSIONS: usize = 21;
    pub const GS_INPUT: usize = 23;
    pub const GS_OUTPUT: usize = 24;
    pub const GS_MOST: usize = 25;
    pub const GATHERS: usize = 26;
    pub const LODS: usize = 27;
    pub const EACH_SAMPLE: usize = 28;
    pub const GS_INSTANCES: usize = 29;
    pub const POINTS: usize = 30;
    pub const TESSELLATOR: usize = 31;
    pub const PARTITIONING: usize = 32;
    pub const DOMAIN: usize = 33;
    pub const BARRIERS: usize = 34;
    pub const ATOMICS: usize = 35;
    pub const STORES: usize = 36;
    pub const ALL: usize = 37;
    /// How many a shader of model 4 has.
    pub const OLD: usize = 29;
}

fn has(i: &Inst, file: File) -> bool {
    i.operands.iter().any(|o| o.file == file)
}

/// Which number an instruction adds to, beside that of all.
fn kind(i: &Inst) -> Option<usize> {
    use Opcode::*;
    Some(match i.op {
        Mov | DMov if has(i, File::IndexableTemp) => word::ARRAY_MOVES,
        // Then it is no plain copy.
        Mov if i.operands.iter().any(|o| o.negate || o.absolute) => word::FLOAT,
        Mov => word::MOVES,
        MovC => word::CHOICES,
        Add | Div | Dp2 | Dp3 | Dp4 | Mad | Max | Min | Mul | Exp | Log | Rsq | Sqrt | Rcp | SinCos | Eq | Ge | Lt | Frc => word::FLOAT,
        DerivRtx | DerivRty | DerivRtxCoarse | DerivRtxFine | DerivRtyCoarse | DerivRtyFine | RoundNe | RoundNi | RoundPi => word::FLOAT,
        IAdd | IEq | IGe | ILt | IMad | IMax | IMin | IMul | INe | INeg | IShl | IShr => word::INT,
        And | Or | Xor | Not | UGe | ULt | UShr | UMax | UMin | UDiv | UMul | UMad | Msad => word::UINT,
        FtoI | FtoU | ItoF | UtoF | FtoD | DtoF | Ne | RoundZ => word::CONVERSIONS,
        Break | Continue | Ret | Else | Call | CallC => word::FLOW,
        BreakC | ContinueC | RetC | If | Switch => word::OPEN_FLOW,
        Cut | CutStream => word::CUTS,
        Emit | EmitStream => word::VERTICES,
        Sample | SampleClS => word::SAMPLES,
        SampleC | SampleCLz | SampleCLzS | SampleCClS => word::COMPARES,
        SampleB | SampleBClS => word::BIASES,
        SampleD | SampleDClS => word::GRADIENTS,
        Gather4 | Gather4Po | Gather4S | Gather4PoS => word::GATHERS,
        Lod => word::LODS,
        Sync => word::BARRIERS,
        Ld | LdMs | SampleL | LdUavTyped | LdS | LdMsS | LdUavTypedS | LdRawS | LdStructuredS | SampleLS => word::LOADS,
        LdRaw | LdStructured if !has(i, File::Shared) => word::LOADS,
        StoreUavTyped => word::STORES,
        StoreRaw | StoreStructured if !has(i, File::Shared) => word::STORES,
        op if is_atomic(op) => word::ATOMICS,
        _ => return None,
    })
}

fn is_atomic(op: Opcode) -> bool {
    (Opcode::AtomicAnd as u16..=Opcode::ImmAtomicUMin as u16).contains(&(op as u16))
}

/// Whether the shader runs once a sample.
pub fn count(code: &Code, each_sample: bool) -> Vec<u32> {
    let mut all = [0; word::ALL];
    let mut once = false;
    for token in &code.tokens {
        match token {
            Token::Do(i) => {
                all[word::INSTRUCTIONS] += u32::from(!is_mark(i.op));
                if let Some(k) = kind(i) {
                    all[k] += 1;
                }
                if i.op == Opcode::RoundZ {
                    all[word::FLOAT] += 1;
                }
                // Of a hull shader what it gives for the whole patch counts.
                once |= matches!(i.op, Opcode::HsForkPhase | Opcode::HsJoinPhase);
            }
            Token::Constants(words) => all[word::CONSTANTS] = words.len() as u32 / 4,
            Token::Declare(d) => match *d {
                Declare::Input { .. } | Declare::Output { .. } => all[word::REGISTERS] += u32::from(code.stage != Stage::Hull || once && matches!(d, Declare::Output { .. })),
                Declare::Temps(n) => all[word::TEMPS] = all[word::TEMPS].max(n),
                Declare::IndexableTemp { size, .. } => all[word::ARRAYS] += size,
                Declare::GsInput(n) => all[word::GS_INPUT] = n,
                Declare::GsOutput(n) => all[word::GS_OUTPUT] = n,
                Declare::MostVertices(n) => all[word::GS_MOST] = n,
                Declare::GsInstances(n) => all[word::GS_INSTANCES] = n,
                Declare::InputPoints(n) => {
                    if code.stage == Stage::Hull {
                        all[word::GS_INPUT] = n + 7;
                    }
                    all[word::POINTS] = n;
                }
                Declare::OutputPoints(n) => all[word::POINTS] = n,
                Declare::TessellatorOutput(n) => all[word::TESSELLATOR] = n,
                Declare::Partitioning(n) => all[word::PARTITIONING] = n,
                Declare::Domain(n) => all[word::DOMAIN] = n,
                _ => {}
            },
            Token::Data(..) => {}
        }
    }
    all[word::EACH_SAMPLE] = each_sample.into();
    all[..if code.major >= 5 { word::ALL } else { word::OLD }].to_vec()
}

/// No instruction of its own.
fn is_mark(op: Opcode) -> bool {
    matches!(op, Opcode::Label | Opcode::HsDecls | Opcode::HsControlPointPhase | Opcode::HsForkPhase | Opcode::HsJoinPhase)
}

/// What `D3DReflect` calls D3D_SHADER_REQUIRES.
pub mod needs {
    pub const DOUBLES: u32 = 1;
    pub const RAW_AND_STRUCTURED: u32 = 2;
    pub const STORAGE_EVERYWHERE: u32 = 4;
    pub const MUCH_STORAGE: u32 = 8;
    pub const MINIMUM_PRECISION: u32 = 0x10;
    pub const MORE_DOUBLES: u32 = 0x20;
    pub const MORE_SHADERS: u32 = 0x40;
    pub const TILED: u32 = 0x100;
    pub const STENCIL: u32 = 0x200;
    pub const INNER_COVERAGE: u32 = 0x400;
    pub const TYPED_LOADS: u32 = 0x800;
    pub const ORDERED: u32 = 0x1000;
    pub const LAYERS: u32 = 0x2000;
}

/// `wide`: a typed view of several components is read; `layers`: a layer or a
/// viewport comes from another shader than the geometry shader.
pub fn required(code: &Code, wide: bool, layers: bool) -> u32 {
    let mut bits = 0;
    for token in &code.tokens {
        bits |= match token {
            Token::Declare(Declare::Flags(f)) => {
                let of = |flag: u32, bit: u32| if f & flag != 0 { bit } else { 0 };
                of(flags::DOUBLES, needs::DOUBLES) | of(flags::RAW_AND_STRUCTURED, needs::RAW_AND_STRUCTURED) | of(flags::MINIMUM_PRECISION, needs::MINIMUM_PRECISION) | of(flags::MORE_DOUBLES, needs::MORE_DOUBLES) | of(flags::MORE_SHADERS, needs::MORE_SHADERS)
            }
            Token::Declare(Declare::Storage { range, flags, .. } | Declare::StorageRaw { range, flags } | Declare::StorageStructured { range, flags, .. }) => {
                let everywhere = if matches!(code.stage, Stage::Pixel | Stage::Compute) { 0 } else { needs::STORAGE_EVERYWHERE };
                let much = if range.high >= 8 { needs::MUCH_STORAGE } else { 0 };
                everywhere | much | if flags & storage::ORDERED != 0 { needs::ORDERED } else { 0 }
            }
            Token::Do(i) => {
                let tiled = (Opcode::Gather4S as u16..=Opcode::CheckAccessFullyMapped as u16).contains(&(i.op as u16));
                (if tiled { needs::TILED } else { 0 }) | (if has(i, File::OutputStencil) { needs::STENCIL } else { 0 }) | if has(i, File::InnerCoverage) { needs::INNER_COVERAGE } else { 0 }
            }
            _ => 0,
        };
    }
    bits | (if wide { needs::TYPED_LOADS } else { 0 }) | if layers { needs::LAYERS } else { 0 }
}
