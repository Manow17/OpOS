//! `opos-fuzz`: OpOS's fuzzing campaign over every parser of packets and
//! messages (Phase 6 piece 13). Its generators know each protocol's
//! structure; its mutations work on bytes and on lists of packets; the
//! inputs that reach something new are kept and mutated further. A panic,
//! an input that runs longer than 5 s, or memory beyond a target's limit
//! fails the run, and the input is saved in `build/fuzz`.
//!
//! ```text
//! opos-fuzz [--secs N | --inputs N] [--seed S] [--only a,b] [--replay target file]
//! ```
//!
//! `cargo xtask test` runs a short campaign (a fixed seed, a few seconds a
//! target); `cargo xtask fuzz` a long one.

mod blocks;
mod dxbc;
mod dxblob;
mod dxil;
mod edid;
mod engine;
mod hda;
mod heap;
mod hid;
mod hlsl;
mod msg;
mod net;
mod rng;
mod rootsig;
mod shader;
mod sm3;
mod wav;
mod wire;
mod xbox;
mod xebatch;
mod xeisa;

use engine::Target;
use std::process::ExitCode;
use std::time::Duration;

#[global_allocator]
static ALLOC: heap::Counting = heap::Counting;

fn targets() -> Vec<Box<dyn Target>> {
    let mut v: Vec<Box<dyn Target>> = net::ALL.iter().map(|&p| Box::new(net::StackTarget::new(p)) as Box<dyn Target>).collect();
    v.push(Box::new(msg::Dns));
    v.push(Box::new(msg::Http));
    v.push(Box::new(msg::Zip));
    v.push(Box::new(msg::Inflate));
    for more in [wav::targets, hid::targets, xbox::targets, hda::targets, edid::targets, shader::targets, blocks::targets, xeisa::targets, xebatch::targets, dxbc::targets, dxblob::targets, dxil::targets, sm3::targets, hlsl::targets, rootsig::targets] {
        v.extend(more());
    }
    v
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut secs = 10u64;
    let mut inputs = None;
    let mut seed = 0x0905_6013u64;
    let mut only: Option<Vec<String>> = None;
    let mut i = 0;
    let value = |i: usize| args.get(i + 1).cloned().unwrap_or_default();
    while i < args.len() {
        match args[i].as_str() {
            "--secs" => secs = value(i).parse().unwrap_or(secs),
            "--inputs" => inputs = value(i).parse().ok(),
            "--seed" => seed = u64::from_str_radix(value(i).trim_start_matches("0x"), 16).unwrap_or(seed),
            "--only" => only = Some(value(i).split(',').map(String::from).collect()),
            "--replay" => {
                let (name, file) = (value(i), args.get(i + 2).cloned().unwrap_or_default());
                let Some(mut t) = targets().into_iter().find(|t| t.name() == name) else {
                    eprintln!("no target {name}");
                    return ExitCode::FAILURE;
                };
                let input = std::fs::read(&file).unwrap_or_default();
                println!("{name}: features {:x?}", engine::replay(t.as_mut(), &input));
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::FAILURE;
            }
        }
        i += 2;
    }
    let mut failed = false;
    for mut t in targets() {
        if only.as_ref().is_some_and(|o| !o.iter().any(|n| n == t.name())) {
            continue;
        }
        let rep = engine::campaign(t.as_mut(), seed, Duration::from_secs(secs), inputs);
        println!(
            "{:<9} {:>9} inputs, {:>5} features, corpus {:>4}, memory {:>7} KiB at most, slowest input {:>6.2} ms{}",
            t.name(),
            rep.inputs,
            rep.features,
            rep.corpus,
            rep.memory / 1024,
            rep.slowest.as_secs_f64() * 1000.0,
            rep.failure.as_ref().map_or(String::new(), |f| format!("\n  FUZZ FAILURE: {f}"))
        );
        failed |= rep.failure.is_some();
    }
    println!("seed {seed:x}");
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
