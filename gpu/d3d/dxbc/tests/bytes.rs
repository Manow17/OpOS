//! Words to instructions and back, the listing, and broken bytes.

mod common;

use common::record::cases;
use opos_dxbc::{Code, Inst, Opcode, Token, decode, encode, parse};
use opos_dxcontainer::Container;

/// Every recorded shader comes back byte for byte.
#[test]
fn written_as_read() {
    for case in cases() {
        let container = Container::read(&case.code).unwrap();
        let bytes = container.tokens().unwrap();
        let code = decode(bytes).unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        assert!(encode(&code) == bytes, "{} is written otherwise", case.name);
    }
}

/// `examples/listing.rs` compares listings with those of Microsoft's compiler;
/// this holds the words of a few.
#[test]
fn listed() {
    let all = cases();
    let lines = |name: &str| -> Vec<String> {
        let case = all.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no {name}"));
        parse(&case.code).unwrap().code().show().lines().map(str::to_string).collect()
    };
    let pairs = lines("cs pairs");
    for line in [
        "cs_5_0",
        "dcl_constantbuffer CB0[16], dynamicIndexed",
        "dcl_indexableTemp x0[8], 4",
        "dcl_thread_group 8, 1, 1",
        "imul r2.xyzw, r3.xyzw, r0.xyzw, r1.xyzw",
        "umul r2.xz, r2.yw, r0.xyzw, r1.yyzz",
        "ftod r2.zw, cb0[r9.x + 0].xyzw",
        "dmul_sat r2.zw, -r4.xyzw, |r5.xyzw|",
        "store_raw u0.xyzw, r8.y, r2.xyzw",
        "ret",
    ] {
        assert!(pairs.iter().any(|l| l.trim() == line), "no {line} in\n{}", pairs.join("\n"));
    }
    // Blocks stand deeper.
    let flow = lines("cs flow");
    let depth = |what: &str| flow.iter().filter(|l| l.trim() == what).map(|l| l.len() - l.trim_start().len()).max();
    assert_eq!((depth("continue"), depth("endswitch"), depth("ret")), (Some(4), Some(2), Some(4)));
}

/// A shader cut off anywhere, or with any word turned over, is an error or
/// another shader; never a panic.
#[test]
fn broken_bytes() {
    let places = opos_gputypes::front::Places { bindings: &[], zero: None, data: None, fused: false };
    for case in cases().iter().step_by(48) {
        let bytes = Container::read(&case.code).unwrap().tokens().unwrap();
        for end in 0..bytes.len().min(400) {
            assert!(decode(&bytes[..end]).is_err(), "{} cut off at {end}", case.name);
        }
        let at = case.code.windows(4).position(|w| w == &bytes[..4]).unwrap();
        for word in 0..(bytes.len() / 4).min(300) {
            for bit in [0, 11, 20, 31] {
                let mut code = case.code.clone();
                code[at + 4 * word + bit / 8] ^= 1 << (bit % 8);
                if let Ok(p) = parse(&code) {
                    let _ = (p.code().show(), p.translate(&places));
                }
            }
        }
    }
}

/// As deep as this no shader nests, and it costs no stack.
#[test]
fn deep_nesting() {
    let deep = |n: usize| {
        let on = |op| Token::Do(Inst::new(op, vec![]));
        let tokens = (0..n).map(|_| on(Opcode::Loop)).chain((0..n).map(|_| on(Opcode::EndLoop))).chain([on(Opcode::Ret)]).collect();
        encode(&Code { stage: opos_gputypes::shader::Stage::Compute, major: 5, minor: 0, tokens })
    };
    let made = |n| {
        let words = deep(n);
        parse(&opos_dxcontainer::write(&[opos_dxcontainer::Part { name: *b"SHEX", data: &words }])).map(|_| ())
    };
    assert!(made(100_000).is_err());
}
