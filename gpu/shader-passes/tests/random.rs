//! Random shaders do the same after the passes, to the bit.

mod common;

use common::{STAGES, compare, length, many};
use opos_shader::random::Plan;
use opos_shader::write;
use opos_shader_passes::{Passes, once, optimize};

fn exact(seed: u64) -> Plan {
    Plan { steps: 5 + seed as u32 % 60, ..Plan::exact(STAGES[seed as usize % STAGES.len()]) }
}

fn alone(passes: Passes) {
    many(6_000, exact, |seed, s| {
        let after = once(s, passes);
        compare(seed, s, &after).map_err(|e| format!("{passes:?}\n{}{e}", write(&after)))
    });
}

#[test]
fn a_copy() {
    alone(Passes::NONE);
}

#[test]
fn folding_alone() {
    alone(Passes { fold: true, ..Passes::NONE });
}

#[test]
fn common_expressions_alone() {
    alone(Passes { common: true, ..Passes::NONE });
}

#[test]
fn variables_alone() {
    alone(Passes { vars: true, ..Passes::NONE });
}

#[test]
fn flow_alone() {
    alone(Passes { flow: true, ..Passes::NONE });
    alone(Passes { flow: true, fold: true, ..Passes::NONE });
}

#[test]
fn flat_blocks_alone() {
    alone(Passes { flat: true, ..Passes::NONE });
    alone(Passes { flat: true, vars: true, ..Passes::NONE });
}

#[test]
fn dead_code_alone() {
    alone(Passes { dead: true, ..Passes::NONE });
}

fn whole(count: u64, plan: impl Fn(u64) -> Plan + Sync) {
    many(count, plan, |seed, s| {
        let mut after = s.clone();
        optimize(&mut after);
        compare(seed, s, &after).map_err(|e| format!("optimized:\n{}{e}", write(&after)))?;
        if length(&after) > length(s) {
            return Err(format!("longer:\n{}", write(&after)));
        }
        let mut again = after.clone();
        optimize(&mut again);
        if again == after { Ok(()) } else { Err(format!("not done after one time:\n{}\nbut\n{}", write(&after), write(&again))) }
    });
}

#[test]
fn all_of_it() {
    whole(20_000, exact);
}

/// The answers of what is not exact are the interpreter's, too.
#[test]
fn all_kinds() {
    whole(20_000, Plan::any);
}

#[test]
fn long_ones() {
    whole(400, |seed| Plan { steps: 300 + seed as u32 % 5 * 200, ..Plan::any(seed) });
}
