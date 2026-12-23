//! The GPU's steps and commands (Phase 8).
//!
//! * the step `gpu-kernel` ([`kernel`]): the kernel's GPU tests on machines
//!   of their own;
//! * the step `gpu` ([`step`]): programs that draw, and the desktop. Each
//!   piece has a file here ([`PARTS`]) and adds nothing elsewhere;
//! * `cargo xtask gputest` runs both; `warp`, `xe-check` and `frames` are
//!   commands of their own ([`warp`], [`xecheck`], [`frames`]).
//!
//! Checks that need a piece not yet merged stand in [`waits`].

mod chains;
#[cfg(test)]
mod definitions;
pub mod frames;
pub mod kernel;
mod modes;
mod renderer;
mod scenes;
mod vnc;
pub mod waits;
pub mod warp;
pub mod xecheck;

use crate::qemu::Qemu;
use std::path::Path;

/// What a part of the step works with.
#[allow(dead_code)] // Until the first part starts a machine.
pub struct Run<'a> {
    pub q: &'a Qemu,
    pub iso: &'a Path,
    /// `build`, for logs and pictures.
    pub dir: &'a Path,
}

/// What a part leaves.
#[derive(Default)]
pub struct Part {
    /// Its lines of the report.
    pub report: String,
    /// The serial lines of its machines, for [`waits::verdict`]; a check the
    /// harness makes itself adds its `OPOS-CHECKED` line.
    pub lines: Vec<String>,
}

type PartFn = fn(&Run) -> Result<Part, String>;
const PARTS: &[(&str, PartFn)] = &[("scenes", scenes::run), ("chains", chains::run), ("renderer", renderer::run), ("modes", modes::run)];

/// The step `gpu`: every part runs, also after one failed.
pub fn step(run: &Run) -> Result<String, String> {
    crate::step("The GPU in programs and on the desktop: scenes, chains, the GPU renderer, the screen's size");
    let (mut report, mut lines, mut failed) = (String::new(), Vec::new(), Vec::new());
    for (name, part) in PARTS {
        match part(run) {
            Ok(p) => {
                report.push_str(&p.report);
                lines.extend(p.lines);
            }
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    if failed.is_empty() {
        waits::verdict("gpu", &lines)?;
        return Ok(report);
    }
    Err(failed.join("\n"))
}

/// The report's line for what piece `piece` has still to bring.
pub fn absent(what: &str, piece: u8) -> String {
    let line = format!("{what}: not there yet (piece {piece})\n");
    print!("    {line}");
    line
}
