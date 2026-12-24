//! Regions, flow, predicates and the marks of dependencies: the manual's examples, and what it forbids.

mod common;
use common::*;
use opos_gputypes::Error;
use opos_xe_isa::{Num::*, Opcode::*, *};

fn counted() -> Box<Registers> {
    let mut regs = fresh();
    regs.as_flattened_mut().chunks_mut(2).enumerate().for_each(|(k, two)| two.copy_from_slice(&(k as u16).to_le_bytes()));
    regs
}

/// Which words of the registers a source of 8 or 16 lanes takes.
fn taken(lanes: u8, region: (u8, u8, u8), sub: u8) -> Vec<u64> {
    let mut regs = counted();
    run(&[op(Mov, lanes, to(100, Uw, 1), &[r(1, sub, Uw, region)])], 0xffff, &mut regs).unwrap();
    get(&regs, 100, Uw, 1, lanes.into()).into_iter().map(|w| w - 16).collect()
}

#[test]
fn regions() {
    assert_eq!(taken(8, (8, 8, 1), 0), [0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(taken(8, (16, 8, 2), 0), [0, 2, 4, 6, 8, 10, 12, 14]);
    assert_eq!(taken(8, (0, 1, 0), 5), [5; 8]);
    assert_eq!(taken(8, (4, 4, 0), 1), [1, 1, 1, 1, 5, 5, 5, 5]);
    assert_eq!(taken(8, (0, 4, 1), 2), [2, 3, 4, 5, 2, 3, 4, 5]);
    // The corners of quads: <2;2,0> twice each, <1;4,0> a window that slides.
    assert_eq!(taken(8, (2, 2, 0), 0), [0, 0, 2, 2, 4, 4, 6, 6]);
    assert_eq!(taken(16, (1, 4, 0), 0), [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3]);
    assert_eq!(taken(16, (16, 8, 1), 0), [0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23]);
}

#[test]
fn regions_of_three_sources() {
    let mut regs = counted();
    let program = [
        op(Mov, 8, to(20, F, 1), &[r(1, 0, Uw, (8, 8, 1))]),
        op(Mad, 8, to(30, F, 1), &[one(20, 3, F), r(20, 0, F, (4, 4, 1)), one(20, 1, F)]),
    ];
    run(&program, 0xff, &mut regs).unwrap();
    let want: Vec<f32> = (0..8).map(|k| 19.0 + (16 + k) as f32 * 17.0).collect();
    assert_eq!(floats(get(&regs, 30, F, 1, 8)), want);
}

#[test]
fn regions_the_hardware_does_not_take() {
    let bad = |lanes: u8, dst: Operand, src: Operand| {
        let got = run(&[op(Mov, lanes, dst, &[src])], 0xffff, &mut fresh());
        assert!(matches!(got, Err(Error::Invalid(_))), "{lanes} {dst:?} {src:?}: {got:?}");
    };
    bad(4, to(10, F, 1), r(20, 0, F, (8, 8, 1))); // wider than the instruction
    bad(8, to(10, F, 1), r(20, 4, F, (8, 8, 1))); // a row across two registers
    bad(8, to(10, F, 1), r(20, 0, F, (4, 8, 1))); // one row, but another step to the next
    bad(8, to(10, F, 1), r(20, 0, F, (8, 1, 1))); // one wide with a stride
    bad(16, to(10, F, 1), r(20, 0, F, (16, 8, 2))); // four registers
    bad(16, to(10, F, 2), r(20, 0, F, (8, 8, 1)));
    bad(8, to(10, F, 0), r(20, 0, F, (8, 8, 1)));
    bad(8, to(127, F, 2), r(20, 0, F, (8, 8, 1)));
    bad(8, to(10, W, 1), r(20, 0, D, (8, 8, 1))); // narrower without a stride
    bad(8, to(10, Hf, 1), r(20, 0, W, (8, 8, 1))); // halves from whole numbers side by side
    bad(16, to(10, D, 1), r(10, 0, W, (8, 8, 1))); // the second half reads what the first wrote
}

/// if, else and endif, one in the other.
#[test]
fn branches() {
    // r20: 0..16. Below 8: + 100, of these the odd ones + 1000; else + 5.
    let test = |t: u8, flag: u8, src: [Operand; 2]| Instr { condition: Some((t, flag)), ..op(Cmp, 16, null(D), &src) };
    let when = |f: u8, i: Instr| Instr { predicate: Some((f, false, 1)), ..i };
    let add = |n: u64| op(Add, 16, to(20, D, 1), &[row(20, D), imm(D, n)]);
    let program = [
        op(And, 16, to(22, D, 1), &[row(20, D), imm(D, 1)]),
        test(5, 0, [row(20, D), imm(D, 8)]),
        test(2, 2, [row(22, D), imm(D, 0)]),
        when(0, flow(If, 16, [6, 7])),
        add(100),
        when(2, flow(If, 16, [2, 2])),
        add(1000),
        flow(Endif, 16, [1, 0]),
        flow(Else, 16, [2, 2]),
        add(5),
        flow(Endif, 16, [1, 0]),
    ];
    let want = |k: u64| if k >= 8 { k + 5 } else if k % 2 == 1 { k + 1100 } else { k + 100 };
    for lanes in [0xffff, 0xff, 0xff00, 0x5555, 0xaaaa, 0x0100, 0] {
        let mut regs = fresh();
        let before: Vec<u64> = (0..16).collect();
        put(&mut regs, 20, D, &before);
        run(&program, lanes, &mut regs).unwrap();
        let after = get(&regs, 20, D, 1, 16);
        for k in 0..16 {
            assert_eq!(after[k as usize], if lanes >> k & 1 == 1 { want(k) } else { k }, "lane {k} of {lanes:x}");
        }
    }
}

/// A loop that each lane leaves in its own turn, with a break inside an if and a cont.
#[test]
fn loops() {
    // sum = 0; n = 0; do { n += 1; if (n == 3) cont; sum += n; if (n >= lane) break; } while (1)
    let when = |f: u8, i: Instr| Instr { predicate: Some((f, false, 1)), ..i };
    let test = |t: u8, src: [Operand; 2]| Instr { condition: Some((t, 0)), ..op(Cmp, 16, null(D), &src) };
    for past in [0, 1] {
        // A break leads to the while, which lets it out; to the instruction behind it is the same.
        let program = [
            op(Mov, 16, to(30, D, 1), &[imm(D, 0)]),
            op(Mov, 16, to(32, D, 1), &[imm(D, 0)]),
            op(Add, 16, to(32, D, 1), &[row(32, D), imm(D, 1)]),
            test(1, [row(32, D), imm(D, 3)]),
            when(0, flow(Cont, 16, [4, 4])),
            op(Add, 16, to(30, D, 1), &[row(30, D), row(32, D)]),
            test(4, [row(32, D), row(20, D)]),
            when(0, flow(Break, 16, [1, 1 + past])),
            flow(While, 16, [-6, 0]),
            op(Add, 16, to(30, D, 1), &[row(30, D), imm(D, 100)]),
        ];
        let mut regs = fresh();
        put(&mut regs, 20, D, &(0..16).collect::<Vec<_>>());
        run(&program, 0xffff, &mut regs).unwrap();
        let want: Vec<u64> = (0..16u64).map(|lane| {
            let (mut n, mut sum) = (0, 0);
            loop {
                n += 1;
                if n == 3 { continue; }
                sum += n;
                if n >= lane { break sum + 100; }
            }
        }).collect();
        assert_eq!(get(&regs, 30, D, 1, 16), want);
    }
}

#[test]
fn a_loop_without_an_end() {
    let got = run(&[flow(While, 16, [0, 0])], 0xffff, &mut fresh());
    assert_eq!(got, Err(Error::Invalid("a thread that does not end")));
}

#[test]
fn subroutines_and_halts() {
    let program = [
        Instr { dst: to(50, D, 1), ..flow(Call, 16, [3, 0]) },
        op(Add, 16, to(20, D, 1), &[row(20, D), imm(D, 1)]),
        flow(Halt, 16, [3, 3]),
        op(Add, 16, to(20, D, 1), &[row(20, D), imm(D, 10)]),
        Instr { src: [Some(r(50, 0, D, (2, 2, 1))), None, None], ..flow(Ret, 16, [0, 0]) },
        flow(Halt, 16, [1, 1]),
    ];
    let mut regs = fresh();
    // A source of a return is a pair, read as one lane reads it.
    let mut program = program;
    program[4].src[0] = Some(one(50, 0, D));
    run(&program, 0xffff, &mut regs).unwrap();
    assert_eq!(get(&regs, 20, D, 1, 16), [11; 16]);
}

/// A thread's end that some lanes never reach is a mistake of who wrote it.
#[test]
fn no_lane_is_lost() {
    let some = Instr { condition: Some((5, 0)), ..op(Cmp, 16, null(D), &[row(20, D), imm(D, 8)]) };
    let mut regs = fresh();
    put(&mut regs, 20, D, &(0..16).collect::<Vec<_>>());
    let away = Instr { predicate: Some((0, false, 1)), ..flow(Brd, 16, [2, 0]) };
    let got = run(&[some, away, op(Nop, 1, null(Ud), &[])], 0xffff, &mut regs);
    assert_eq!(got, Err(Error::Invalid("a thread that ends without all its lanes")));
}

/// How lanes combine: any and all of 2, 4, 8 and 16.
#[test]
fn predicates() {
    let bits = 0b0000_0001_1111_0110u64;
    let mut seen = Vec::new();
    for how in 4..=11 {
        for inverted in [false, true] {
            let mut regs = fresh();
            let set = op(Mov, 1, reg(File::Flag, 0, 1, Uw, (0, 0, 1)), &[imm(Uw, bits)]);
            let use_it = Instr { predicate: Some((1, inverted, how)), ..op(Mov, 16, to(10, Uw, 1), &[imm(Uw, 1)]) };
            run(&[set, use_it], 0xffff, &mut regs).unwrap();
            let got = get(&regs, 10, Uw, 1, 16).iter().enumerate().fold(0u64, |m, (k, b)| m | b << k);
            let group = 2usize << ((how - 4) / 2);
            let want = (0..16).fold(0, |m, k| {
                let part = bits >> (k / group * group) & ((1 << group) - 1);
                let yes = if how % 2 == 1 { part == (1 << group) - 1 } else { part != 0 };
                m | u64::from(yes != inverted) << k
            });
            assert_eq!(got, want, "{how} {inverted}");
            seen.push(got);
        }
    }
    assert!(seen.iter().any(|s| *s != 0 && *s != 0xffff));
}

/// `mov (8|M8)`: the second eight lanes of a thread, with their own bits of the flag.
#[test]
fn the_second_half() {
    let program = [
        op(Mov, 1, reg(File::Flag, 1, 0, Uw, (0, 0, 1)), &[imm(Uw, 0x5af0)]),
        Instr { first_lane: 8, predicate: Some((2, false, 1)), ..op(Mov, 8, to(10, D, 1), &[imm(D, 7)]) },
        Instr { first_lane: 8, no_mask: true, ..op(Mov, 8, to(11, D, 1), &[imm(D, 9)]) },
    ];
    let mut regs = fresh();
    run(&program, 0x0fff, &mut regs).unwrap();
    assert_eq!(get(&regs, 10, D, 1, 8), [0, 7, 0, 7, 0, 0, 0, 0]);
    assert_eq!(get(&regs, 11, D, 1, 8), [9; 8]);
}

// Marks.

const EARLY: Result<(), Error> = Err(Error::Invalid("a value read before it was waited for"));
const LATE: Result<(), Error> = Err(Error::Invalid("a register written before its last use was waited for"));

fn marked(i: Instr, distance: u8, token: Option<(u8, TokenUse)>) -> Instr {
    Instr { depend: Depend { distance, pipe: 0, token }, ..i }
}

#[test]
fn distances() {
    let set = |n: u8| marked(op(Mov, 8, to(n, D, 1), &[imm(D, 1)]), 0, None);
    let read = |n: u8, distance: u8| marked(op(Mov, 8, to(90, D, 1), &[row(n, D)]), distance, None);
    let run = |p: &[Instr]| run(p, 0xff, &mut fresh());
    assert_eq!(run(&[set(10), read(10, 1)]), Ok(()));
    assert_eq!(run(&[set(10), read(10, 0)]), EARLY);
    assert_eq!(run(&[set(10), set(11), read(10, 2)]), Ok(()));
    assert_eq!(run(&[set(10), set(11), read(11, 2)]), EARLY);
    // Waiting for one waits for all before it, and it holds from then on.
    assert_eq!(run(&[set(10), set(11), read(11, 1), read(10, 0)]), Ok(()));
    // However long ago: only a mark makes it safe.
    let mut long = vec![set(10)];
    long.extend((20..40).map(set));
    assert_eq!(run(&[&long[..], &[read(10, 0)]].concat()), EARLY);
    assert_eq!(run(&[&long[..], &[read(10, 7)]].concat()), Ok(()));
    // Flow, messages and waits do not count.
    let nothing = marked(op(Nop, 1, null(Ud), &[]), 0, None);
    assert_eq!(run(&[set(10), nothing, read(10, 2)]), EARLY);
    // Another half of the register is another value; a lane that does not run is not.
    let low = marked(op(Mov, 4, to(10, D, 1), &[imm(D, 1)]), 0, None);
    assert_eq!(run(&[low, marked(op(Mov, 4, to(90, D, 1), &[r(10, 4, D, (4, 4, 1))]), 0, None)]), Ok(()));
    // Writes in order stay in order.
    assert_eq!(run(&[set(10), set(10)]), Ok(()));
}

#[test]
fn tokens() {
    use TokenUse::*;
    let load = |token| marked(send(12, 8, to(10, D, 1), 2, [(20, 1), (30, 2)]), 0, token);
    let read = |n: u8, token| marked(op(Mov, 8, to(90, D, 1), &[row(n, D)]), 0, token);
    let write = |n: u8, token| marked(op(Mov, 8, to(n, D, 1), &[imm(D, 1)]), 0, token);
    let run = |p: &[Instr]| run(p, 0xff, &mut fresh());
    let given = load(Some((5, Set)));
    assert_eq!(run(&[given, read(11, Some((5, WaitWrite)))]), Ok(()));
    assert_eq!(run(&[given, read(11, None)]), EARLY);
    assert_eq!(run(&[given, read(11, Some((4, WaitWrite)))]), EARLY);
    assert_eq!(run(&[given, read(11, Some((5, WaitRead)))]), EARLY);
    assert_eq!(run(&[given, read(12, None)]), Ok(()));
    // What a message sends may not change before it is read.
    assert_eq!(run(&[given, write(31, None)]), LATE);
    assert_eq!(run(&[given, write(31, Some((5, WaitRead)))]), Ok(()));
    assert_eq!(run(&[given, write(10, Some((5, WaitRead)))]), LATE);
    // Without a token nobody can wait for it.
    assert_eq!(run(&[load(None), read(10, Some((0, WaitWrite)))]), EARLY);
    // Given anew, a token no longer stands for what had it.
    let other = marked(send(12, 8, to(50, D, 1), 1, [(20, 1), (0, 0)]), 0, Some((5, Set)));
    assert_eq!(run(&[given, other, read(10, Some((5, WaitWrite)))]), EARLY);
    assert_eq!(run(&[given, other, read(50, Some((5, WaitWrite)))]), Ok(()));
    // A message overtakes what is still being computed.
    assert_eq!(run(&[write(20, None), given]), EARLY);
    assert_eq!(run(&[write(20, None), marked(given, 1, Some((5, Set)))]), Ok(()));
    assert_eq!(run(&[write(10, None), given]), LATE);
}

#[test]
fn waits_for_all() {
    use TokenUse::*;
    let load = marked(send(12, 8, to(10, D, 1), 1, [(20, 1), (0, 0)]), 0, Some((5, Set)));
    let read = marked(op(Mov, 8, to(90, D, 1), &[row(10, D)]), 0, None);
    let write = marked(op(Mov, 8, to(20, D, 1), &[imm(D, 1)]), 0, None);
    let sync = |function: u8, tokens: Option<u64>| Instr { function, src: [Some(tokens.map_or(null(Ud), |t| imm(Ud, t))), None, None], ..marked(op(Sync, 1, null(Ud), &[]), 0, None) };
    let run = |p: &[Instr]| run(p, 0xff, &mut fresh());
    assert_eq!(run(&[load, sync(3, None), read]), Ok(()));
    assert_eq!(run(&[load, sync(3, Some(1 << 5)), read]), Ok(()));
    assert_eq!(run(&[load, sync(3, Some(1 << 4)), read]), EARLY);
    assert_eq!(run(&[load, sync(2, None), read]), EARLY);
    assert_eq!(run(&[load, sync(2, None), write]), Ok(()));
    assert_eq!(run(&[load, sync(0, None), write]), LATE);
}

#[test]
fn math_needs_a_token() {
    let [root, _] = math(4, 8, to(10, F, 1), &[row(20, F)]);
    let read = marked(op(Mov, 8, to(90, F, 1), &[row(10, F)]), 1, None);
    assert_eq!(run(&[root, read], 0xff, &mut fresh()), EARLY);
    assert_eq!(run(&[root, marked(read, 0, Some((3, TokenUse::WaitWrite)))], 0xff, &mut fresh()), Ok(()));
}

#[test]
fn messages_the_hardware_does_not_take() {
    let bad = |i: Instr| {
        let got = run(&[i], 0xff, &mut fresh());
        assert!(matches!(got, Err(Error::Invalid(_))), "{i:?}: {got:?}");
    };
    bad(send(12, 8, to(10, D, 1), 1, [(20, 0), (0, 0)])); // nothing sent
    bad(send(12, 8, to(10, D, 1), 1, [(20, 8), (40, 8)])); // more than 15
    bad(send(12, 8, to(10, D, 1), 1, [(20, 3), (22, 2)])); // the halves overlap
    bad(send(12, 8, null(D), 1, [(20, 1), (0, 0)])); // an answer nobody takes
    bad(send(12, 8, to(127, D, 1), 2, [(20, 1), (0, 0)]));
    let mut other = send(12, 8, to(10, D, 1), 1, [(20, 1), (30, 1)]);
    other.message.as_mut().unwrap().length = [2, 1];
    bad(other); // another length than the descriptor's
    let mut early = end(8);
    early.src[0] = Some(Operand::whole(20));
    bad(early); // the last message from below r112
}

/// `movi`: every lane reads through an address register of its own.
#[test]
fn registers_by_address() {
    let mut regs = counted();
    put(&mut regs, 2, Uw, &[64, 70, 66, 94, 64, 80, 68, 66]);
    let program = [
        op(Mov, 8, reg(File::Address, 0, 0, Uw, (0, 0, 1)), &[r(2, 0, Uw, (8, 8, 1))]),
        op(Movi, 8, to(10, Uw, 1), &[reg(File::Address, 0, 0, Uw, (1, 1, 0))]),
    ];
    run(&program, 0xff, &mut regs).unwrap();
    assert_eq!(get(&regs, 10, Uw, 1, 8), [32, 35, 33, 47, 32, 40, 34, 33].map(|word: u64| if word >= 32 && word < 40 { [64, 70, 66, 94, 64, 80, 68, 66][word as usize - 32] } else { word }));
}
