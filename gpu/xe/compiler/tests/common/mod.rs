//! What the tests of the whole compiler share. Not each uses all of it.

#![allow(dead_code)]

pub mod eu;
pub mod place;
pub mod textures;
pub mod thread;
pub mod waits;

use opos_shader::{Inst, Op, Shader, Stage, Value, blocks};
use opos_xe_compiler::Key;

/// A key as a pipeline would make it: the inputs as they come, as many targets
/// as the shader writes to.
pub fn key(s: &Shader, samples: u32) -> Key {
    let last = s.blocks.iter().flatten().filter_map(|i| if let Op::Output { slot, .. } = i.op { Some(slot + 1).filter(|&n| n <= 8) } else { None }).max();
    let targets = if s.stage == Stage::Pixel { last.unwrap_or(0) as u8 } else { 0 };
    Key { stage: s.stage, elements: Vec::new(), inputs: (0..s.inputs.len() as u32).collect(), targets, samples, dual: false }
}

/// The widths a stage has.
pub fn widths(s: &Shader) -> &'static [u8] {
    if s.stage == Stage::Vertex { &[8] } else { &[8, 16] }
}

/// Whether a value is a constant 0, also by way of a conversion.
pub fn zero(form: &Shader, v: Value) -> bool {
    form.blocks.iter().flatten().any(|i| i.first == v && i.count > 0 && match i.op {
        Op::Const(_, bits) => bits as u32 & !(1 << 31) == 0,
        Op::Convert(_, _, a) => zero(form, a),
        _ => false,
    })
}

/// Whether a block is in a loop, which might not end with less in it.
fn turns(form: &Shader, b: usize) -> bool {
    form.blocks.iter().enumerate().any(|(outer, list)| {
        list.iter().any(|i| {
            let mut inside = false;
            blocks(&i.op).for_each(|x| inside |= x.0 as usize == b);
            inside && (matches!(i.op, Op::Loop(_)) || turns(form, outer))
        })
    })
}

/// Takes out of a shader what it goes `wrong` without, as far as some seconds
/// reach.
pub fn smaller(mut form: Shader, wrong: &dyn Fn(&Shader) -> bool) -> Shader {
    let start = std::time::Instant::now();
    for _ in 0..3 {
        for b in (0..form.blocks.len()).filter(|&b| !turns(&form, b)).collect::<Vec<_>>() {
            for k in (0..form.blocks[b].len()).rev() {
                if start.elapsed().as_secs() > 8 {
                    return form;
                }
                let inst = form.blocks[b][k].clone();
                // A constant may be a loop's step.
                if matches!(inst.op, Op::Const(..)) {
                    continue;
                }
                let mut less = form.clone();
                let nothing = (0..u32::from(inst.count)).map(|n| Inst { first: Value(inst.first.0 + n), count: 1, op: Op::Const(form.values[(inst.first.0 + n) as usize], 0) });
                less.blocks[b].splice(k..=k, nothing);
                if opos_shader::check(&less).is_ok() && wrong(&less) {
                    form = less;
                }
            }
        }
    }
    form
}
