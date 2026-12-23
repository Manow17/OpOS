//! The test scenes in OpOS: `gpuscenes.exe` on the software adapter, a third
//! of them (`OPOS_GPU_SCENES=all`: every one), against the references in
//! `gpu/scenes/warp`; the graphics layer's own tests; a few scenes on a
//! machine without AVX2 and FMA (`Machine::cpu`). Piece 11's.

use super::{Part, Run};
use crate::qemu::{Machine, Session};
use std::time::Duration;

/// How many machines run at once.
const MACHINES: usize = 2;

struct Start {
    name: &'static str,
    cpu: &'static str,
    /// `gpuscenes.exe`'s arguments, one run after another.
    runs: Vec<String>,
}

/// Called by the step `gpu`.
pub fn run(run: &Run) -> Result<Part, String> {
    let every = if std::env::var("OPOS_GPU_SCENES").is_ok_and(|v| v == "all") { 1 } else { 3 };
    let starts = [
        Start { name: "gpu-scenes", cpu: "max", runs: vec!["layer".into(), format!("scenes 0 {every}")] },
        Start { name: "gpu-scenes-plain", cpu: "max,avx2=off,fma=off", runs: vec!["plain".into()] },
    ];
    let mut part = Part::default();
    let mut failed = Vec::new();
    for done in crate::par::map(&starts, MACHINES, |s| start(run, s)) {
        match done {
            Ok(lines) => {
                for l in &lines {
                    if let Some((_, metric)) = l.split_once("OPOS-METRIC ") {
                        part.report.push_str(&format!("  {metric}\n"));
                    }
                }
                part.lines.extend(lines);
            }
            Err(e) => failed.push(e),
        }
    }
    if !failed.is_empty() {
        return Err(failed.join("\n"));
    }
    let refused = part.lines.iter().filter(|l| l.contains("OPOS-UNSUPPORTED ")).count();
    let what = if refused == 0 { String::new() } else { format!(", {refused} of 3 parts still wait") };
    part.report.insert_str(0, &format!("GPU scenes in OpOS (one in {every}){what}\n"));
    Ok(part)
}

/// One machine; its serial lines, left in `<name>-serial.log`.
fn start(run: &Run, start: &Start) -> Result<Vec<String>, String> {
    let cmd = run.q.command(&Machine { iso: Some(run.iso.into()), cpu: start.cpu, vars: run.dir.join(format!("{}-vars.fd", start.name)), ..Machine::default() })?;
    let mut s = Session::start(cmd, None, false)?;
    let done = drive(&mut s, &start.runs);
    s.kill();
    let (lines, stderr) = s.finish();
    let log = run.dir.join(format!("{}-serial.log", start.name));
    crate::write(&log, lines.join("\n").as_bytes())?;
    done.map_err(|e| {
        let said: Vec<&str> = lines.iter().filter_map(|l| Some(&l[l.find("gpuscenes: ")?..])).filter(|l| l.contains("differ") || l.contains("Err") || l.contains("panic")).take(8).collect();
        format!("{}: {e} (log: {}) {}\n{}", start.name, log.display(), stderr.trim(), said.join("\n"))
    })?;
    Ok(lines)
}

fn drive(s: &mut Session, runs: &[String]) -> Result<(), String> {
    let secs = Duration::from_secs;
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(120)).ok_or("the shell did not start")?;
    for args in runs {
        s.send_serial(&format!("run gpuscenes.exe {args}\n"))?;
        let ended = s.wait_for(|l| l.contains("OPOS-RUN gpuscenes.exe") || l.contains("cannot start") || l.contains("KERNEL PANIC"), secs(300));
        match ended {
            Some(l) if l.contains("exit=0x00000000") => {}
            Some(l) => return Err(format!("gpuscenes {args}: {}", l.trim())),
            None => return Err(format!("gpuscenes {args} did not end")),
        }
    }
    Ok(())
}
