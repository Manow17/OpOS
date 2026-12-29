//! Compares our listing with fxc's, letter by letter, for shaders fxc compiled:
//!
//! ```text
//! fxc /T ps_5_0 /Fo a.dxbc /Fc a.txt a.hlsl
//! cargo run -p opos-dxbc --example listing a.dxbc a.txt [more pairs]
//! ```

use opos_dxbc::{decode, encode};
use opos_dxcontainer::Container;
use std::process::ExitCode;

/// What is wrong with one, if anything; and how many lines it has.
fn compare(container: &str, listing: &str) -> Result<usize, String> {
    let bytes = std::fs::read(container).expect("a container");
    let tokens = Container::read(&bytes).expect("a sound container").tokens().expect("bytecode");
    let code = decode(tokens).map_err(|e| format!("{e:?}"))?;
    if let Some(at) = encode(&code).iter().zip(tokens).position(|(a, b)| a != b) {
        return Err(format!("other words come back, from {} on", at / 4));
    }
    let (ours, theirs) = (code.show(), std::fs::read_to_string(listing).expect("a listing"));
    // The remarks around the code are not of the bytecode.
    let theirs: Vec<&str> = theirs.lines().filter(|l| !l.trim_start().starts_with("//")).skip_while(|l| l.is_empty()).collect();
    let ours: Vec<&str> = ours.lines().collect();
    match (0..ours.len().max(theirs.len())).find(|&n| ours.get(n) != theirs.get(n)) {
        Some(n) => Err(format!("line {n}\n  ours   {:?}\n  theirs {:?}", ours.get(n), theirs.get(n))),
        None => Ok(ours.len()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut lines, mut wrong) = (0, 0);
    for pair in args.chunks_exact(2) {
        match compare(&pair[0], &pair[1]) {
            Ok(n) => lines += n,
            Err(e) => {
                println!("{}: {e}", pair[0]);
                wrong += 1;
            }
        }
    }
    println!("{lines} lines are the same, {wrong} shaders wrong");
    if wrong == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
