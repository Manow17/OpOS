//! The controllers' step: OpOS with game controllers the harness plays
//! ([`crate::usbpeer`]) or a program does (INJECT, `kernel/src/pads.rs`),
//! on machines of its own.
//!
//! It is made as the sound step is ([`crate::sound`], which explains the
//! scenarios), without a sound card: each piece of Phase 7 with controllers
//! has a file here ([`PADS`]) and adds nothing elsewhere.
//!
//! `cargo xtask pads` runs the step; `OPOS_PADS_ONLY=xinput,usb/rumble`
//! narrows it to files or single scenarios, `OPOS_PADS_MACHINES=N` sets how
//! many machines run at once. Each scenario leaves `<file>-<name>.log` in
//! `build/pads`.

mod dinput;
mod joystick;
mod usb;
mod xbox;
mod xinput;

use crate::sound::{Card, Check, Opos, Scenario, Suite};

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

/// A scenario without a sound card, of two minutes at most; the recording
/// its check gets is empty.
#[allow(dead_code)] // Until a piece has one.
fn scenario(name: &'static str, opos: Opos, check: Check) -> Scenario {
    Scenario { card: Card::None, ..Scenario::new(name, opos, check) }
}
