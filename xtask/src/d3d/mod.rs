//! Direct3D (Phase 9): the programs of `win/tests/d3d`, three times.
//!
//! `cargo xtask d3d` runs each on Windows with Microsoft's DLLs (WARP, the
//! reference device for 9: `helpers/judge.h` sees to that), on Windows with
//! ours beside it, and in OpOS; lines and pictures have to agree. The step
//! `d3d` of a full test is the third run alone, of a share of them. What was
//! built, and what Microsoft's DLLs said, is kept in `build/d3d`.
//!
//! * `programs.rs`: finding, building, running on Windows;
//! * `opos.rs`: running in OpOS;
//! * `compare.rs`: what a run left, and how two compare;
//! * `check.rs`: `cargo xtask d3d-check`, the tables of `win/d3d/abi` against
//!   the Windows SDK.
//!
//! The joined checks the programs name stand in `gpu/waits.rs`.

pub mod check;
mod compare;
mod opos;
mod programs;

use crate::gpu::{Run, waits};
use compare::{Answer, Verdict};
use programs::Program;
use std::path::PathBuf;
use std::process::Command;

/// The DLLs whose names programs know. They lead into `opd3d.dll`.
const NAMES: &[&str] = &["dxgi", "d3d9", "d3d10", "d3d10_1", "d3d10core", "d3d11", "d3d12", "d3dcompiler_47"];
/// One in so many programs is run by the step `d3d`, but for the first ones
/// and the joined checks (`OPOS_D3D=all`: every one).
const SHARE: usize = 3;
/// The program that also runs in OpOS with our DLLs in its own folder.
const BESIDE: &str = "first-eleven";

const HELP: &str = "cargo xtask d3d [windows] [PROGRAM...]
  windows   not in OpOS: the two runs on Windows take seconds
  PROGRAM   the programs of win/tests/d3d whose names start so (first-nine)";

fn folder() -> PathBuf {
    crate::out_dir().join("d3d")
}

pub fn command(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a.starts_with('-')) {
        return Err(HELP.into());
    }
    let windows = args.first().is_some_and(|a| a == "windows");
    let programs = programs::all(&args[usize::from(windows)..])?;
    let mut failed = Vec::new();
    crate::step("Building opd3d.dll for Windows, and the DLLs that lead into it");
    let dlls = dlls_for_windows()?;
    crate::step(&format!("Direct3D's programs on Windows, with Microsoft's DLLs and with ours: {}", programs.len()));
    let theirs = programs::prepare(&programs)?;
    let pairs: Vec<(&Program, &Answer)> = programs.iter().zip(&theirs).filter(|(p, _)| !p.windows_only).collect();
    let ours = programs::collect(crate::par::map(&pairs, programs::LANES, |(p, _)| p.run_on_windows("ours", &dlls)))?;
    let (report, wrong, _) = judge("on Windows", &pairs, &ours, compare::BESIDE)?;
    print!("{report}");
    failed.extend(wrong);
    if !windows {
        let q = crate::qemu::locate()?;
        let iso = crate::make_iso()?;
        let dir = crate::out_dir();
        let _lock = crate::par::test_lock()?;
        let (report, wrong, _) = in_opos(&Run { q: &q, iso: &iso, dir: &dir }, &pairs)?;
        print!("{report}");
        failed.extend(wrong);
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("\n")) }
}

/// The step `d3d`: a share of the programs in OpOS.
pub fn step(run: &Run) -> Result<String, String> {
    crate::step("Direct3D's programs in OpOS, compared with Microsoft's on Windows");
    if crate::ctests::msvc_command("cl.exe")?.is_none() {
        return Ok("Direct3D's programs: skipped (they need Microsoft's C++ Build Tools)\n".into());
    }
    let every = std::env::var("OPOS_D3D").is_ok_and(|v| v == "all");
    let programs: Vec<Program> = programs::all(&[])?.into_iter().enumerate().filter(|(n, p)| every || p.check.is_some() || p.name.starts_with("first-") || n % SHARE == 0).map(|(_, p)| p).collect();
    let theirs = programs::prepare(&programs)?;
    let pairs: Vec<(&Program, &Answer)> = programs.iter().zip(&theirs).filter(|(p, _)| !p.windows_only).collect();
    let (report, wrong, lines) = in_opos(run, &pairs)?;
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    waits::verdict("d3d", &lines)?;
    Ok(report)
}

type Judged = (String, Vec<String>, Vec<String>);

fn in_opos(run: &Run, pairs: &[(&Program, &Answer)]) -> Result<Judged, String> {
    let programs: Vec<&Program> = pairs.iter().map(|(p, _)| *p).collect();
    let dlls = dlls_of_opos();
    let beside = pairs.iter().find(|(p, _)| p.name == BESIDE);
    let (ours, own) = opos::run(run, &programs, beside.map(|(p, _)| (*p, dlls.as_slice())))?;
    let (mut report, mut wrong, lines) = judge("in OpOS", pairs, &ours, compare::SYSTEMS)?;
    if let (Some(pair), Some(own)) = (beside, own) {
        let (more, bad, _) = judge("in OpOS with our DLLs beside it", &[*pair], &[own], compare::BESIDE)?;
        report.push_str(&more);
        wrong.extend(bad);
    }
    Ok((report, wrong, lines))
}

/// Holds `ours` against Microsoft's: the report, what is wrong, and the lines
/// that answer joined checks. A wrong picture is left as a PNG beside the
/// right one.
fn judge(place: &str, pairs: &[(&Program, &Answer)], ours: &[Answer], whose: &str) -> Result<Judged, String> {
    let (mut same, mut waiting, mut wrong, mut lines) = (0, String::new(), Vec::new(), Vec::new());
    for ((p, theirs), ours) in pairs.iter().zip(ours) {
        let missing = p.waits.iter().copied().filter(|n| !waits::MERGED.contains(n)).collect();
        let verdict = theirs.against(ours, whose, missing);
        match &verdict {
            Ok(Verdict::Same) => same += 1,
            Ok(Verdict::Waits(pieces)) => waiting.push_str(&format!("  {} waits for {}\n", p.name, pieces.iter().map(u8::to_string).collect::<Vec<_>>().join(", "))),
            Err(e) => {
                for (answer, who) in [(*theirs, "microsoft"), (ours, "ours")] {
                    for (name, picture) in &answer.pictures {
                        crate::write(&p.folder().join(format!("{name}-{who}.png")), &picture.png())?;
                    }
                }
                wrong.push(format!("{} {place}: {}\n  (pictures: {})", p.name, e.trim(), p.folder().display()));
            }
        }
        if let (Some(check), Ok(v)) = (&p.check, &verdict) {
            lines.push(compare::answered(check, v));
        }
    }
    let count = pairs.len() - same - wrong.len();
    let report = format!("Direct3D's programs {place}: {same} as with Microsoft's DLLs, {count} refused that wait, {} wrong\n{waiting}", wrong.len());
    Ok((report, wrong, lines))
}

/// Ours for a program on Windows: `opd3d.dll` built for it, over plain memory,
/// and the ones that lead into it.
fn dlls_for_windows() -> Result<Vec<PathBuf>, String> {
    output(crate::cargo().args(["build", "--quiet", "--release", "--package", "opos-opd3d", "--features", "host"]))?;
    let mut thin = crate::cargo();
    thin.args(["build", "--quiet", "--release", "--target", crate::USER_TARGET, "--package", "opos-winrunner"]).env("RUSTFLAGS", crate::USER_RUSTFLAGS);
    for name in NAMES {
        thin.args(["--package", &format!("opos-{name}")]);
    }
    output(&mut thin)?;
    let mut dlls = dlls_of_opos();
    dlls[0] = crate::root().join("target/release/opd3d.dll");
    Ok(dlls)
}

/// Ours as the ISO has them, `opd3d.dll` first.
fn dlls_of_opos() -> Vec<PathBuf> {
    let built = crate::root().join("target").join(crate::USER_TARGET).join("release");
    ["opd3d"].iter().chain(NAMES).map(|n| built.join(format!("{n}.dll"))).collect()
}

/// What a tool prints; all of it is the error when it fails.
fn output(cmd: &mut Command) -> Result<String, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let o = cmd.output().map_err(|e| format!("starting {name}: {e}"))?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    if o.status.success() { Ok(out) } else { Err(format!("{name}:\n{out}{}", String::from_utf8_lossy(&o.stderr))) }
}
