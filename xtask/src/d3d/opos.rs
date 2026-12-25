//! The programs in OpOS: on a disk of their own, run one after another.

use super::compare::Answer;
use super::programs::Program;
use crate::ctests;
use crate::gpu::Run;
use crate::qemu::{Bus, Disk, Machine, Session};
use std::path::PathBuf;
use std::time::Duration;

/// The folder of the program that has our DLLs beside it there.
const BESIDE: &str = "beside";

/// What `programs` do in OpOS, and what `beside` does with `dlls` in its own
/// folder.
pub fn run(run: &Run, programs: &[&Program], beside: Option<(&Program, &[PathBuf])>) -> Result<(Vec<Answer>, Option<Answer>), String> {
    let dir = super::folder();
    let mut files = vec![("runtests.exe".to_string(), crate::read(&crate::runner())?)];
    let mut list = String::new();
    for p in programs {
        files.push((p.exe(), crate::read(&p.folder().join(p.exe()))?));
        list.push_str(&format!("{}\n", p.exe()));
    }
    if let Some((p, dlls)) = beside {
        let exe = p.folder().join(p.exe());
        for file in dlls.iter().chain([&exe]) {
            files.push((format!("{BESIDE}\\{}", file.file_name().unwrap_or_default().to_string_lossy()), crate::read(file)?));
        }
        list.push_str(&format!("{BESIDE}\\{}\n", p.exe()));
    }
    files.push(("tests.txt".into(), list.into_bytes()));
    let image = dir.join("opos-nvme.img");
    ctests::make_disk(&image, &files)?;

    let disk = Disk { path: image.clone(), bus: Bus::Nvme };
    let cmd = run.q.command(&Machine { iso: Some(run.iso.into()), disks: vec![disk], scratch_disks: true, vars: dir.join("opos-vars.fd"), ..Machine::default() })?;
    let mut s = Session::start(cmd, None, false)?;
    let done = drive(&mut s);
    let (lines, stderr) = s.finish();
    let log = dir.join("opos-serial.log");
    crate::write(&log, lines.join("\n").as_bytes())?;
    done.map_err(|e| format!("{e} (log: {}) {}", log.display(), stderr.trim()))?;

    let left = ctests::read_tree(&image, "")?.into_iter().filter_map(|(n, d)| Some((n, d?))).collect();
    let answers = programs.iter().map(|p| Answer::from(&p.name, &left)).collect::<Result<_, _>>()?;
    let beside = beside.map(|(p, _)| Answer::from(&format!("{BESIDE}\\{}", p.name), &left)).transpose()?;
    Ok((answers, beside))
}

fn drive(s: &mut Session) -> Result<(), String> {
    let secs = Duration::from_secs;
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(120)).ok_or("the shell did not start")?;
    let letter = s.lines.iter().find(|l| l.contains("\"OPOS-CTEST\"")).and_then(|l| l.split_whitespace().next().map(String::from)).ok_or("the test disk was not mounted")?;
    s.send_serial(&format!("run {letter}\\ctests\\runtests.exe\n"))?;
    match s.wait_for(|l| l.contains("OPOS-RUN runtests.exe") || l.contains("cannot start") || l.contains("KERNEL PANIC"), secs(1200)) {
        Some(l) if l.contains("exit=0x00000000") => {}
        Some(l) => return Err(format!("the runner in OpOS: {}", l.trim())),
        None => return Err("the runner did not finish in OpOS".into()),
    }
    // A reboot leaves the disk whole.
    s.send_serial("reboot\n")?;
    s.wait_exit(secs(30));
    Ok(())
}
