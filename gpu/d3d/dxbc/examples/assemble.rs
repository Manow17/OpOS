//! Makes compute shaders for `windows/judge.cpp` that Microsoft's compiler
//! would never write:
//!
//! ```text
//! cargo run -p opos-dxbc --example assemble <folder> windows/programs/*.asm
//! cargo run -p opos-dxbc --example assemble <folder> random <count> [first seed]
//! ```
//!
//! A program is a listing without declarations, as `show.rs` writes it, one
//! instruction a line, `//` before what is said of it. There are r0 to r15,
//! x0 with 8 registers, cb0 and cb1, t2, u0, g0 with 64 bytes and vThreadID.
//! `icb 1 2 3 4 ...` gives it constants.

use opos_dxbc::{Code, Declare, File, Given, Index, Inst, Opcode, Operand, Reads, Select, Token, encode, flags, sync};
use opos_dxcontainer::{Form, Part, write, write_signature};
use opos_gputypes::shader::Stage;
use std::ops::Range;
use std::path::Path;

fn container(tokens: Vec<Token>) -> Vec<u8> {
    let mut all = vec![
        Token::Declare(Declare::Flags(flags::REFACTORING | flags::DOUBLES)),
        Token::Declare(Declare::ConstantBuffer { range: opos_dxbc::Range::one(0), size: 16, dynamic: true }),
        Token::Declare(Declare::ConstantBuffer { range: opos_dxbc::Range::one(1), size: 16, dynamic: true }),
        Token::Declare(Declare::ResourceRaw(opos_dxbc::Range::one(2))),
        Token::Declare(Declare::StorageRaw { range: opos_dxbc::Range::one(0), flags: 0 }),
        Token::Declare(Declare::Input { register: Operand::new(File::ThreadId, Select::Mask(7), vec![]), interpolation: None, given: Given::Plain }),
        Token::Declare(Declare::Temps(16)),
        Token::Declare(Declare::IndexableTemp { register: 0, size: 8, components: 4 }),
        Token::Declare(Declare::SharedRaw { register: 0, bytes: 64 }),
        Token::Declare(Declare::Group([8, 1, 1])),
    ];
    // The shader's own constants stand behind the flags.
    let (own, rest): (Vec<Token>, Vec<Token>) = tokens.into_iter().partition(|t| matches!(t, Token::Constants(_)));
    all.splice(1..1, own);
    all.extend(rest);
    let code = encode(&Code { stage: Stage::Compute, major: 5, minor: 0, tokens: all });
    let none = write_signature(Form::Plain, &[]);
    write(&[Part { name: *b"ISGN", data: &none }, Part { name: *b"OSGN", data: &none }, Part { name: *b"SHEX", data: &code }])
}

const LETTERS: &str = "xyzw";

fn letter(c: char) -> u8 {
    LETTERS.find(c).unwrap_or_else(|| panic!("no component {c}")) as u8
}

/// `written`: letters are a mask, else a swizzle or one component.
fn select(letters: &str, written: bool) -> Select {
    let all: Vec<u8> = letters.chars().map(letter).collect();
    match all[..] {
        _ if written => Select::Mask(all.iter().fold(0, |m, c| m | 1 << c)),
        [one] => Select::Of(one),
        [x, y, z, w] => Select::Swizzle([x, y, z, w]),
        _ => panic!("{letters}: one letter or four"),
    }
}

fn number(text: &str, float: bool) -> u32 {
    if let Some(hex) = text.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).expect("a hexadecimal number")
    } else if float || text.contains('.') {
        text.parse::<f32>().expect("a number").to_bits()
    } else {
        text.parse::<i64>().expect("a number") as u32
    }
}

fn file(name: &str) -> (File, Option<u32>) {
    if let Some(n) = name.strip_prefix("label") {
        return (File::Label, n.parse().ok());
    }
    match name {
        "vThreadID" => return (File::ThreadId, None),
        "icb" => return (File::ImmediateConstantBuffer, None),
        "null" => return (File::Null, None),
        _ => {}
    }
    let digits = name.trim_start_matches(char::is_alphabetic);
    let file = match &name[..name.len() - digits.len()] {
        "r" => File::Temp,
        "x" => File::IndexableTemp,
        "cb" => File::ConstantBuffer,
        "t" => File::Resource,
        "u" => File::Storage,
        "g" => File::Shared,
        _ => panic!("no register {name}"),
    };
    (file, digits.parse().ok())
}

fn operand(text: &str, written: bool, float: bool) -> Operand {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('-') {
        return Operand { negate: true, ..operand(rest, written, float) };
    }
    if let Some(rest) = text.strip_prefix('|') {
        return Operand { absolute: true, ..operand(rest.trim_end_matches('|'), written, float) };
    }
    for (open, file) in [("l(", File::Immediate32), ("d(", File::Immediate64)] {
        if let Some(list) = text.strip_prefix(open) {
            let list = list.trim_end_matches(')').split(',').map(str::trim);
            let words: Vec<u32> = match file {
                File::Immediate32 => list.map(|n| number(n, float)).collect(),
                _ => list.flat_map(|n| { let b = n.parse::<f64>().expect("a number").to_bits(); [b as u32, (b >> 32) as u32] }).collect(),
            };
            let select = if words.len() == 1 { Select::One } else { Select::Swizzle([0, 1, 2, 3]) };
            return Operand { words, ..Operand::new(file, select, vec![]) };
        }
    }
    let (name, letters) = match text.rfind('.') {
        Some(dot) if !text[dot..].contains(']') => (&text[..dot], Some(&text[dot + 1..])),
        _ => (text, None),
    };
    let (name, inner) = name.split_once('[').map_or((name, None), |(n, i)| (n, Some(i.trim_end_matches(']'))));
    let (file, first) = file(name);
    let mut index: Vec<Index> = first.map(Index::at).into_iter().collect();
    if let Some(inner) = inner {
        index.push(match inner.split_once('+') {
            Some((by, base)) => Index::by(base.trim().parse().expect("an index"), operand(by, false, false)),
            None if inner.starts_with(|c: char| c.is_ascii_digit()) => Index::at(inner.parse().expect("an index")),
            None => Index::by(0, operand(inner, false, false)),
        });
    }
    Operand::new(file, letters.map_or(Select::None, |l| select(l, written)), index)
}

/// Splits at commas that stand in no brackets.
fn parts(text: &str) -> Vec<&str> {
    let (mut depth, mut from, mut all) = (0, 0, Vec::new());
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                all.push(&text[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    all.push(&text[from..]);
    all.retain(|p| !p.trim().is_empty());
    all
}

const SATURATE: u32 = 1 << 13;
const NONZERO: u32 = 1 << 18;

fn line(text: &str) -> Option<Token> {
    let text = text.split("//").next().unwrap_or_default().trim();
    let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
    if word.is_empty() {
        return None;
    }
    if word == "icb" {
        return Some(Token::Constants(rest.split_whitespace().map(|n| number(n, false)).collect()));
    }
    let (mut name, mut controls) = (word.to_string(), 0);
    for (end, bits) in [("_sat", SATURATE), ("_nz", NONZERO), ("_z", 0)] {
        if let Some(stem) = word.strip_suffix(end).filter(|s| Opcode::ALL.iter().any(|o| o.name() == *s)) {
            (name, controls) = (stem.to_string(), bits);
        }
    }
    if let Some(bits) = name.strip_prefix("sync_") {
        for (part, bit) in [("t", sync::THREADS), ("g", sync::SHARED), ("ugroup", sync::STORAGE_GROUP), ("uglobal", sync::STORAGE)] {
            controls |= if bits.split('_').any(|b| b == part) { bit << 11 } else { 0 };
        }
        name = "sync".into();
    }
    let op = *Opcode::ALL.iter().find(|o| o.name() == name).unwrap_or_else(|| panic!("no instruction {name}"));
    let operands = parts(rest).iter().enumerate().map(|(i, p)| operand(p, i < op.operands().0, op.reads() == Reads::Float)).collect();
    Some(Token::Do(Inst { controls, ..Inst::new(op, operands) }))
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        let x = self.0 ^ self.0 >> 32;
        x.wrapping_mul(0xd6e8_feb8_6659_fd93) >> 24
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())]
    }

    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
}

/// Writes random programs of exact instructions. Floats live in r0 to r3,
/// integers in r4 to r7, so that no bits of a NaN become numbers; r8 on counts
/// loops, x0 holds integers.
struct Writer {
    r: Random,
    out: Vec<String>,
    /// Registers that may count loops here.
    loops: Range<usize>,
    labels: usize,
    left: usize,
}

const FLOAT: [(&str, usize); 12] = [("add", 2), ("mul", 2), ("mad", 3), ("min", 2), ("max", 2), ("frc", 1), ("round_ne", 1), ("round_ni", 1), ("round_pi", 1), ("round_z", 1), ("mov", 1), ("add", 2)];
const WHOLE: [(&str, usize); 28] = [
    ("iadd", 2), ("and", 2), ("or", 2), ("xor", 2), ("not", 1), ("ineg", 1), ("imad", 3), ("umad", 3), ("imax", 2), ("imin", 2), ("umax", 2), ("umin", 2), ("ishl", 2), ("ishr", 2),
    ("ushr", 2), ("ieq", 2), ("ine", 2), ("ige", 2), ("ilt", 2), ("uge", 2), ("ult", 2), ("countbits", 1), ("firstbit_hi", 1), ("firstbit_lo", 1), ("firstbit_shi", 1), ("bfrev", 1), ("ubfe", 3), ("ibfe", 3),
];
const TWO: [&str; 5] = ["imul", "umul", "udiv", "uaddc", "usubb"];

impl Writer {
    fn mask(&mut self) -> String {
        let m = 1 + self.r.below(15);
        LETTERS.chars().enumerate().filter(|(i, _)| m >> i & 1 != 0).map(|(_, c)| c).collect()
    }

    fn swizzle(&mut self) -> String {
        let one = |r: &mut Random| LETTERS.as_bytes()[r.below(4)] as char;
        if self.r.chance(3) { one(&mut self.r).into() } else { (0..4).map(|_| one(&mut self.r)).collect() }
    }

    fn to(&mut self, float: bool) -> String {
        if !float && self.r.chance(8) {
            let at = if self.r.chance(2) { format!("r9.x + {}", self.r.below(5)) } else { self.r.below(8).to_string() };
            return format!("x0[{at}].{}", self.mask());
        }
        format!("r{}.{}", self.r.below(4) + if float { 0 } else { 4 }, self.mask())
    }

    fn from(&mut self, float: bool) -> String {
        let kind = self.r.below(10);
        let s = self.swizzle();
        let plain = match kind {
            0 if float => return self.r.of(&["l(0.5)", "l(1.0, -2.0, 0.25, 3.5)", "l(0x7f800000)", "l(0x00800000, 0x80000000, 0x3f800000, 0x7fc00000)"]).into(),
            0 => return self.r.of(&["l(1)", "l(7, 31, 32, 255)", "l(0x80000000)", "l(-1, 0, 0x7fffffff, 3)"]).into(),
            1 => format!("cb{}[{}].{s}", usize::from(!float), self.r.below(16)),
            2 => format!("cb{}[r9.x + {}].{s}", usize::from(!float), self.r.below(12)),
            3 if !float => format!("x0[r9.x + {}].{s}", self.r.below(5)),
            4 if !float => format!("x0[{}].{s}", self.r.below(8)),
            5 if !float => format!("icb[r9.x + {}].{s}", self.r.below(8)),
            _ => format!("r{}.{s}", self.r.below(4) + if float { 0 } else { 4 }),
        };
        match self.r.below(8) {
            0 => format!("-{plain}"),
            1 if float => format!("|{plain}|"),
            2 if float => format!("-|{plain}|"),
            _ => plain,
        }
    }

    fn list(&mut self, float: bool, n: usize) -> String {
        (0..n).map(|_| format!(", {}", self.from(float))).collect()
    }

    fn push(&mut self, s: String) {
        self.out.push(s);
    }

    fn simple(&mut self) {
        match self.r.below(12) {
            0..=3 => {
                let (op, n) = self.r.of(&FLOAT);
                let sat = if self.r.chance(6) { "_sat" } else { "" };
                let mut s = format!("{op}{sat} {}", self.to(true));
                // Of 0 and -0 either is the greater one: they do not meet here.
                s += &if matches!(op, "min" | "max") { format!("{}, l(1.0, -2.0, 0.25, 3.5)", self.list(true, 1)) } else { self.list(true, n) };
                self.push(s);
            }
            4..=6 => {
                let (op, n) = self.r.of(&WHOLE);
                let s = format!("{op} {}{}", self.to(false), self.list(false, n));
                self.push(s);
            }
            7 => {
                let op = self.r.of(&TWO);
                let a = self.to(false);
                let b = match self.r.below(4) {
                    0 => "null".into(),
                    // WARP takes the carry wrong where the sum is not written.
                    _ if matches!(op, "uaddc" | "usubb") => format!("r{}.{}", 4 + self.r.below(4), a.rsplit('.').next().unwrap_or_default()),
                    _ => self.to(false),
                };
                let s = format!("{op} {a}, {b}{}", self.list(false, 2));
                self.push(s);
            }
            8 => {
                let op = self.r.of(&["lt", "ge", "eq", "ne", "ftoi", "ftou"]);
                let n = if op.starts_with("fto") { 1 } else { 2 };
                let s = format!("{op} {}{}", self.to(false), self.list(true, n));
                self.push(s);
            }
            9 => {
                let s = if self.r.chance(2) {
                    // Small enough that both sides make the same float of it.
                    format!("ushr r8.y, {}, l(9)\nutof {}, r8.y", self.from(false), self.to(true))
                } else {
                    format!("itof {}, {}", self.to(true), self.from(false))
                };
                s.lines().for_each(|l| self.push(l.into()));
            }
            10 => {
                let float = self.r.chance(2);
                // Their minus is a float's: whole numbers that look like a NaN would not survive it.
                let from = self.list(float, 2);
                let from = if float { from } else { from.replace(", -", ", ") };
                let s = if self.r.chance(2) {
                    format!("movc {}, {}{}", self.to(float), self.from(false), from)
                } else {
                    let (a, b) = (self.to(float), self.to(float));
                    format!("swapc {a}, {b}, {}{}", self.from(false), from)
                };
                self.push(s);
            }
            _ => {
                let s = format!("bfi {}{}", self.to(false), self.list(false, 4));
                self.push(s);
            }
        }
    }

    fn condition(&mut self) -> String {
        let test = self.r.of(&["_nz", "_z"]);
        format!("{test} {}", self.one())
    }

    /// One component of an integer.
    fn one(&mut self) -> String {
        let c = self.r.of(&["x", "y", "z", "w"]);
        format!("r{}.{c}", 4 + self.r.below(4))
    }

    /// `out`: what may leave a block here; `functions`: whether calls may stand here.
    fn block(&mut self, depth: usize, out: &[&str], functions: bool) {
        for _ in 0..1 + self.r.below(5) {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            match self.r.below(if depth < 4 { 14 } else { 10 }) {
                0..=8 => self.simple(),
                9 if !out.is_empty() => {
                    let s = self.r.of(out);
                    let s = format!("{s}{}", self.condition());
                    self.push(s);
                }
                10 | 11 => {
                    let s = format!("if{}", self.condition());
                    self.push(s);
                    self.block(depth + 1, out, functions);
                    if self.r.chance(2) {
                        self.push("else".into());
                        self.block(depth + 1, out, functions);
                    }
                    self.push("endif".into());
                }
                12 => {
                    if self.loops.start == self.loops.end {
                        continue;
                    }
                    let n = self.loops.start;
                    self.loops.start += 1;
                    let turns = 1 + self.r.below(6);
                    self.push(format!("mov r{n}.x, l(0)"));
                    self.push("loop".into());
                    self.push(format!("ige r{n}.y, r{n}.x, l({turns})"));
                    self.push(format!("breakc_nz r{n}.y"));
                    self.push(format!("iadd r{n}.x, r{n}.x, l(1)"));
                    let mut all: Vec<&str> = out.iter().copied().filter(|o| *o == "retc").collect();
                    all.extend(["breakc", "continuec"]);
                    self.block(depth + 1, &all, functions);
                    self.push("endloop".into());
                }
                13 => {
                    let on = self.one();
                    self.push(format!("and r9.y, {on}, l(7)"));
                    self.push("switch r9.y".into());
                    let cases = 1 + self.r.below(4);
                    let default = self.r.below(cases + 2);
                    let mut all = out.to_vec();
                    all.retain(|o| *o != "breakc");
                    all.push("breakc");
                    for k in 0..cases {
                        self.push(format!("case l({k})"));
                        if self.r.chance(4) {
                            self.push(format!("case l({})", k + 4));
                        }
                        if default == k {
                            self.push("default".into());
                        }
                        self.block(depth + 1, &all, functions);
                        if self.r.below(3) > 0 || k + 1 == cases {
                            self.push("break".into());
                        }
                    }
                    self.push("endswitch".into());
                }
                _ if functions && self.labels > 0 => {
                    let l = self.r.below(self.labels);
                    // No `callc`: with a `retc` inside WARP does otherwise than with an `if` around a `call`.
                    let on = self.r.chance(2).then(|| self.condition());
                    on.iter().for_each(|on| self.push(format!("if{on}")));
                    self.push(format!("call label{l}"));
                    on.iter().for_each(|_| self.push("endif".into()));
                }
                _ => {}
            }
        }
    }

    fn program(seed: u64) -> String {
        let mut w = Writer { r: Random(seed), out: Vec::new(), loops: 10..14, labels: 2, left: 40 };
        w.push("icb 1 2 3 4 5 6 7 8 0 -1 -2 -3 0x7fffffff 0x80000000 100 1000 0 0 0 1 9 8 7 6".into());
        w.push("mov r8.x, vThreadID.x\nand r9.x, vThreadID.x, l(3)".into());
        for k in 0..4 {
            w.push(format!("mov r{k}.xyzw, cb0[r8.x + {}]", k * 3).replace(']', "].xyzw"));
            w.push(format!("mov r{}.xyzw, cb1[r9.x + {}].xyzw", k + 4, k * 4));
        }
        (0..8).for_each(|k| w.push(format!("mov x0[{k}].xyzw, cb1[{}].wzyx", k + 3)));
        w.block(0, &[], true);
        w.push("ishl r8.y, vThreadID.x, l(9)".into());
        for k in 0..16 {
            let from = if k < 8 { format!("r{k}") } else { format!("x0[{}]", k - 8) };
            w.push(format!("mov r8.zw, l(0, 0, {}, 0)", k * 16));
            w.push("iadd r8.z, r8.z, r8.y".into());
            w.push(format!("store_raw u0.xyzw, r8.z, {from}.xyzw"));
        }
        w.push("ret".into());
        for l in 0..2 {
            w.push(format!("label label{l}"));
            (w.left, w.loops) = (10, 14 + l..15 + l);
            // The first is called by the second too.
            w.labels = l;
            w.block(1, &["retc"], true);
            w.push("ret".into());
        }
        w.out.join("\n")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = Path::new(&args[0]);
    std::fs::create_dir_all(folder).expect("a folder");
    let save = |name: &str, text: &str| {
        let tokens = text.lines().filter_map(line).collect();
        std::fs::write(folder.join(format!("cs-{name}.dxbc")), container(tokens)).expect("a file");
    };
    if args[1] == "random" {
        let number = |i: usize| args.get(i).map_or(1, |n| n.parse::<u64>().expect("a number"));
        for seed in number(3)..number(3) + number(2) {
            let text = Writer::program(seed);
            std::fs::write(folder.join(format!("{seed}.asm")), &text).expect("a file");
            save(&format!("random{seed}"), &text);
        }
        return;
    }
    for path in &args[1..] {
        let path = Path::new(path);
        save(&path.file_stem().expect("a name").to_string_lossy(), &std::fs::read_to_string(path).expect("a program"));
    }
}
