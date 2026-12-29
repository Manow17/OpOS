//! Where a shader finds what is bound to its stage: root words, and the
//! tables of views and samplers behind them.
//!
//! Each stage has [`WORDS`] root words of its own; compute has a root for
//! itself. The tables hold only the registers that the shader names, in the
//! order of [`Registers`], so that a draw writes no more than those.

use alloc::vec::Vec;
use opos_com::E_INVALIDARG;
use opos_d3d_common::Key;
use opos_gputypes::front::{Binding, Class, Facts, Kind, Where};
use opos_gputypes::shader::Stage;

/// Root words of a stage.
pub const WORDS: u32 = 13;
/// In them: where the tables begin in the heaps, addresses in two words.
pub mod word {
    pub const VIEWS: u32 = 0;
    pub const SAMPLERS: u32 = 1;
    pub const ACCESS: u32 = 2;
    pub const DATA: u32 = 3;
    /// Of b0 to b3.
    pub const CONSTANTS: u32 = 5;
}
/// Constant buffers with an address of their own; the others are raw views.
pub const NEAR: u32 = 4;

/// The first root word of a stage.
pub const fn base(stage: Stage) -> u32 {
    WORDS * match stage {
        Stage::Vertex | Stage::Compute => 0,
        Stage::Hull => 1,
        Stage::Domain => 2,
        Stage::Geometry => 3,
        Stage::Pixel => 4,
    }
}

/// The root word that is always 0.
pub const fn zero(stage: Stage) -> u32 {
    if matches!(stage, Stage::Compute) { WORDS } else { 5 * WORDS }
}

/// The registers a shader names, in the order of its tables.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Registers {
    /// The view table: t registers, then `far`.
    pub views: Vec<u32>,
    /// Constant buffers from b4 up: the register, and the bytes it declares.
    pub far: Vec<(u32, u32)>,
    pub samplers: Vec<u32>,
    pub access: Vec<u32>,
    /// Bytes declared of b0 to b3; 0: not used.
    pub near: [u32; NEAR as usize],
}

/// How many registers of a class Direct3D 11 has.
const fn slots(class: Class) -> u32 {
    match class {
        Class::Constants => 14,
        Class::View => 128,
        Class::Access => 64,
        Class::Sampler => 16,
    }
}

/// Where a shader's registers go. E_INVALIDARG: it names one there is not.
pub fn bind(facts: &Facts) -> Result<(Registers, Key), i32> {
    let base = base(facts.stage);
    let mut found = Registers::default();
    let mut bindings = Vec::new();
    // Constants last: their table is behind the views'.
    let (constants, others): (Vec<_>, Vec<_>) = facts.resources.iter().partition(|r| r.class == Class::Constants);
    for r in others.into_iter().chain(constants) {
        if r.space != 0 || r.first.checked_add(r.count).is_none_or(|end| end > slots(r.class)) {
            return Err(E_INVALIDARG);
        }
        let mut add = |first, count, to| bindings.push(Binding { class: r.class, space: 0, first, count, to });
        let registers = r.first..r.first + r.count;
        let mut table = |list: &mut Vec<u32>, word| {
            add(r.first, r.count, Where::Table { word: base + word, first: list.len() as u32 });
            list.extend(registers.clone());
        };
        match r.class {
            Class::View => table(&mut found.views, word::VIEWS),
            Class::Access => table(&mut found.access, word::ACCESS),
            Class::Sampler => table(&mut found.samplers, word::SAMPLERS),
            Class::Constants => {
                let Kind::Constants { bytes } = r.kind else { return Err(E_INVALIDARG) };
                for register in registers {
                    let to = if register < NEAR {
                        found.near[register as usize] = bytes;
                        Where::Address { word: base + word::CONSTANTS + 2 * register, bytes }
                    } else {
                        found.far.push((register, bytes));
                        Where::Table { word: base + word::VIEWS, first: (found.views.len() + found.far.len() - 1) as u32 }
                    };
                    add(register, 1, to);
                }
            }
        }
    }
    let key = Key { bindings: bindings.into(), zero: Some(zero(facts.stage)), data: Some(base + word::DATA), state: [].into() };
    Ok((found, key))
}
