//! Every shader of the test scenes compiles, the checker is right about it, and
//! it gives what the interpreter gives: `17-scenes-shaders-in-the-simulator`.

mod common;

use common::place::{Left, Place, fits};
use common::textures::{KINDS, Kind};
use common::thread::Runs;
use common::{key, thread, waits, widths};
use opos_gputypes::Error;
use opos_shader::run::interpret;
use opos_shader::{Op, Shader, Stage, write};
use opos_xe_compiler::check::check;
use opos_xe_compiler::{Kernel, Key, Program, compile_xe, program};
use opos_xe_isa::{Desc, Instr, Opcode, Operand, decode, encode, forms, show};
use std::collections::HashSet;
use std::sync::Arc;

/// What Xe-LP has no numbers for.
const NONE: &[&str] = &["p_wide"];

/// As the manual writes it, for all lanes.
const CLEARED: &str = "(W) mov (16|M0) acc0.0<1>:f 0.0:f";

fn each(f: impl Fn(&str, &Shader, u8, Program)) {
    for (name, s) in opos_scene_shaders::all() {
        for samples in [1, 4] {
            for &lanes in widths(&s) {
                match program(&s, &key(&s, samples), lanes) {
                    Err(Error::Unsupported) => assert!(NONE.contains(&name), "{name} at {lanes}"),
                    Err(e) => panic!("{name} at {lanes}: {e:?}"),
                    Ok(p) => f(name, &s, lanes, p),
                }
            }
        }
    }
}

#[test]
fn all_compile_and_are_accepted() {
    each(|name, _, lanes, p| {
        let list = |n: usize| p.code[n.saturating_sub(12)..(n + 1).min(p.code.len())].iter().map(|i| show(i) + "\n").collect::<String>();
        if let Err(w) = check(&p.code) {
            panic!("{name} at {lanes}, {}: {}\n{}", w.at, w.what, list(w.at));
        }
        for (n, i) in p.code.iter().enumerate() {
            let bytes = encode(i).unwrap_or_else(|e| panic!("{name} at {lanes}, {n}: {e:?}\n{i:?}\n{}", list(n)));
            // The bytes leave out a length that is in the address register.
            let mut said = *i;
            if let Some(m) = said.message.as_mut().filter(|m| matches!(m.extended, Desc::Address(_))) {
                m.length[1] = 0;
            }
            assert_eq!(decode(&bytes), Ok(said), "{name} at {lanes}, {n}");
            // The accumulator is not cleared for the next thread, which may be
            // another program's (14H:9, 14U:48).
            if i.message.is_some_and(|m| m.end) {
                let before = p.code[..n].iter().rfind(|i| i.op != Opcode::Sync).map(show).unwrap_or_default();
                assert!(before.starts_with(CLEARED), "{name} at {lanes}: {before}");
            }
        }
    });
}

/// Two pixel threads run as a pair and send as one what names one view
/// (9:523). Where lanes choose the view, each sends for itself.
#[test]
fn a_view_that_lanes_choose() {
    let all = opos_scene_shaders::all();
    let shader = |name| all.iter().find(|s| s.0 == name).unwrap().1.clone();
    let mut same = shader("p_varies");
    for op in same.blocks.iter_mut().flatten() {
        if let Op::Sample { view, sampler, .. } = &mut op.op {
            (view.varies, sampler.varies) = (false, false);
        }
    }
    for (s, alone) in [(shader("p_varies"), true), (same, true), (shader("p_tables"), false)] {
        for &lanes in widths(&s) {
            let code = program(&s, &key(&s, 1), lanes).unwrap().code;
            let asks: Vec<_> = code.iter().filter_map(|i| i.message).filter(|m| m.unit == 2).collect();
            assert!(!asks.is_empty() && asks.iter().all(|m| m.alone == alone), "{lanes}: {asks:?}");
        }
    }
}

#[test]
fn whole_kernels() {
    for (name, s) in opos_scene_shaders::all().into_iter().filter(|s| !NONE.contains(&s.0)) {
        let k = compile_xe(&s, &key(&s, 1)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        for (start, wanted) in k.starts.iter().zip([true, widths(&s).len() > 1, false]) {
            assert_eq!(start.is_some(), wanted, "{name}");
        }
        assert!(k.starts.iter().flatten().all(|s| s.offset % 64 == 0 && s.payload > 0));
        // One description stands for every width.
        for &lanes in widths(&s) {
            let own = program(&s, &key(&s, 1), lanes).unwrap().kernel;
            assert!(own.scratch <= k.scratch, "{name}");
            let said = |k: &Kernel| (k.shared, k.barrier, k.inputs.clone(), k.outputs.clone(), k.root.clone(), k.uses, k.barycentrics, k.local_ids);
            assert_eq!(said(&own), said(&k), "{name} at {lanes}");
        }
    }
}

/// An instruction without what stands for others of its kind: the operation with
/// its numbers and which of them are in the code itself, and the operation with
/// the places of its operands, which the forms vary apart from the numbers.
type Forms = ((u8, u8, Vec<(bool, u8)>), Vec<(u8, usize, u8)>);

fn form(i: &Instr) -> Forms {
    let all = [Some(i.dst), i.src[0], i.src[1], i.src[2]];
    let numbers = all.iter().flatten().map(|o| match *o {
        Operand::Reg { num, .. } => (false, num as u8),
        Operand::Imm { num, .. } => (true, num as u8),
    });
    let places = all.iter().enumerate().filter_map(|(n, o)| match o {
        Some(Operand::Reg { file, .. }) => Some((i.op as u8, n, *file as u8)),
        _ => None,
    });
    ((i.op as u8, i.function, numbers.collect()), places.collect())
}

#[test]
fn only_known_forms_are_made() {
    let (numbers, places): (HashSet<_>, Vec<_>) = forms().iter().map(form).unzip();
    let places: HashSet<_> = places.into_iter().flatten().collect();
    each(|name, _, lanes, p| {
        for i in &p.code {
            let (own, at) = form(i);
            assert!(numbers.contains(&own) && at.iter().all(|a| places.contains(a)), "{name} at {lanes}: {}\n{own:?} {at:?}", show(i));
        }
    });
}

// ------------------------------------------------------------ their results ----

/// The scene's shaders that have numbers here, each as its pipeline has it.
fn those() -> Vec<(&'static str, Shader, Key)> {
    let all = opos_scene_shaders::all().into_iter().filter(|s| !NONE.contains(&s.0));
    all.map(|(name, s)| {
        let mut key = key(&s, 1);
        if name == "p_two" {
            (key.dual, key.targets) = (true, 1);
        }
        (name, s, key)
    })
    .collect()
}

fn near(a: u32, b: u32) -> bool {
    let (x, y) = (f32::from_bits(a), f32::from_bits(b));
    a == b || x.is_nan() && y.is_nan() || (x - y).abs() <= 0.002 * y.abs().max(1.0) && (x - y).abs() > 1e-30
}

/// Compares every shader, with textures of every kind that it could have.
fn the_same(how: Runs) {
    let (mut runs, mut full, mut empty) = (0, 0, 0);
    for (name, s, key) in those() {
        let right = interpret(&Arc::new(s.clone()));
        let kinds: Vec<Kind> = KINDS.into_iter().filter(|&k| fits(k, &s)).collect();
        assert!(!kinds.is_empty(), "{name} fits no texture");
        for &lanes in widths(&s) {
            for (seed, &kind) in kinds.iter().enumerate() {
                let mut place = Place::new(&s, seed as u32);
                place.textures(&*right, kind);
                // Two of the ways with several samples a pixel.
                let key = Key { elements: Vec::new(), inputs: key.inputs.clone(), samples: if seed % 2 == 0 { 1 } else { 4 }, ..key };
                let mut ours = thread::compile(&s, key, lanes, how).unwrap();
                ours.reach = place.addresses.clone();
                let helpers = if s.stage == Stage::Pixel { 0b0100_0010 } else { 0 };
                for (live, helpers) in [(0xff, 0), (0xff, helpers), (0x0f, 0)] {
                    let [a, b]: [Left; 2] = [place.run(&ours, live, helpers), place.run(&*right, live, helpers)];
                    let head = || format!("{name} at {lanes}, {kind:?}, lanes {live:#x} but {helpers:#x}");
                    assert_eq!((a.killed, a.written), (b.killed, b.written), "{}\n{}", head(), write(&s));
                    for (i, (&a, &b)) in a.words.iter().zip(&b.words).enumerate() {
                        assert!(near(a, b), "{}, word {i}: {a:#x}, not {b:#x}\n{}", head(), write(&s));
                    }
                    runs += 1;
                    let out = &b.words[..32 * s.outputs.len()];
                    full += out.iter().filter(|&&x| x != 0 && !f32::from_bits(x).is_nan()).count();
                    empty += out.iter().filter(|&&x| x == 0 || f32::from_bits(x).is_nan()).count();
                }
            }
        }
    }
    println!("{runs} runs; {full} numbers put out, {empty} zeros and the like");
}

#[test]
fn all_give_the_interpreters_results() {
    the_same(waits::checked);
}

#[test]
#[ignore = "waits: 16, 24"]
fn all_give_the_interpreters_results_in_the_simulator() {
    the_same(thread::simulator);
}

// ----------------------------------------------------------- a mark too few ----

/// Takes one mark after another out of every shader. Where a run then uses
/// something too early, the checker has to refuse it.
#[test]
fn one_mark_too_few_is_refused() {
    let (mut marks, mut needed, mut refused) = (0, 0, 0);
    for (name, s, key) in those() {
        let right = interpret(&Arc::new(s.clone()));
        let kind = KINDS.into_iter().find(|&k| fits(k, &s)).unwrap();
        for &lanes in widths(&s) {
            let mut place = Place::new(&s, 0);
            place.textures(&*right, kind);
            let key = Key { elements: Vec::new(), inputs: key.inputs.clone(), ..key };
            let mut ours = thread::compile(&s, key, lanes, waits::keep).unwrap();
            ours.reach = place.addresses.clone();
            place.run(&ours, 0xff, 0);
            let run = waits::run();
            let mut code = ours.program.code.clone();
            assert_eq!(waits::early(&code, &run), None, "{name} at {lanes}");
            let mut here = 0;
            for n in 0..code.len() {
                let whole = code[n];
                for less in waits::without(&whole) {
                    code[n] = less;
                    let (early, said) = (waits::early(&code, &run), check(&code));
                    if let Some(at) = early {
                        assert!(said.is_err(), "{name} at {lanes}: {at} is too early once {n} is {}, not {}", show(&less), show(&whole));
                        here += 1;
                    }
                    marks += 1;
                    refused += usize::from(said.is_err());
                }
                code[n] = whole;
            }
            assert!(here > 0, "{name} at {lanes} needs no mark");
            needed += here;
        }
    }
    println!("{marks} marks: runs need {needed}, the checker {refused}");
}
