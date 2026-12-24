//! The ISO as a USB stick (`Machine`'s `stick`): QEMU starts from it,
//! installs from it, and runs the desktop from the stick and from the disk.

use crate::qemu::{self, Bus, Disk, Machine, Qemu, Qmp, Session};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The disk it installs to, left as a power cut while writing leaves it: the
/// probe's test starts with it.
pub const DISK: &str = "stick-disk.img";
const DISK_MB: u64 = 256;
/// Larger than the ISO, as a stick is.
const STICK_MB: usize = 128;

/// Called by the step `install`; its lines of the report.
pub fn run(q: &Qemu, iso: &Path, dir: &Path) -> Result<String, String> {
    crate::step("The ISO as a USB stick: start from it, install from it, the desktop from both");
    let mut image = crate::read(iso)?;
    image.resize(image.len().max(STICK_MB << 20), 0);
    let stick = dir.join("stick.img");
    crate::write(&stick, &image)?;
    let disk = dir.join(DISK);
    fs::File::create(&disk).and_then(|f| f.set_len(DISK_MB << 20)).map_err(|e| format!("creating {}: {e}", disk.display()))?;

    // The stick alone decides: the disk is empty, the variables are new.
    start(q, dir, "stick-install", Some(&stick), &disk, |s, _| {
        s.wait_for(|l| l.contains("mass storage"), secs(60)).ok_or("OpOS did not find the stick it started from")?;
        s.send_serial("disks\n")?;
        let size = format!(", {DISK_MB} MiB");
        let line = s.wait_for(|l| l.trim().starts_with("disk") && l.trim_end().ends_with(&size), secs(15)).ok_or("`disks` does not list the empty disk")?;
        let name = line.trim().split(':').next().unwrap_or("").to_string();
        s.send_serial(&format!("install {name} yes\n"))?;
        let end = s.wait_for(|l| l.contains("OPOS-INSTALLED") || l.contains("install failed"), secs(180)).ok_or("installing did not finish")?;
        if !end.contains("OPOS-INSTALLED") {
            return Err(format!("installing failed: {}", end.trim()));
        }
        s.send_serial("sync\n")?;
        s.send_serial("reboot\n")?;
        s.wait_exit(secs(30)).ok_or("`reboot` after installing did not reset the machine")?;
        Ok(())
    })?;
    if crate::read(&stick)? != image {
        return Err("starting and installing from the stick changed it".into());
    }
    start(q, dir, "stick-desktop", Some(&stick), &disk, |s, qmp| desktop(s, qmp, &dir.join("stick-desktop.png")))?;
    start(q, dir, "stick-disk", None, &disk, |s, qmp| desktop(s, qmp, &dir.join("stick-disk-desktop.png")))?;
    // Now the power cut.
    start(q, dir, "stick-cut", None, &disk, |s, qmp| {
        s.send_serial("stress C: 200\n")?;
        s.wait_for(|l| l.contains("OPOS-SYNCED 9"), secs(60)).ok_or("`stress` wrote nothing")?;
        // The probe's test wants none: here QEMU has to count some. (It
        // counts no flushes of an NVMe disk.)
        let stats = qmp.execute("query-blockstats", "{}")?;
        match crate::hwprobe::written(&stats, "\"device\": \"disk0\"") {
            Some((1.., _)) => Ok(()),
            other => Err(format!("QEMU counted {other:?} of a disk that was written")),
        }
    })?;

    let report = "stick: OpOS started from the ISO as a USB stick, installed from it, and the desktop ran from the stick and from the disk; the stick is unchanged\n";
    print!("    {report}");
    Ok(report.into())
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// One start up to the shell and `then`; the machine is switched off after
/// it. The log is `<name>-serial.log`.
fn start(q: &Qemu, dir: &Path, name: &str, stick: Option<&PathBuf>, disk: &Path, then: impl FnOnce(&mut Session, &mut Qmp) -> Result<(), String>) -> Result<(), String> {
    let port = qemu::free_port()?;
    let cmd = q.command(&Machine {
        stick: stick.cloned(),
        disks: vec![Disk { path: disk.into(), bus: Bus::Nvme }],
        qmp_port: Some(port),
        vars: dir.join("stick-vars.fd"),
        ..Default::default()
    })?;
    let mut s = Session::start(cmd, None, false)?;
    let outcome = (|| {
        let mut qmp = Qmp::connect(port)?;
        s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).ok_or("the shell did not start")?;
        then(&mut s, &mut qmp)
    })();
    let (lines, stderr) = s.finish();
    let log = dir.join(format!("{name}-serial.log"));
    crate::write(&log, lines.join("\n").as_bytes())?;
    outcome.map_err(|e| format!("{name}: {e} (log: {})\n{}", log.display(), stderr.trim()))
}

/// Starts the desktop and waits until its picture stands still.
fn desktop(s: &mut Session, qmp: &mut Qmp, picture: &Path) -> Result<(), String> {
    s.send_serial("run opcomp desktop\n")?;
    // The wallpaper has many colours, the shell's console a handful.
    let colours = |p: &crate::png::Rgb| p.data.chunks_exact(3).collect::<HashSet<_>>().len();
    let end = Instant::now() + secs(90);
    let mut last = None;
    while Instant::now() < end {
        qmp.screendump(picture, "png")?;
        let now = crate::png::decode(&crate::read(picture)?)?;
        if colours(&now) > 200 && last.as_ref() == Some(&now) {
            return Ok(());
        }
        last = Some(now);
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("the desktop did not appear (last picture: {})", picture.display()))
}
