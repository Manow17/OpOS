//! Which instructions the recorded shaders reach, and what becomes of the
//! others: nothing is left out without a reason that stands here.

mod common;

use common::record::cases;
use opos_dxbc::{Code, Declare, File, Given, Index, Inst, Opcode, Operand, Range, Select, Token, encode, parse};
use opos_dxcontainer::{Container, Form, Part, write, write_signature};
use opos_gputypes::front::{Binding, Class, Front, Places, Refused, Where};
use opos_gputypes::shader::{Op, Stage};
use std::collections::BTreeSet;

/// Those no recorded shader has, and why.
const UNREACHED: [(Opcode, &str); 5] = [
    (Opcode::EmitThenCut, "written as two by Microsoft's compiler; see `one_for_two`"),
    (Opcode::EmitThenCutStream, "the same"),
    (Opcode::InterfaceCall, "refused: class linkage"),
    (Opcode::Abort, "refused: it only speaks to the debug layer"),
    (Opcode::DebugBreak, "nothing without a debugger, like nop"),
];

#[test]
fn every_instruction_is_reached() {
    let mut reached = BTreeSet::new();
    for case in cases() {
        let p = parse(&case.code).unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
        reached.extend(p.code().tokens.iter().filter_map(|t| if let Token::Do(i) = t { Some(i.op as u16) } else { None }));
    }
    let missed: Vec<&str> = Opcode::ALL.iter().filter(|o| !reached.contains(&(**o as u16))).map(|o| o.name()).collect();
    assert_eq!(missed, UNREACHED.map(|(o, _)| o.name()));
}

const PLACES: Places = Places {
    bindings: &[
        Binding { class: Class::Constants, space: 0, first: 0, count: 14, to: Where::Address { word: 2, bytes: 256 } },
        Binding { class: Class::View, space: 0, first: 0, count: 128, to: Where::Table { word: 4, first: 0 } },
        Binding { class: Class::Access, space: 0, first: 0, count: 64, to: Where::Table { word: 5, first: 0 } },
        Binding { class: Class::Sampler, space: 0, first: 0, count: 16, to: Where::Table { word: 6, first: 0 } },
    ],
    zero: None,
    data: Some(0),
    fused: false,
};

fn container(code: &Code) -> Vec<u8> {
    let (none, words) = (write_signature(Form::Plain, &[]), encode(code));
    write(&[Part { name: *b"ISGN", data: &none }, Part { name: *b"OSGN", data: &none }, Part { name: *b"SHEX", data: &words }])
}

/// A compute shader of these tokens.
fn compute(tokens: Vec<Token>) -> Result<Front, Refused> {
    let mut all = vec![Token::Declare(Declare::Temps(2)), Token::Declare(Declare::Group([1, 1, 1]))];
    all.extend(tokens);
    all.push(Token::Do(Inst::new(Opcode::Ret, vec![])));
    parse(&container(&Code { stage: Stage::Compute, major: 5, minor: 0, tokens: all }))?.translate(&PLACES)
}

fn temp(select: Select) -> Operand {
    Operand::new(File::Temp, select, vec![Index::at(0)])
}

fn mov(from: Operand) -> Token {
    Token::Do(Inst::new(Opcode::Mov, vec![temp(Select::Mask(1)), from]))
}

#[test]
fn refused_with_a_reason() {
    let refused = |tokens: Vec<Token>| match compute(tokens) {
        Err(Refused::Unsupported(why)) => why,
        other => panic!("{:?}", other.map(|_| "translated")),
    };
    let op = |op, operands| vec![Token::Do(Inst::new(op, operands))];
    assert_eq!(refused(op(Opcode::Abort, vec![])), "abort");
    assert_eq!(compute(op(Opcode::DebugBreak, vec![])), compute(vec![]));
    let this = Operand::new(File::Interface, Select::None, vec![Index::at(0), Index::at(0)]);
    assert_eq!(refused(op(Opcode::InterfaceCall, vec![this])), "class linkage");
    let one = |file, index: usize| vec![mov(Operand::new(file, Select::Of(0), vec![Index::at(0); index]))];
    assert_eq!(refused(one(File::This, 2)), "class linkage");
    assert_eq!(refused(one(File::CycleCounter, 0)), "cycle counter");
    assert_eq!(refused(one(File::InnerCoverage, 0)), "inner coverage");
}

#[test]
fn broken_shaders_say_why() {
    let broken = |tokens: Vec<Token>| match compute(tokens) {
        Err(Refused::Broken(why)) => why,
        other => panic!("{:?}", other.map(|_| "translated")),
    };
    let op = |op| Token::Do(Inst::new(op, vec![]));
    for tokens in [vec![op(Opcode::EndIf)], vec![op(Opcode::Loop)], vec![op(Opcode::Else)], vec![op(Opcode::Break)], vec![op(Opcode::Case)], vec![op(Opcode::Mov)]] {
        assert!(!broken(tokens).is_empty());
    }
    // An absolute value only floats have.
    let whole = Token::Do(Inst::new(Opcode::IAdd, vec![temp(Select::Mask(1)), Operand { absolute: true, ..temp(Select::Of(0)) }, temp(Select::Of(1))]));
    assert_eq!(broken(vec![whole]), "the absolute value of a whole number");
    assert!(!broken(vec![mov(Operand::new(File::IndexableTemp, Select::Of(0), vec![Index::at(7), Index::at(0)]))]).is_empty());
}

/// Forty subroutines of which each calls the next one twice, and the last does
/// something long: a small shader, but nothing that has an end soon.
#[test]
fn small_but_endless() {
    let to = |op, n| Token::Do(Inst::new(op, vec![Operand::new(File::Label, Select::None, vec![Index::at(n)])]));
    let end = || Token::Do(Inst::new(Opcode::Ret, vec![]));
    let long = Token::Do(Inst::new(Opcode::DDiv, vec![temp(Select::Mask(15)), temp(Select::Swizzle([0, 1, 2, 3])), temp(Select::Swizzle([2, 3, 0, 1]))]));
    let made = |depth: u32| {
        let calls = (0..depth).flat_map(|n| [to(Opcode::Label, n), to(Opcode::Call, n + 1), to(Opcode::Call, n + 1), end()]);
        compute([to(Opcode::Call, 0), end()].into_iter().chain(calls).chain([to(Opcode::Label, depth), long.clone()]).collect())
    };
    assert!(made(4).is_ok());
    assert!(matches!(made(40), Err(Refused::Large(_))));
}

/// `emitthencut` is `emit` and `cut`.
#[test]
fn one_for_two() {
    let mut seen = 0;
    for case in cases().iter().filter(|c| c.name.starts_with("gs ")) {
        let program = parse(&case.code).unwrap();
        // Each emit becomes emit and cut, and the one instruction for both.
        let with = |both: bool| {
            let mut code = program.code().clone();
            code.tokens = code.tokens.into_iter().flat_map(|t| match t {
                Token::Do(i) if matches!(i.op, Opcode::Emit | Opcode::EmitStream) => {
                    let streams = i.op == Opcode::EmitStream;
                    let (one, cut) = if streams { (Opcode::EmitThenCutStream, Opcode::CutStream) } else { (Opcode::EmitThenCut, Opcode::Cut) };
                    let other = |op| Token::Do(Inst { op, ..i.clone() });
                    if both { vec![other(one)] } else { vec![other(i.op), other(cut)] }
                }
                t => vec![t],
            }).collect();
            let c = Container::read(&case.code).unwrap();
            let words = encode(&code);
            let parts: Vec<Part> = c.parts().map(|p| if matches!(&p.name, b"SHDR" | b"SHEX") { Part { name: p.name, data: &words } } else { p }).collect();
            parse(&write(&parts)).unwrap().translate(&PLACES).unwrap()
        };
        assert_eq!(with(true), with(false), "{}", case.name);
        seen += 1;
    }
    assert!(seen > 0);
}

/// `eval_*` of an input taken by index: any input it may mean, at that place.
#[test]
fn evaluated_by_index() {
    let case = cases().into_iter().find(|c| c.name.starts_with("ps evaluate 5_0")).unwrap();
    let mut code = parse(&case.code).unwrap().code().clone();
    let slots = |code: &Code| {
        let c = Container::read(&case.code).unwrap();
        let words = encode(code);
        let parts: Vec<Part> = c.parts().map(|p| if matches!(&p.name, b"SHDR" | b"SHEX") { Part { name: p.name, data: &words } } else { p }).collect();
        let front = parse(&write(&parts)).unwrap().translate(&PLACES).unwrap();
        let taken = |i: &opos_gputypes::shader::Inst| if let Op::InputAt { slot, .. } = i.op { Some(slot) } else { None };
        front.shader.blocks.iter().flatten().filter_map(taken).collect::<Vec<_>>()
    };
    let evals = |i: &Inst| matches!(i.op, Opcode::EvalCentroid | Opcode::EvalSampleIndex | Opcode::EvalSnapped);
    let before = slots(&code);
    for t in &mut code.tokens {
        if let Token::Do(i) = t && evals(i) {
            i.operands[1].index[0] = Index::by(0, temp(Select::Of(0)));
        }
    }
    let (after, all) = (slots(&code), BTreeSet::from_iter(before.clone()));
    // Every evaluation asks for each interpolated input now.
    assert!(all.len() > 1 && after.len() > before.len());
    assert!(all.is_subset(&BTreeSet::from_iter(after)));
}

/// The constants a shader indexes come along, if they are many.
#[test]
fn own_constants_need_a_place() {
    let words: Vec<u32> = (0..256).collect();
    let id = Token::Declare(Declare::Input { register: Operand::new(File::ThreadId, Select::Mask(1), vec![]), interpolation: None, given: Given::Plain });
    let code = |index| vec![id.clone(), Token::Constants(words.clone()), mov(Operand::new(File::ImmediateConstantBuffer, Select::Of(0), vec![index]))];
    let front = compute(code(Index::by(0, Operand::new(File::ThreadId, Select::Of(0), vec![])))).unwrap();
    assert_eq!(front.data, words);
    // Known ones are part of the code.
    assert!(compute(code(Index::at(1))).unwrap().data.is_empty());
}

#[test]
fn constant_buffers_by_index_need_a_table() {
    let range = Range { id: 0, low: 0, high: 3, space: 0 };
    let id = Token::Declare(Declare::Input { register: Operand::new(File::ThreadId, Select::Mask(1), vec![]), interpolation: None, given: Given::Plain });
    let by = Index::by(0, Operand::new(File::ThreadId, Select::Of(0), vec![]));
    let read = mov(Operand::new(File::ConstantBuffer, Select::Of(0), vec![Index::at(0), by, Index::at(0)]));
    let tokens = vec![Token::Declare(Declare::Temps(1)), Token::Declare(Declare::Group([1, 1, 1])), id, Token::Declare(Declare::ConstantBuffer { range, size: 1, dynamic: true }), read, Token::Do(Inst::new(Opcode::Ret, vec![]))];
    let program = parse(&container(&Code { stage: Stage::Compute, major: 5, minor: 1, tokens })).unwrap();
    assert!(matches!(program.translate(&PLACES), Err(Refused::Unsupported(why)) if why.contains("in no table")));
    let table = [Binding { class: Class::Constants, space: 0, first: 0, count: 4, to: Where::Table { word: 4, first: 0 } }];
    assert!(program.translate(&Places { bindings: &table, ..PLACES }).is_ok());
}
