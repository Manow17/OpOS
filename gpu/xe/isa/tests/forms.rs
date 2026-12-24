//! `forms` lists what the manual allows, no less and no more. The tables here
//! are the instruction pages' "Src Types, Dst Types", written down apart from
//! the rules in the crate.

use opos_xe_isa::Num::{B, D, F, Hf, Ub, Ud, Uw, W};
use opos_xe_isa::{Depend, File, Instr, Num, Opcode as O, Operand, TokenUse, decode, encode, forms, math};
use std::collections::{BTreeSet, HashSet};

const INT: &[Num] = &[Ub, B, Uw, W, Ud, D];
const BYTES: &[Num] = &[Ub, B];
const WORDS: &[Num] = &[Uw, W];
const DWORDS: &[Num] = &[Ud, D];
const NARROW: &[Num] = &[Ub, B, Uw, W];
const WIDE: &[Num] = &[Uw, W, Ud, D];
const UNSIGNED: &[Num] = &[Ub, Uw, Ud];
const FLOATS: &[Num] = &[F, Hf];
const ALL: &[Num] = &[Ub, B, Uw, W, Ud, D, F, Hf];

/// Every combination of the sources' types, to every type of the destination.
type Row<'a> = (&'a [&'a [Num]], &'a [Num]);

fn allowed(op: O, function: u8) -> Vec<Row<'static>> {
    match op {
        O::Mov => vec![(&[ALL], ALL)],
        O::Sel | O::Cmpn => vec![(&[INT, INT], INT), (&[&[F], &[F]], &[F]), (&[&[Hf], &[Hf]], &[Hf])],
        O::Cmp => vec![(&[INT, INT], INT), (&[FLOATS, FLOATS], FLOATS)],
        O::Add => vec![(&[INT, INT], ALL), (&[FLOATS, FLOATS], FLOATS)],
        O::And | O::Or | O::Xor | O::Shl | O::Asr | O::Avg => vec![(&[INT, INT], INT)],
        O::Not => vec![(&[INT], INT)],
        O::Shr => vec![(&[UNSIGNED, UNSIGNED], UNSIGNED)],
        O::Ror | O::Rol => vec![(&[&[Uw, Ud], &[Uw, Ud]], &[Uw, Ud])],
        // Volume 9: of a multiplication's sources only the first is a half float among floats.
        O::Mul => vec![(&[BYTES, BYTES], INT), (&[NARROW, WORDS], WIDE), (&[WORDS, NARROW], WIDE), (&[DWORDS, NARROW], WIDE), (&[FLOATS, &[F]], FLOATS), (&[&[Hf], &[Hf]], &[Hf])],
        O::Mac => vec![(&[NARROW, NARROW], INT), (&[FLOATS, &[F]], FLOATS), (&[&[Hf], &[Hf]], &[Hf])],
        O::Mach => vec![(&[&[D], &[D]], &[D]), (&[DWORDS, &[Ud]], &[Ud])],
        O::Addc | O::Subb => vec![(&[&[Ud], &[Ud]], &[Ud])],
        O::Bfrev | O::Fbl => vec![(&[&[Ud]], &[Ud])],
        O::Fbh => vec![(&[DWORDS], &[Ud])],
        O::Cbit => vec![(&[UNSIGNED], &[Ud])],
        O::Lzd => vec![(&[INT], &[Ud])],
        O::Frc | O::Rndu | O::Rndd | O::Rnde | O::Rndz => vec![(&[&[F]], &[F])],
        O::Bfi1 => vec![(&[&[D], &[D]], &[D]), (&[&[Ud], &[Ud]], &[Ud])],
        O::Bfe | O::Bfi2 => vec![(&[&[D], &[D], &[D]], &[D]), (&[&[Ud], &[Ud], &[Ud]], &[Ud])],
        O::Csel => [F, Hf, D, W].iter().map(|n| (same(std::slice::from_ref(n), 3), std::slice::from_ref(n))).collect(),
        // Two dwords are not multiplied (see the crate's text).
        O::Mad => vec![(&[INT, WORDS, WORDS], WIDE), (&[INT, DWORDS, WORDS], DWORDS), (&[INT, WORDS, DWORDS], DWORDS), (&[FLOATS, FLOATS, &[F]], FLOATS), (&[&[Hf], &[Hf], &[Hf]], &[Hf])],
        O::Movi => ALL.iter().map(|n| (same(std::slice::from_ref(n), 1), std::slice::from_ref(n))).collect(),
        O::Math => match function {
            math::IDIV | math::IQOT | math::IREM => vec![(&[&[D], &[D]], &[D]), (&[&[Ud], &[Ud]], &[Ud])],
            math::INVM => vec![(&[FLOATS, FLOATS], FLOATS)],
            _ => vec![(&[FLOATS], FLOATS)],
        },
        _ => vec![],
    }
}

fn same(n: &'static [Num], count: usize) -> &'static [&'static [Num]] {
    Vec::leak(vec![n; count])
}

type Types = (String, u8, Vec<String>);

fn types(op: O, function: u8, nums: &[Num]) -> Types {
    (format!("{op:?}"), function, nums.iter().map(|n| format!("{n:?}")).collect())
}

fn sources(i: &Instr) -> Vec<Operand> {
    i.src.iter().flatten().copied().collect()
}

fn is_register(o: &Operand) -> bool {
    matches!(o, Operand::Reg { .. })
}

#[test]
fn both_ways_and_each_once() {
    let mut seen = HashSet::new();
    for form in forms() {
        let bytes = encode(&form).unwrap();
        assert_eq!(decode(&bytes), Ok(form));
        assert!(seen.insert(bytes), "twice: {form:?}");
    }
    assert!(seen.len() > 40_000, "{} forms", seen.len());
}

#[test]
fn every_type_the_manual_lists_and_no_other() {
    let forms = forms();
    let listed: BTreeSet<Types> = forms.iter().filter(|i| !allowed(i.op, i.function).is_empty() && sources(i).iter().all(is_register)).map(|i| types(i.op, i.function, &[vec![i.dst.num()], sources(i).iter().map(|s| s.num()).collect()].concat())).collect();
    let mut wanted = BTreeSet::new();
    let opcodes: Vec<(O, u8)> = forms.iter().map(|i| (i.op, i.function)).filter(|(op, f)| !allowed(*op, *f).is_empty()).fold(vec![], |mut all, o| {
        if !all.contains(&o) {
            all.push(o);
        }
        all
    });
    for (op, function) in opcodes {
        for (from, to) in allowed(op, function) {
            let mut all: Vec<Vec<Num>> = to.iter().map(|n| vec![*n]).collect();
            for place in from {
                all = all.iter().flat_map(|had| place.iter().map(move |n| [had.as_slice(), &[*n]].concat())).collect();
            }
            wanted.extend(all.iter().map(|nums| types(op, function, nums)));
        }
    }
    let missing: Vec<_> = wanted.difference(&listed).collect();
    let more: Vec<_> = listed.difference(&wanted).collect();
    assert!(missing.is_empty() && more.is_empty(), "{} missing {:?}\n{} too many {:?}", missing.len(), &missing[..missing.len().min(9)], more.len(), &more[..more.len().min(9)]);
}

#[test]
fn every_opcode_and_function() {
    let forms = forms();
    let has: HashSet<(String, u8)> = forms.iter().map(|i| (format!("{:?}", i.op), i.function)).collect();
    for f in (1..=7).chain(11..=15) {
        assert!(has.contains(&("Math".into(), f)), "math {f}");
    }
    for f in [0, 2, 3, 14, 15] {
        assert!(has.contains(&("Sync".into(), f)), "sync {f}");
    }
    assert_eq!(has.len(), 54 + 11 + 4);
    // The interface names 56; these two are not Xe-LP's.
    for op in [O::Lrp, O::Madm] {
        assert!(encode(&Instr { op, ..forms[0] }).is_err());
    }
}

/// Where immediates may stand, and that each place has scalars and rows.
#[test]
fn every_kind_of_operand() {
    let forms = forms();
    let find = |op: O, n: usize, what: &dyn Fn(&Operand) -> bool| forms.iter().any(|i| i.op == op && i.lanes == 8 && i.src[n].as_ref().is_some_and(what));
    let immediate = |o: &Operand| matches!(o, Operand::Imm { .. });
    let scalar = |o: &Operand| matches!(o, Operand::Reg { region, .. } if region.v == 0);
    let row = |o: &Operand| matches!(o, Operand::Reg { region, .. } if region.w > 1);
    let one = [O::Mov, O::Not, O::Frc, O::Rndu, O::Rndd, O::Rnde, O::Rndz, O::Lzd, O::Fbh, O::Fbl, O::Cbit, O::Bfrev];
    let two = [O::Add, O::Mul, O::Avg, O::Mac, O::Mach, O::Addc, O::Subb, O::Sel, O::And, O::Or, O::Xor, O::Shr, O::Shl, O::Asr, O::Ror, O::Rol, O::Cmp, O::Cmpn, O::Bfi1];
    let three = [O::Mad, O::Csel, O::Bfe, O::Bfi2];
    for (ops, places) in [(&one[..], &[true][..]), (&two, &[false, true]), (&three, &[true, false, true])] {
        for &op in ops {
            for (n, &takes) in places.iter().enumerate() {
                assert!(find(op, n, &scalar) && find(op, n, &row), "{op:?} src{n}");
                assert_eq!(find(op, n, &immediate), takes && op != O::Csel, "{op:?} src{n}");
            }
        }
    }
    let file = |o: &Operand| if let Operand::Reg { file, .. } = o { format!("{file:?}") } else { String::new() };
    for f in [File::Grf, File::Address, File::Accumulator, File::Flag, File::Ip] {
        let f = format!("{f:?}");
        assert!(forms.iter().any(|i| i.op == O::Mov && file(&i.dst) == f), "to {f}");
        assert!(forms.iter().any(|i| i.op == O::Mov && i.src[0].is_some_and(|s| file(&s) == f)), "from {f}");
    }
}

/// Every mark, predicate, condition and flag, for each opcode that has them.
#[test]
fn every_mark_and_flag() {
    let forms = forms();
    let mut opcodes: Vec<O> = forms.iter().map(|i| i.op).collect();
    opcodes.dedup();
    assert_eq!(opcodes.len(), 54);
    for op in opcodes {
        let of = || forms.iter().filter(move |i| i.op == op);
        let marks: HashSet<String> = of().map(|i| i.depend).filter(|d| *d != Depend::default()).map(|d| format!("{d:?}")).collect();
        let beside = matches!(op, O::Send | O::Sendc | O::Math);
        // 7 distances, 16 tokens in 2 or 3 uses, and 7 by 16 of both.
        let count = if matches!(op, O::Nop | O::Illegal) { 0 } else { 7 + 16 * if beside { 3 } else { 2 } + 7 * 16 };
        assert_eq!(marks.len(), count, "marks of {op:?}");
        assert_eq!(of().any(|i| matches!(i.depend.token, Some((_, TokenUse::Set)))), beside, "{op:?}");

        let predicates: HashSet<_> = of().filter_map(|i| i.predicate).collect();
        let none = matches!(op, O::Nop | O::Illegal | O::Sync | O::Else | O::Endif | O::Csel);
        assert_eq!(predicates.len(), if none { 0 } else { 4 * 2 * 13 }, "predicates of {op:?}");

        let conditions: HashSet<_> = of().filter_map(|i| i.condition).collect();
        let count = match op {
            O::Cmpn => 2 * 4,
            O::And | O::Or | O::Xor | O::Not => 2 * 4,
            O::Math => 4,
            O::Mov | O::Sel | O::Cmp | O::Csel | O::Add | O::Avg | O::Mul | O::Mac | O::Mad => 8 * 4,
            O::Shr | O::Shl | O::Asr | O::Ror | O::Rol | O::Lzd | O::Addc | O::Subb => 8 * 4,
            O::Frc | O::Rndu | O::Rndd | O::Rnde | O::Rndz => 8 * 4,
            _ => 0,
        };
        assert_eq!(conditions.len(), count, "conditions of {op:?}");
    }
}
