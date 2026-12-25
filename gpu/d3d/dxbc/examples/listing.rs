//! Compares our listing with fxc's, for shaders fxc compiled:
//!
//! ```text
//! fxc /T ps_5_0 /Fo a.dxbc /Fc a.txt a.hlsl
//! cargo run -p opos-dxbc --example listing a.dxbc a.txt [more pairs]
//! ```
//!
//! Literals are left out of it: which of them are integers fxc guesses. So are
//! the words of `printf`, which are data to us, and what fxc says about a
//! conversion to or from less precision.

use opos_dxbc::{decode, encode};
use opos_dxcontainer::Container;
use std::process::ExitCode;

/// `{def32 as min16f}` says no more than the other operands do.
fn without_conversions(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('{') {
        let end = rest[at..].find('}').map_or(rest.len(), |e| at + e + 1);
        let kept = rest[at..end].split(" as ").next().unwrap_or_default();
        out.push_str(&rest[..at]);
        match rest[at..end].contains(" as ") {
            true if kept == "{def32" => out.truncate(out.trim_end().len()),
            true => out.push_str(&format!("{kept}}}")),
            false => out.push_str(&rest[at..end]),
        }
        rest = &rest[end..];
    }
    out + rest
}

/// A line without literals, repeated blanks and what stands around.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let line = without_conversions(line);
    let mut rest = line.trim();
    while let Some(at) = rest.find("l(").into_iter().chain(rest.find("d(")).min() {
        let starts = at == 0 || rest[..at].ends_with([' ', '-', '|', '(', '[']);
        let end = if starts { rest[at..].find(')').map(|e| at + e + 1) } else { None };
        let end = end.unwrap_or(at + 2);
        out.push_str(if starts { rest[..at].trim_end_matches(' ') } else { &rest[..end] });
        out.push_str(if starts { " l()" } else { "" });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ").replace("CB", "cb").replace("] {", "]{")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut lines, mut wrong) = (0, 0);
    for pair in args.chunks_exact(2) {
        let bytes = std::fs::read(&pair[0]).expect("a container");
        let tokens = Container::read(&bytes).expect("a sound container").tokens().expect("bytecode");
        let code = match decode(tokens) {
            Ok(c) => c,
            Err(e) => {
                println!("{}: {e:?}", pair[0]);
                wrong += 1;
                continue;
            }
        };
        if encode(&code) != tokens {
            let at = encode(&code).iter().zip(tokens).position(|(a, b)| a != b);
            println!("{}: other words come back, from {:?} on", pair[0], at.map(|a| a / 4));
            wrong += 1;
        }
        let show = code.show();
        let ours: Vec<String> = show.lines().filter(|l| !l.starts_with("dcl_immediateC") && !l.starts_with("data ")).map(plain).collect();
        let text = std::fs::read_to_string(&pair[1]).expect("a listing");
        let theirs: Vec<String> = text.lines().skip_while(|l| l.starts_with("//") || l.trim().is_empty()).filter(|l| !l.starts_with("//") && !l.starts_with("dcl_immediateC") && !l.trim_start().starts_with(['{', '"']) && !l.contains("printf \"") && !l.contains("errorf \"") && !l.trim().is_empty()).map(plain).collect();
        lines += ours.len();
        if ours.len() != theirs.len() {
            println!("{}: {} lines, fxc has {}", pair[0], ours.len(), theirs.len());
        }
        for (a, b) in ours.iter().zip(&theirs).filter(|(a, b)| a != b).take(8) {
            println!("{}:\n  ours   {a}\n  theirs {b}", pair[0]);
            wrong += 1;
        }
    }
    println!("{lines} lines, {wrong} wrong");
    if wrong == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
