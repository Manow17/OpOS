//! What is refused and why, and that Microsoft's validator takes none of it.

use crate::common::random::Random;
use crate::common::write::assemble;
use crate::common::{kept_as, noted};
use crate::coverage::TESTS;
use opos_gputypes::front::{Class, Places, Refused};
use opos_sm3::*;

/// A shader in words, one after the version.
fn words(version: u32, rest: &[u32]) -> Vec<u32> {
    std::iter::once(version).chain(rest.iter().copied()).collect()
}

const VS: u32 = 0xfffe_0200;
const R0: u32 = 0x800f_0000;
const R0_SRC: u32 = 0x80e4_0000;
const MOV: u32 = 0x0200_0001;
const END: u32 = 0xffff;

fn broken(reason: Reason) -> Vec<u32> {
    let deep = |n: usize| format!("vs_2_0\n{}{}", "if b0\n".repeat(n), "endif\n".repeat(n));
    // Each calls the next ten times.
    let calls = (0..4).map(|n| format!("label l{n}\n{}ret\n", if n < 3 { format!("call l{}\n", n + 1).repeat(40) } else { "add r0, r0, r0\n".repeat(400) })).collect::<String>();
    let text = match reason {
        Reason::NoVersion => return words(0x1234_0200, &[END]),
        Reason::Version => return words(0xffff_0105, &[END]),
        Reason::NoEnd => return words(VS, &[MOV, R0, R0_SRC]),
        Reason::TooLong => return words(VS, &vec![0; WORDS + 1]),
        Reason::Operation => return words(VS, &[0x0200_0063, R0, R0_SRC, END]),
        Reason::Length => return words(VS, &[0x0300_0001, R0, R0_SRC, END]),
        Reason::Operand => return words(VS, &[MOV, R0, 0x00e4_0000, END]),
        Reason::File => return words(VS, &[MOV, R0, 0xf0e4_1800, END]),
        Reason::Usage => return words(VS, &[0x0200_001f, 0x8000_001e, 0x900f_0000, END]),
        Reason::Shape => return words(0xffff_0200, &[0x0200_001f, 0xf800_0000, 0xa00f_0800, END]),
        Reason::Software => return words(0xfffe_02ff, &[END]),
        Reason::NotHere => "vs_2_0\nmov r0, c0\ntexldl r0, r0, s0\n",
        Reason::Modifier => return words(VS, &[MOV, R0, R0_SRC | 14 << 24, END]),
        Reason::Register => "vs_2_0\nmov r12, c0\n",
        Reason::ReadOnly => "vs_2_0\nmov c0, r0\n",
        Reason::WriteOnly => "vs_2_0\nmov r0, oPos\n",
        Reason::Mask => return words(VS, &[MOV, 0x8000_0000, 0xa0e4_0000, END]),
        Reason::Relative => return words(VS, &[0x0300_0001, R0, R0_SRC | 1 << 13, 0xb000_0000, END]),
        Reason::Twice => "vs_3_0\ndcl_position v0\ndcl_normal v0\n",
        Reason::Undeclared => "vs_3_0\nmov r0, v0\n",
        Reason::Constant => "vs_2_0\nrep b0\nendrep\n",
        Reason::Matrix => "vs_2_0\nmov r0, c0\nm4x4 r1, r0, c254\n",
        Reason::Pair => "ps_1_1\n+ mov r0, c0\n",
        Reason::Phase => "ps_1_4\nphase\nphase\nmov r0, c0\n",
        Reason::Pads => "ps_1_1\ntex t0\ntexm3x2tex t2, t0\nmov r0, t2\n",
        Reason::Nesting => "vs_2_0\nif b0\nendrep\n",
        Reason::Deep => return assemble(&deep(100)),
        Reason::Label => "vs_2_0\ncall l3\nret\n",
        Reason::Recursion => "vs_2_0\ncall l0\nret\nlabel l0\ncall l0\nret\n",
        Reason::Return => "vs_2_0\nif b0\nret\nendif\n",
        Reason::Large => return assemble(&format!("vs_2_0\nmov r0, c0\ncall l0\nmov oPos, r0\nret\n{calls}")),
        Reason::Stage | Reason::Argument => unreachable!(),
    };
    assemble(text)
}

const NOWHERE: Places = Places { bindings: &[], zero: None, data: None, fused: false };

/// Every reason there is comes with an example.
#[test]
fn every_reason_is_met() {
    let list = crate::common::draw::bindings(0, 16);
    let bound = crate::common::draw::places(&list);
    for &reason in Reason::ALL {
        let said = match reason {
            Reason::Stage => parse(&assemble("vs_1_1\ndcl_position v0\nmov oPos, v0\n")).unwrap().translate(&State::Pixel(PixelKey::default()), &bound).map(drop),
            Reason::Argument => {
                let mut key = FixedPixel::default();
                key.stages[0].color = fixed::Combine { op: 2, args: [0, 9, 0] };
                fixed_pixel(&key, &bound).map(drop)
            }
            _ => parse(&broken(reason)).and_then(|p| p.translate(&State::Vertex(VertexKey::default()), &bound)).map(drop),
        };
        assert_eq!(said, Err(reason.into()), "{reason:?}");
    }
    // And what the caller did not bind.
    let shader = parse(&assemble("vs_1_1\ndcl_position v0\nmov oPos, v0\n")).unwrap();
    let said = shader.translate(&State::Vertex(VertexKey::default()), &NOWHERE).map(drop);
    assert_eq!(said, Err(Refused::Unbound(Class::Constants, 0, 0)));
}

/// A digit for each case the validator answered.
fn digits(said: &str, good: impl Fn(&str) -> bool) -> String {
    let answers = said.lines().filter(|l| !l.starts_with("case "));
    answers.map(|a| if good(a) { '1' } else { '0' }).collect()
}

/// The shaders that Windows takes: its validator, or a device's driver.
fn taken(name: &str, args: &[&str], shaders: Vec<Vec<u32>>) -> Vec<Vec<u32>> {
    let input = shaders.iter().enumerate().map(|(n, words)| format!("case {n}\nwords{}\n", words.iter().map(|w| format!(" {w:x}")).collect::<String>())).collect();
    let said = kept_as(name, args, input, |said| digits(said, |a| a == "ok"));
    assert_eq!(said.len(), shaders.len());
    shaders.into_iter().zip(said.chars()).filter(|s| s.1 == '1').map(|s| s.0).collect()
}

/// Windows and this crate know the same instructions in every model.
#[test]
fn models_have_their_instructions() {
    // The last is said to a `dcl` whose two operands are there.
    let unknown = ["Unrecognized", "not supported", "not valid in", "Invalid instruction", "not allowed", "should have exactly 2"];
    let models = [(0xfffe, &[0x11, 0x20, 0x21, 0x30][..]), (0xffff, &[0x11, 0x12, 0x13, 0x14, 0x20, 0x21, 0x30])];
    let (mut input, mut ours) = (String::new(), String::new());
    for code in (0..100).chain([0xfffd]) {
        for (kind, model) in models.iter().flat_map(|(kind, models)| models.iter().map(move |m| (*kind, *m))) {
            let op = Op::from_code(code);
            let operands = match op {
                Some(Op::Dcl) => vec![0x8000_0000, 0x900f_0000],
                _ => {
                    let (writes, reads) = op.map_or((true, 1), |op| op.form(model));
                    let mut operands = vec![R0_SRC; usize::from(writes) + reads];
                    // The old models' instructions all begin with where they write.
                    if let Some(first) = operands.first_mut().filter(|_| writes || model < 0x20) {
                        *first = R0;
                    }
                    operands
                }
            };
            let length = if model >= 0x20 { (operands.len() as u32) << 24 } else { 0 };
            let version = kind << 16 | u32::from(model >> 4) << 8 | u32::from(model & 15);
            let words: String = [version, code | length].iter().chain(&operands).map(|w| format!(" {w:x}")).collect();
            input += &format!("case {code}\nwords{words} ffff\n");
            ours.push(if op.is_some_and(|op| op.exists(kind == 0xffff, model)) { '1' } else { '0' });
        }
    }
    let theirs = kept_as("instructions", &["valid"], input, |said| digits(said, |a| !unknown.iter().any(|u| a.contains(u))));
    let wrong: Vec<_> = ours.chars().zip(theirs.chars()).enumerate().filter(|(_, (a, b))| a != b).map(|(n, _)| (n / 11, n % 11)).collect();
    assert!(ours.len() == theirs.len() && wrong.is_empty(), "instruction and model: {wrong:?}");
}

/// Shaders with a bit or a word changed: what the validator and WARP still
/// take is read, and translated.
#[test]
fn what_windows_takes_is_read() {
    let mut r = Random::new(3);
    let mut shaders = Vec::new();
    for case in noted(TESTS) {
        for words in [case.vertex, case.pixel].into_iter().flatten() {
            for _ in 0..8 {
                let mut words = words.clone();
                let at = 1 + r.below(words.len() - 1);
                match r.below(4) {
                    0 => words[at] = words[1 + r.below(words.len() - 1)],
                    1 => words[at] = words[at] & !0x7ff | r.next() & 7,
                    _ => words[at] ^= 1 << r.below(32),
                }
                shaders.push(words);
            }
        }
    }
    let all = shaders.len();
    let shaders = taken("mutated-taken", &["valid", "warp"], taken("mutated", &["valid"], shaders));
    assert!(shaders.len() > all / 8);
    let list = crate::common::draw::bindings(0, 16);
    let mut wrong = Vec::new();
    for words in &shaders {
        let state = if words[0] >> 16 == 0xffff { State::Pixel(PixelKey::default()) } else { State::Vertex(VertexKey::default()) };
        if let Err(e) = parse(words).and_then(|p| p.translate(&state, &crate::common::draw::places(&list))) {
            wrong.push(format!("{e:?}: {words:x?}\n{}", decode(words).map_or(String::new(), |l| l.to_string())));
        }
    }
    assert!(wrong.is_empty(), "{} are refused:\n{}", wrong.len(), wrong.join("\n"));
}
