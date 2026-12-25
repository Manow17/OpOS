//! `opos-shader-passes`: what both compilers do to a shader first, on the
//! shared form. Results stay the same to the bit (of NaNs only that they are
//! NaNs), also of the operations a compiler may answer less exactly: what is
//! folded gives what `opos_shader::arith` says.
//!
//! * `forward.rs`: one walk from the first instruction to the last. Folding
//!   (`fold.rs`), common expressions (`common.rs`), variables made values
//!   (`vars.rs`), and the flow that constants decide.
//! * `dead.rs`: one walk back. What nobody reads goes, and with it the blocks,
//!   variables and numbers that are left empty.
//! * [`optimize`]: both in turns, until nothing changes.
//! * `rounding.rs`: the thread's own way of rounding, put aside meanwhile.
//! * [`facts`]: what is the same in all lanes (`varies.rs`), how long each
//!   value lives (`last.rs`).
//!
//! A loop that does nothing but turn is taken to end, and goes.
//!
//! Some operations are about more than the lane that runs them. What Ballot and
//! ReadLane give depends on which lanes run them together, and Emit takes a
//! vertex from all outputs, which are anything afterwards. So:
//!
//! * Ballot, ReadLane, Emit and Cut run where they stand, for the same lanes and
//!   as often as before. None is dropped, though nobody reads what it gives, and
//!   none is joined with an equal one: of two equal Ballots in one block the
//!   second counts fewer lanes, if some left in between.
//! * Flow changes only where all lanes that are here go the same way: a block
//!   whose condition is the same for all of them, a loop that all leave at the
//!   end of its first turn, an end of a block that nothing follows, a block with
//!   nothing in it. Equal Ifs are not joined, and nothing moves from behind an
//!   If into it. What runs for more lanes than asked for it (`flat`) looks at its
//!   own lane alone.
//! * Their operands may become other values that are equal in every lane that is
//!   here. ReadLane sees no others: a lane that is elsewhere reads as 0. That is
//!   also why a variable may become a value, and a Set that its own lane never
//!   reads again may go.
//! * No Output is dropped or moved.
//! * How many lanes there are is not folded: compilers differ in it.

#![no_std]

extern crate alloc;

mod common;
mod dead;
mod fold;
mod forward;
mod kind;
mod last;
mod rounding;
mod varies;
mod vars;

use alloc::vec::Vec;
use opos_shader::{Shader, check};

/// Turns at most: each makes the shader smaller, and few need three.
const ROUNDS: usize = 8;

/// What to do, for tests and for who looks for a fault.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Passes {
    /// Operations on constants, and those that change nothing.
    pub fold: bool,
    /// What was worked out already is not worked out again.
    pub common: bool,
    /// What a variable holds is read from where it came.
    pub vars: bool,
    /// Blocks that a constant decides on, and loops that turn once.
    pub flow: bool,
    /// Short blocks run for every lane, and a Select takes what counts.
    pub flat: bool,
    /// What nobody reads goes.
    pub dead: bool,
}

impl Passes {
    pub const NONE: Passes = Passes { fold: false, common: false, vars: false, flow: false, flat: false, dead: false };
    pub const ALL: Passes = Passes { fold: true, common: true, vars: true, flow: true, flat: true, dead: true };
}

/// A valid shader after one turn of `passes`.
pub fn once(shader: &Shader, passes: Passes) -> Shader {
    dead::sweep(forward::walk(shader, passes), passes.dead)
}

/// Makes a shader of any stage shorter. One that is not valid stays as it is.
///
/// It folds as shaders calculate, however the caller's thread rounds.
pub fn optimize(shader: &mut Shader) {
    let _plain = rounding::Plain::new();
    if check(shader).is_err() {
        return;
    }
    let mut best = once(shader, Passes::ALL);
    for _ in 1..ROUNDS {
        let next = once(&best, Passes::ALL);
        if next == best {
            break;
        }
        best = next;
    }
    debug_assert_eq!(check(&best), Ok(()));
    if best.values.len() <= check::VALUES {
        *shader = best;
    }
}

/// By value: whether it differs between lanes, and the number of the
/// instruction that uses it last, counted in order.
pub struct Facts { pub varies: Vec<bool>, pub last_use: Vec<u32> }

/// What is true of a valid shader.
///
/// `varies` is false where all lanes that run an instruction get the same bits
/// from it at one time. All lanes of a call are of one compute group, but perhaps
/// of two triangles, patches or points of a patch.
///
/// Instructions are counted as they are written, the first is 1, the blocks of
/// an If or a Loop follow it, and the end of a loop counts as one more: a value
/// from before a loop that is used inside lives until then, since the loop
/// turns. 0: nobody uses it.
pub fn facts(shader: &Shader) -> Facts {
    Facts { varies: varies::varies(shader), last_use: last::last_use(shader) }
}
