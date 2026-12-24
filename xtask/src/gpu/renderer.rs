//! The compositor's GPU renderer on the software adapter, against the
//! reference pictures. Piece 13's.
//!
//! * Every picture of the desktop's step is within 2 in 255 of its
//!   reference.
//! * The device is lost in the middle of the animation: the pictures after
//!   it are right too, and the CPU has drawn them.
//! * The command line's option, and without it the registry's value, choose
//!   the renderer.

use super::waits::checked;
use super::{Part, Run};
use crate::gui::{self, How};
use crate::qemu::{Display, Machine, Session};
use std::time::Duration;

/// How many machines run at once.
const MACHINES: usize = 3;
/// How far a channel may be from the CPU renderer's.
const NEAR: u8 = 2;
const CPUS: u32 = 4;
const MEMORY_MB: u32 = 1024;

const DRAWS: &str = "opcomp: the GPU renderer draws, on ";
const LOST: &str = "opcomp: the gpu renderer is lost";

type Check = (&'static str, fn(&Run) -> Result<String, String>);
const CHECKS: &[Check] = &[
    ("13-pictures-on-the-software-adapter", pictures),
    ("13-device-lost-in-an-animation", lost),
    ("13-renderer-chosen", chosen),
];

/// Called by the step `gpu`.
pub fn run(run: &Run) -> Result<Part, String> {
    let (mut part, mut failed) = (Part::default(), Vec::new());
    for ((name, _), done) in CHECKS.iter().zip(crate::par::map(CHECKS, MACHINES, |(_, check)| check(run))) {
        match done {
            Ok(report) => {
                part.report.push_str(&report);
                part.lines.push(checked(name));
            }
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    if failed.is_empty() { Ok(part) } else { Err(failed.join("\n")) }
}

/// The desktop's step, drawn as `how` says; its serial lines, and how far each
/// picture is from its reference.
fn desktop(run: &Run, display: Display, how: &How) -> Result<(Vec<String>, String), String> {
    let report = gui::run(run.q, run.iso, run.dir, &crate::golden_dir(), MEMORY_MB, CPUS, display, how)?;
    let log = gui::log(run.dir, display, how);
    let lines: Vec<String> = String::from_utf8_lossy(&crate::read(&log)?).lines().map(String::from).collect();
    let far = report.lines().filter(|l| l.contains(" in 255 at most")).map(|l| format!("{l}\n")).collect();
    if lines.iter().any(|l| l.contains(DRAWS)) { Ok((lines, far)) } else { Err(format!("the GPU renderer did not draw (log: {})", log.display())) }
}

fn pictures(run: &Run) -> Result<String, String> {
    let (lines, far) = desktop(run, Display::Vga, &How { name: "-gpu", option: "--renderer=gpu", near: NEAR, alone: false })?;
    if let Some(l) = lines.iter().find(|l| l.contains(LOST)) {
        return Err(format!("the CPU took over: {l}"));
    }
    Ok(format!("The GPU renderer: {} pictures within {NEAR} in 255 of the references\n{far}", far.lines().count()))
}

fn lost(run: &Run) -> Result<String, String> {
    // The animation is frames 14 to 133.
    let (lines, far) = desktop(run, Display::VirtioGpu, &How { name: "-gpu-lost", option: "--renderer=gpu:70", near: NEAR, alone: true })?;
    let at = |what: &str| lines.iter().position(|l| l.contains(what)).ok_or(format!("no line says {what:?}"));
    if !(at("OPOS-GUI-SHOT damage-full")?..at("OPOS-GUI-SHOT animation")?).contains(&at(LOST)?) {
        return Err("the device was not lost in the animation".into());
    }
    Ok(format!("The GPU renderer: its device lost in an animation, right pictures after it\n{far}"))
}

/// The option, the registry's value, and whether the GPU then draws (three
/// frames, as ten seconds of them take minutes on the software adapter).
const CHOICES: [(&str, Option<&str>, bool); 5] =
    [("", None, false), ("--renderer=gpu:3", None, true), ("", Some("gpu:3"), true), ("--renderer=cpu", Some("gpu"), false), ("--renderer=gpu:3", Some("cpu"), true)];

fn chosen(run: &Run) -> Result<String, String> {
    let cmd = run.q.command(&Machine { iso: Some(run.iso.into()), cpus: CPUS, vars: run.dir.join("gpu-chosen-vars.fd"), ..Machine::default() })?;
    let mut s = Session::start(cmd, None, false)?;
    let done = choose(&mut s);
    s.kill();
    let (lines, stderr) = s.finish();
    let log = run.dir.join("gpu-chosen-serial.log");
    crate::write(&log, lines.join("\n").as_bytes())?;
    done.map_err(|e| format!("{e} (log: {}) {}", log.display(), stderr.trim()))?;
    Ok(format!("The GPU renderer: chosen by the option and the registry, {} ways\n", CHOICES.len()))
}

fn choose(s: &mut Session) -> Result<(), String> {
    let secs = Duration::from_secs;
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(120)).ok_or("the shell did not start")?;
    for (option, value, gpu) in CHOICES {
        if let Some(value) = value {
            s.send_serial(&format!("reg set HKLM\\SOFTWARE\\OpOS\\Gpu Renderer {value}\n"))?;
            s.wait_for(|l| l.contains("OPOS-REG set Renderer"), secs(20)).ok_or("the registry did not take the value")?;
        }
        let from = s.lines.len();
        s.send_serial(&format!("run opcomp {option}\n"))?;
        let end = s.wait_for(|l| l.contains("OPOS-RUN opcomp.exe"), secs(120)).ok_or("opcomp did not end")?;
        let drew = s.lines[from..].iter().any(|l| l.contains(DRAWS));
        if drew != gpu || !end.contains("exit=0x00000000") {
            return Err(format!("option {option:?}, registry {value:?}: the GPU drew: {drew}; {}", end.trim()));
        }
    }
    Ok(())
}
