//! What piece 16 encodes, this crate runs: every form, from its bytes.

mod common;
use common::*;
use opos_gputypes::Error;
use opos_xe_eu::{execute, execute_decoded};
use opos_xe_eu::unit::Thread;
use opos_xe_isa::*;

/// Instructions that compute run from their bytes, whatever the registers hold,
/// and do what they do as they were before they were bytes.
#[test]
fn every_form_that_computes() {
    let mut dice = Dice(17);
    let (mut count, mut refused) = (0, Vec::new());
    for i in forms() {
        use Opcode::*;
        if matches!(i.op, Illegal | Sync | Send | Sendc | Jmpi | Brd | If | Brc | Else | Endif | While | Break | Cont | Halt | Call | Ret) {
            continue;
        }
        let macros = i.op == Math && i.function >= math::INVM;
        // The manual gives `cmpn` two tests; writing ip is a jump, for which there are better ones.
        let not_here = macros || matches!(i.dst, Operand::Reg { file: File::Ip, .. }) || i.op == Cmpn && !matches!(i.condition, Some((test::GE | test::LT, _)));
        let not_here = not_here || matches!(i.op, Cmp | Cmpn | Sel | Csel) && matches!(i.condition, Some((test::OV, _)));
        let mut regs = fresh();
        regs.as_flattened_mut().chunks_mut(8).for_each(|c| c.copy_from_slice(&dice.next().to_le_bytes()));
        // Accumulators and address registers as the instruction wants them.
        let mut before = Vec::new();
        let kept = i.src.iter().flatten().chain([&i.dst]).find_map(|o| match o { Operand::Reg { file: File::Accumulator, num, .. } => Some(*num), _ => None });
        // What is read without a name comes first: `mac` may write another type there.
        let implied = match i.op { Mach => Some(i.dst.num()), Mac => i.src.iter().flatten().map(|s| s.num()).max_by_key(|n| n.size().max(2)).map(|n| if n.size() < 2 { Num::W } else { n }), _ => None };
        let kept = implied.or(kept);
        if let Some(num) = kept {
            let lanes = if num.float() || num.size() < 4 { 16 } else { 8 };
            for half in 0..1 + u8::from(num == Num::Hf) {
                before.push(Instr { no_mask: true, ..op(Mov, lanes, reg(File::Accumulator, half, 0, num, (0, 0, 1)), &[r(100, 0, num, (8, 8, 1))]) });
            }
        }
        if i.op == Movi {
            before.push(Instr { no_mask: true, ..op(Mov, 16, reg(File::Address, 0, 0, Num::Uw, (0, 0, 1)), &[Operand::int(Num::Uw, 128)]) });
        }
        // The end takes what came before as done, however it was marked.
        before.extend([i, end(32)]);
        let code: Vec<u8> = before.iter().flat_map(|i| encode(i).unwrap_or_else(|e| panic!("{e:?}: {i:?}"))).collect();
        let mut others = regs.clone();
        let got = execute(&code, 0, !0, &mut regs, &mut |_, _, _, _| {});
        let undecoded = execute_decoded(&before, 0, !0, &mut others, &mut |_, _, _, _| {});
        assert!(got == undecoded && regs == others, "{got:?}, {undecoded:?}: {}", show(&i));
        count += 1;
        match got {
            Err(_) if not_here => {}
            Ok(()) => assert!(!not_here, "{}", show(&i)),
            Err(e) => refused.push(format!("{e:?}: {}", show(&i))),
        }
    }
    assert!(count > 10_000, "{count}");
    assert!(refused.is_empty(), "{} of {count}, of them:\n{}", refused.len(), refused.iter().step_by(refused.len().div_ceil(40)).cloned().collect::<Vec<_>>().join("\n"));
}

/// Any bytes at all: an error or an end, never a panic.
#[test]
fn any_bytes_at_all() {
    let mut dice = Dice(23);
    let forms = forms();
    for _ in 0..20_000 {
        let mut code: Vec<u8> = (0..1 + dice.below(8)).flat_map(|_| encode(&forms[dice.below(forms.len())]).unwrap()).collect();
        for _ in 0..dice.below(4) {
            let at = dice.below(code.len());
            code[at] ^= 1 << dice.below(8);
        }
        code.extend(encode(&end(32)).unwrap());
        let program: Vec<_> = code.as_chunks().0.iter().map(decode).collect();
        let mut thread = Thread::new(dice.below(3) as u32 * 16, dice.next() as u32);
        thread.left = 500;
        let _ = thread.run(&|at| program.get(at as usize / 16).copied().unwrap_or(Err(Error::Lost)), &mut fresh(), &mut |_, _, _, _| Ok(()));
    }
}
