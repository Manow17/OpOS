//! What the shaders of `tests/shaders` reach of the bytecode, and what no
//! shader does.

mod common;

use opos_dxcontainer::{Container, names};
use opos_dxil::module::{Constant, Inst, Kind, Module};
use opos_dxil::op;
use std::collections::BTreeSet;

/// The operations with a translation that no shader has: the registers of
/// minimum precision, which Windows' validator refuses, and a vertex and a cut
/// at once, for which dxc writes two.
const NO_OPERATION: &[u32] = &[op::MIN_TEMP_LOAD, op::MIN_TEMP_STORE, op::EMIT_THEN_CUT];
/// The instructions that none has. The specification leaves out all of them
/// but the subtraction, which HLSL has no word for.
const NO_INSTRUCTION: &[&str] = &["Shuffle", "InsertValue", "Fence", "Cast PtrToInt", "Cast IntToPtr", "Cast AddressSpace", "Rmw Sub", "Rmw Nand"];
/// All others.
const INSTRUCTIONS: &str = "Binary Add,Binary Sub,Binary Mul,Binary UDiv,Binary SDiv,Binary URem,Binary SRem,Binary Shl,Binary LShr,Binary AShr,Binary And,Binary Or,Binary Xor,\
    Cast Trunc,Cast ZExt,Cast SExt,Cast FpToUi,Cast FpToSi,Cast UiToFp,Cast SiToFp,Cast FpTrunc,Cast FpExt,Cast Bitcast,\
    Compare Eq,Compare Ne,Compare Ugt,Compare Uge,Compare Ult,Compare Ule,Compare Sgt,Compare Sge,Compare Slt,Compare Sle,\
    Compare Float(0),Compare Float(1),Compare Float(2),Compare Float(3),Compare Float(4),Compare Float(5),Compare Float(6),Compare Float(7),\
    Compare Float(8),Compare Float(9),Compare Float(10),Compare Float(11),Compare Float(12),Compare Float(13),Compare Float(14),Compare Float(15),\
    Rmw Swap,Rmw Add,Rmw And,Rmw Or,Rmw Xor,Rmw Max,Rmw Min,Rmw UMax,Rmw UMin,\
    Alloca,Branch,Call,CompareSwap,Extract,ExtractValue,Gep,Insert,Jump,Load,Phi,Return,Select,Store,Switch,Unreachable";

fn modules() -> Vec<Module> {
    let read = |bytes: &Vec<u8>| {
        let part = Container::read(bytes).unwrap().part(names::DXIL).unwrap();
        let start = part.windows(4).position(|w| w == b"BC\xC0\xDE").unwrap();
        Module::read(&part[start..]).unwrap()
    };
    common::entries().iter().flat_map(|e| &e.shaders).map(read).collect()
}

/// The first words of what it is: `Binary Add`, `Compare Float(3)`, `Load`.
fn name(inst: &Inst) -> String {
    match inst {
        Inst::Binary(op, ..) => format!("Binary {op:?}"),
        Inst::Cast(op, _) => format!("Cast {op:?}"),
        Inst::Compare(op, ..) => format!("Compare {op:?}"),
        Inst::Rmw { op, .. } => format!("Rmw {op:?}"),
        other => format!("{other:?}").split([' ', '(', '{']).next().unwrap().into(),
    }
}

#[test]
fn what_no_shader_reaches() {
    let (mut operations, mut instructions) = (BTreeSet::new(), BTreeSet::new());
    for module in modules() {
        for body in module.functions.iter().filter_map(|f| f.body.as_ref()) {
            for step in body.blocks.iter().flatten() {
                instructions.insert(name(&step.inst));
                let Inst::Call { callee, args } = &step.inst else { continue };
                let Kind::Function(f) = module.values[*callee as usize].kind else { continue };
                if module.functions[f as usize].name.starts_with("dx.op.") {
                    let first = args[0] as usize;
                    let value = module.values.get(first).unwrap_or_else(|| &body.values[first - module.values.len()]);
                    operations.insert(match value.kind {
                        Kind::Constant(Constant::Int(number)) => number as u32,
                        Kind::Constant(Constant::Null) => 0,
                        _ => panic!("an operation without a number"),
                    });
                }
            }
        }
    }
    let missing: Vec<u32> = (0..512).filter(|&n| op::refusal(n).is_none() && !operations.contains(&n)).collect();
    assert_eq!(missing, NO_OPERATION);
    let all: BTreeSet<String> = INSTRUCTIONS.split(',').map(|w| w.trim().into()).collect();
    assert_eq!(instructions, all);
    assert!(NO_INSTRUCTION.iter().all(|&i| !all.contains(i)));
}

/// Every number of the specification is translated or has a reason why not.
#[test]
fn what_is_refused() {
    let mut reasons: Vec<(&str, u32)> = Vec::new();
    for reason in (0..1000).filter_map(op::refusal) {
        match reasons.iter_mut().find(|r| r.0 == reason) {
            Some(r) => r.1 += 1,
            None => reasons.push((reason, 1)),
        }
    }
    let known = [
        ("the inner coverage", 1),
        ("the cycle counter", 1),
        ("view instancing", 1),
        ("ray tracing", 0),
        ("a library of shaders", 1),
        ("mesh shaders", 6),
        ("sampler feedback", 4),
        ("a gather of raw texels", 1),
        ("a store to one sample of a texture", 1),
        ("a reserved operation", 0),
        ("work graphs", 0),
        ("a barrier by kind of memory", 3),
        ("the first vertex or instance of a draw", 2),
        ("vectors of shader model 6.9", 0),
        ("the number of a wave in its group", 2),
        ("a debugger's breakpoint", 2),
        ("an operation that is not known", 0),
    ];
    assert_eq!(reasons.len(), known.len(), "{reasons:?}");
    for (reason, count) in known {
        let found = reasons.iter().find(|r| r.0 == reason).unwrap_or_else(|| panic!("nothing is refused as {reason}"));
        assert!(count == 0 || found.1 == count, "{found:?}");
    }
}
