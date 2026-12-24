//! Intel's assembler's own answers (`iga64.txt`, kept by
//! `cargo xtask xe-check store`), for hosts without it.

use opos_xe_isa::{Instr, Opcode, decode, encode, forms, show};
use std::collections::{HashMap, HashSet};

#[test]
fn as_iga64_did() {
    let forms: HashMap<String, Instr> = forms().iter().map(|f| (show(f), *f)).collect();
    let mut opcodes = HashSet::new();
    for line in include_str!("iga64.txt").lines() {
        let (hex, text) = line.split_once(' ').unwrap();
        let bytes: [u8; 16] = std::array::from_fn(|n| u8::from_str_radix(&hex[2 * n..2 * n + 2], 16).unwrap());
        let form = forms.get(text).unwrap_or_else(|| panic!("no form is written {text}"));
        assert_eq!(encode(form), Ok(bytes), "{text}");
        assert_eq!(decode(&bytes).as_ref(), Ok(form), "{text}");
        opcodes.insert(format!("{:?}", form.op));
    }
    assert_eq!(opcodes.len(), 54);
}

/// Written with the crate's helpers, not taken from `forms`; bytes by iga64.
#[test]
fn by_hand() {
    use opos_xe_isa::{Num, Operand, Region, region};
    let r = |reg, num| Operand::grf(reg, 0, num, region(Opcode::Add, 0, 8, num, 1).unwrap());
    let d = |num| Operand::grf(10, 0, num, Region::to(1));
    let bytes = |i: &Instr| encode(i).unwrap().iter().map(|b| format!("{b:02x}")).collect::<String>();
    let add = Instr::new(Opcode::Add, 8, d(Num::F), &[r(12, Num::F), r(14, Num::F)]);
    assert_eq!(show(&add), "add (8|M0) r10.0<1>:f r12.0<8;8,1>:f r14.0<8;8,1>:f");
    assert_eq!(bytes(&add), "40000300a00a050a050c460a050e4600");
    let mov = Instr::new(Opcode::Mov, 8, d(Num::D), &[r(12, Num::D)]);
    assert_eq!(bytes(&mov), "610003006006050a050c460000000000");
}
