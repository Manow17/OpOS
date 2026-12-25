//! A function with every function it calls written into it: the form has no
//! calls, and few shaders have any (`[noinline]`, or what a linker leaves).

use crate::module::{Body, Inst, Kind, Module, Step, Value, ValueId};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_gputypes::front::Refused;

/// Instructions and values at most: functions that call each other twice grow
/// without end otherwise.
const MOST: usize = 1 << 20;
const NONE: u32 = u32::MAX;

/// Who called the function a block comes from.
struct Caller {
    function: u32,
    by: u32, // another `Caller`, or NONE
}

pub fn flat(m: &Module, function: u32) -> Result<Body, Refused> {
    let mut out = m.functions[function as usize].body.clone().unwrap_or_default();
    let base = m.values.len() as u32;
    let mut size = out.values.len() + out.blocks.iter().map(Vec::len).sum::<usize>();
    let mut callers = alloc::vec![Caller { function, by: NONE }];
    let mut of: Vec<u32> = alloc::vec![0; out.blocks.len()]; // each block's caller
    let mut goes_on: Vec<u32> = alloc::vec![NONE; out.blocks.len()]; // the block that has its end now
    let mut same: BTreeMap<ValueId, ValueId> = BTreeMap::new(); // what a call gave is another value
    let mut b = 0;
    while b < out.blocks.len() {
        let caller = of[b];
        if !out.blocks[b].iter().any(|s| callee(m, s).is_some()) {
            b += 1;
            continue;
        }
        let mut now = b;
        for step in core::mem::take(&mut out.blocks[b]) {
            let (Some(f), Inst::Call { args, .. }) = (callee(m, &step), &step.inst) else {
                out.blocks[now].push(step);
                continue;
            };
            let mut up = caller;
            while up != NONE {
                if callers[up as usize].function == f {
                    return Err(Refused::Broken("a function calls itself"));
                }
                up = callers[up as usize].by;
            }
            let Some(body) = &m.functions[f as usize].body else { continue };
            size += body.values.len() + body.blocks.iter().map(|b| b.len() + 1).sum::<usize>() + 2;
            if size > MOST {
                return Err(Refused::Large("too many calls of functions"));
            }
            callers.push(Caller { function: f, by: caller });
            let (values, blocks) = (out.values.len() as u32, out.blocks.len() as u32);
            let after = blocks + body.blocks.len() as u32;
            let new = |v: ValueId| match v.checked_sub(base) {
                None => v,
                Some(local) => args.get(local as usize).copied().unwrap_or(base + values + local),
            };
            let mut returns = Vec::new();
            for (i, steps) in body.blocks.iter().enumerate() {
                let copied = steps.iter().map(|s| {
                    let mut s = Step { gives: s.gives.map(new), inst: s.inst.clone() };
                    s.inst.change(&mut |v| *v = new(*v), &mut |b| *b += blocks);
                    if let Inst::Return(v) = s.inst {
                        returns.push((v, blocks + i as u32));
                        s.inst = Inst::Jump(after);
                    }
                    s
                });
                let copied: Vec<Step> = copied.collect();
                out.blocks.push(copied);
            }
            out.values.extend(body.values.iter().map(|v| {
                let mut v = v.clone();
                if let Kind::Constant(c) = &mut v.kind {
                    c.change(&mut |v| *v = new(*v));
                }
                v
            }));
            out.blocks[now].push(Step { gives: None, inst: Inst::Jump(blocks) });
            out.blocks.push(Vec::new());
            of.resize(after as usize, callers.len() as u32 - 1);
            goes_on.resize(after as usize, NONE);
            of.push(caller);
            goes_on.push(NONE);
            goes_on[now] = after;
            now = after as usize;
            if let Some(result) = step.gives {
                let from: Vec<_> = returns.iter().filter_map(|&(v, b)| Some((v?, b))).collect();
                if let [(v, _)] = from[..] {
                    same.insert(result, v);
                } else {
                    out.blocks[now].push(Step { gives: Some(result), inst: Inst::Phi(from) });
                }
            }
        }
        b += 1;
    }
    if goes_on.iter().all(|&g| g == NONE) {
        return Ok(out);
    }
    // Blocks go on in later ones only, values may be the same as any.
    for b in (0..goes_on.len()).rev() {
        let next = goes_on[b];
        goes_on[b] = if next == NONE { b as u32 } else { goes_on[next as usize] };
    }
    let mut turns = MOST;
    let mut real = |v: &mut ValueId| {
        while turns > 0
            && let Some(&other) = same.get(v)
        {
            *v = other;
            turns -= 1;
        }
    };
    for steps in &mut out.blocks {
        for s in steps {
            s.inst.change(&mut real, &mut |_| {});
            if let Inst::Phi(from) = &mut s.inst {
                from.iter_mut().for_each(|f| f.1 = goes_on[f.1 as usize]);
            }
        }
    }
    if turns == 0 {
        return Err(Refused::Large("too many calls of functions"));
    }
    for (b, steps) in out.blocks.iter().enumerate() {
        for v in steps.iter().filter_map(|s| s.gives) {
            if let Some(Value { kind, .. }) = out.values.get_mut((v - base) as usize) {
                *kind = Kind::Made(b as u32);
            }
        }
    }
    Ok(out)
}

/// The function a step calls that the module itself has.
fn callee(m: &Module, step: &Step) -> Option<u32> {
    let Inst::Call { callee, .. } = &step.inst else { return None };
    match m.values.get(*callee as usize)?.kind {
        Kind::Function(f) if m.functions[f as usize].body.is_some() => Some(f),
        _ => None,
    }
}
