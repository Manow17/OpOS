//! Intel's notation, as `iga64` writes it (without its columns, and with
//! distances where it makes up labels). It reads the text back too.

use crate::ops::{self, Shape};
use crate::{math, sync, Depend, Desc, File, Instr, Num, Opcode, Operand, Region, TokenUse, EACH_LANE, EARLY_OUT};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub fn show(instr: &Instr) -> String {
    let i = instr;
    let Some(op) = ops::of(i.op) else { return format!("({:?}: not on Xe-LP)", i.op) };
    let mut out = String::new();
    let predicate = i.predicate.map(|(flag, invert, how)| format!("{}{}{}", if invert { "~" } else { "" }, flag_name(flag), combine(how)));
    match (i.no_mask, predicate) {
        (true, Some(p)) => out += &format!("(W&{p}) "),
        (true, None) => out += "(W) ",
        (false, Some(p)) => out += &format!("({p}) "),
        (false, None) => {}
    }
    out += op.name;
    match op.shape {
        Shape::Math => out += &format!(".{}", function(i.function)),
        Shape::Sync => out += &format!(".{}", waits_for(i.function)),
        Shape::Send => out += &format!(".{}", i.message.map_or("null", |m| unit(m.unit))),
        _ => {}
    }
    if !matches!(op.shape, Shape::Bare | Shape::Sync) && i.op != Opcode::Jmpi {
        out += &format!(" ({}|M{})", i.lanes, i.first_lane);
    }
    if let Some((what, flag)) = i.condition {
        out += &format!(" ({}){}", condition(what, op.shape), flag_name(flag));
    }
    let special = op.shape == Shape::Math && i.function >= math::INVM;
    match op.shape {
        Shape::Bare => {}
        Shape::Sync => {
            out += &match i.src[0] {
                Some(Operand::Imm { bits, .. }) => {
                    let tokens: Vec<String> = (0..32).filter(|t| bits >> t & 1 == 1).map(|t| format!("${t}")).collect();
                    format!(" ({})", tokens.join(","))
                }
                _ => " null".into(),
            }
        }
        Shape::Send => {
            out += &format!(" {} {} {}", whole(Some(i.dst)), whole(i.src[0]), whole(i.src[1]));
            if let Some(m) = &i.message {
                out += &format!(" {} {}", descriptor(m.extended, 0), descriptor(m.descriptor, 8));
            }
        }
        Shape::Jump { both, .. } => {
            out += &jump(i);
            if both && i.src[0].is_none() {
                out += &format!(" {}", i.jump[1]);
            }
        }
        Shape::Call => out += &format!(" {}{}", place(i.dst), jump(i)),
        Shape::Return => out += &jump(i),
        _ => {
            out += if i.saturate { " (sat)" } else { " " };
            out += &destination(i.dst, special);
            for (n, src) in i.src.iter().flatten().enumerate() {
                out += &format!(" {}", source(i.op, op.shape, n, *src, special));
            }
            if op.shape == Shape::Indexed {
                out += " null<0;1,0>:ub"; // the assembler wants a second source; its bits are zero
            }
        }
    }
    let options = options(i);
    if !options.is_empty() {
        out += &format!(" {{{}}}", options.join(","));
    }
    out
}

fn options(i: &Instr) -> Vec<String> {
    let mut all = Vec::new();
    if ops::writes_accumulator(i.op) {
        all.push("AccWrEn".into());
    }
    if i.message.is_some_and(|m| m.end) {
        all.push("EOT".into());
    }
    if i.message.is_some_and(|m| m.alone) {
        all.push("Serialize".into());
    }
    let Depend { distance, token, .. } = i.depend;
    if distance > 0 {
        all.push(format!("@{distance}"));
    }
    if let Some((token, how)) = token {
        let how = match how {
            TokenUse::Set => "",
            TokenUse::WaitWrite => ".dst",
            TokenUse::WaitRead => ".src",
        };
        all.push(format!("${token}{how}"));
    }
    all
}

fn flag_name(flag: u8) -> String {
    format!("f{}.{}", flag / 2, flag % 2)
}

fn combine(how: u8) -> String {
    match how {
        EACH_LANE => String::new(),
        2 => ".anyv".into(),
        3 => ".allv".into(),
        _ => format!(".{}{}h", if how.is_multiple_of(2) { "any" } else { "all" }, 1u32 << (how / 2 - 1).min(31)),
    }
}

fn condition(what: u8, shape: Shape) -> &'static str {
    if shape == Shape::Math && what == EARLY_OUT {
        return "eo";
    }
    ["?", "eq", "ne", "gt", "ge", "lt", "le", "?", "ov", "un"].get(usize::from(what)).copied().unwrap_or("?")
}

fn function(f: u8) -> &'static str {
    ["?", "inv", "log", "exp", "sqt", "rsqt", "sin", "cos", "?", "?", "?", "idiv", "iqot", "irem", "invm", "rsqtm"].get(usize::from(f)).copied().unwrap_or("?")
}

fn waits_for(f: u8) -> &'static str {
    match f {
        sync::NOP => "nop",
        sync::ALLRD => "allrd",
        sync::ALLWR => "allwr",
        sync::BAR => "bar",
        sync::HOST => "host",
        _ => "?",
    }
}

/// The shared functions: who gets a message.
fn unit(u: u8) -> &'static str {
    ["null", "?", "smpl", "gtwy", "dc2", "rc", "urb", "ts", "vme", "dcro", "dc0", "pixi", "dc1", "cre"].get(usize::from(u)).copied().unwrap_or("?")
}

fn descriptor(d: Desc, digits: usize) -> String {
    match d {
        Desc::Imm(value) => format!("0x{value:0digits$X}"),
        Desc::Address(n) => format!("a0.{n}"),
    }
}

fn whole(o: Option<Operand>) -> String {
    match o {
        Some(Operand::Reg { file: File::Grf, reg, .. }) => format!("r{reg}"),
        _ => "null".into(),
    }
}

fn jump(i: &Instr) -> String {
    match i.src[0] {
        Some(src) => format!(" {}", place(src)),
        None => format!(" {}", i.jump[0]),
    }
}

fn name(num: Num) -> &'static str {
    match num {
        Num::Ub => "ub",
        Num::B => "b",
        Num::Uw => "uw",
        Num::W => "w",
        Num::Ud => "ud",
        Num::D => "d",
        Num::Uq => "uq",
        Num::Q => "q",
        Num::Hf => "hf",
        Num::F => "f",
        Num::Df => "df",
    }
}

fn place(o: Operand) -> String {
    let Operand::Reg { file, reg, sub, .. } = o else { return String::new() };
    match file {
        File::Null => "null".into(),
        File::Ip => "ip".into(),
        File::Grf => format!("r{reg}.{sub}"),
        File::Address => format!("a{reg}.{sub}"),
        File::Accumulator => format!("acc{reg}.{sub}"),
        File::Flag => format!("f{reg}.{sub}"),
    }
}

/// A register of a math macro, with its special accumulator.
fn special_place(o: Operand) -> String {
    match o {
        Operand::Reg { reg, sub, .. } if sub < 8 => format!("r{reg}.mme{sub}"),
        Operand::Reg { reg, .. } => format!("r{reg}.nomme"),
        Operand::Imm { .. } => String::new(),
    }
}

fn destination(o: Operand, special: bool) -> String {
    let Operand::Reg { num, region, .. } = o else { return immediate(o) };
    if special { format!("{}:{}", special_place(o), name(num)) } else { format!("{}<{}>:{}", place(o), region.h, name(num)) }
}

fn source(op: Opcode, shape: Shape, n: usize, o: Operand, special: bool) -> String {
    let Operand::Reg { sub, num, region: Region { v, w, h }, negate, abs, .. } = o else { return immediate(o) };
    if shape == Shape::Indexed {
        return format!("r[a0.{sub}]<1,0>:{}", name(num));
    }
    let sign = if !negate { "" } else if ops::logic(op) { "~" } else { "-" };
    let region = match (shape, n) {
        (Shape::Three, 2) => format!("{h}"),
        (Shape::Three, _) => format!("{v};{h}"),
        _ => format!("{v};{w},{h}"),
    };
    format!("{sign}{}{}<{region}>:{}", if abs { "(abs)" } else { "" }, if special { special_place(o) } else { place(o) }, name(num))
}

fn immediate(o: Operand) -> String {
    let Operand::Imm { num, bits } = o else { return String::new() };
    let value = match num {
        Num::B => format!("{}", bits as i8),
        Num::W => format!("{}", bits as i16),
        Num::D => format!("{}", bits as i32),
        Num::Q => format!("{}", bits as i64),
        Num::F => float(f32::from_bits(bits as u32), 23, bits),
        Num::Hf => float(widen(bits as u16), 10, bits),
        _ => format!("0x{bits:X}"),
    };
    format!("{value}:{}", name(num))
}

/// A half float's value; NaNs keep their bits' places from the top.
fn widen(half: u16) -> f32 {
    let (sign, exponent, fraction) = (u32::from(half >> 15), u32::from(half >> 10 & 31), u32::from(half & 1023));
    let size = match exponent {
        0 => fraction as f32 / 16_777_216.0,
        31 => f32::from_bits(0x7f80_0000 | fraction << 13),
        _ => f32::from_bits((exponent + 112) << 23 | fraction << 13),
    };
    f32::from_bits(size.to_bits() | sign << 31)
}

/// Six digits where they are the whole value, else seven, else its bits.
/// `fraction`: how many bits the type's has.
fn float(value: f32, fraction: u32, bits: u64) -> String {
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_nan() {
        let rest = bits & ((1 << (fraction - 1)) - 1);
        let quiet = bits >> (fraction - 1) & 1 == 1;
        return format!("{sign}{}(0x{rest:X})", if quiet { "qnan" } else { "snan" });
    }
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    let whole = |digits: &String| digits.parse::<f32>().is_ok_and(|v| v.to_bits() == value.to_bits());
    let (digits, exponent) = scientific(value, 6);
    [six(value), power(&digits, exponent)].into_iter().find(whole).unwrap_or_else(|| format!("0x{bits:X}"))
}

/// The digits, so many after the point, and the power of ten.
fn scientific(value: f32, after: usize) -> (String, i32) {
    let text = format!("{value:.after$e}");
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    (digits.into(), exponent.parse().unwrap_or(0))
}

fn power(digits: &str, exponent: i32) -> String {
    format!("{digits}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

/// As C's `%g`, with a `.0` where nothing else says float.
fn six(value: f32) -> String {
    let (digits, exponent) = scientific(value, 5);
    let trim = |s: &str| -> String { if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s.into() } };
    if value != 0.0 && !(-4..6).contains(&exponent) {
        return power(&trim(&digits), exponent);
    }
    let plain = trim(&format!("{value:.*}", (5 - exponent).max(0) as usize));
    if plain.contains('.') { plain } else { plain + ".0" }
}
