//! The controllers' step: OpOS with game controllers the harness plays
//! ([`crate::usbpeer`]) or a program does (INJECT, `kernel/src/pads.rs`),
//! on machines of its own.
//!
//! It is made as the sound step is ([`crate::sound`], which explains the
//! scenarios), without a sound card: each piece of Phase 7 with controllers
//! has a file here ([`PADS`]) and adds nothing elsewhere.
//!
//! `cargo xtask pads` runs the step; `OPOS_PADS_ONLY=xinput,dinput/rumble`
//! narrows it to files or single scenarios, `OPOS_PADS_MACHINES=N` sets how
//! many machines run at once. Each scenario leaves `<file>-<name>.log` in
//! `build/pads`.

mod dinput;
mod joystick;
mod usb;
mod xbox;
mod xinput;

use crate::sound::{Card, Check, Do, Log, Opos, Recording, Scenario, Suite};

pub const PADS: Suite = Suite {
    name: "pads",
    what: "with game controllers",
    files: &[
        ("usb", 9, usb::scenarios),
        ("xbox", 10, xbox::scenarios),
        ("xinput", 11, xinput::scenarios),
        ("dinput", 12, dinput::scenarios),
        ("joystick", 15, joystick::scenarios),
    ],
};

/// A program of `input/tests` with controllers of the harness's; what is
/// wrong it prints, and ends with 1. No sound card: the recording its check
/// gets is empty.
fn program(name: &'static str, programs: &'static [&'static str], run: &'static [Do], check: Check) -> Scenario {
    Scenario { card: Card::None, pads: true, programs, ..Scenario::new(name, Opos::Shell(run), check) }
}

/// The check of a program whose last line is `<name>: done, <what it did>`:
/// it has checked everything itself.
fn done(_: &Recording, log: &Log) -> Result<Vec<String>, String> {
    log.after(": done, ").map(|said| vec![said.to_string()]).ok_or("the program did not finish".into())
}
