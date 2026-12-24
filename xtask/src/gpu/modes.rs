//! The screen's size changed under the desktop by a VNC client ([`super::vnc`])
//! and from Settings. Piece 23's.
//!
//! One machine whose screen is virtio-gpu, with `winsizes`
//! (`desktop/tests/programs/winsizes.c`) on a disk:
//!
//! 1. without the desktop, `winsizes check`: where windows go and what they
//!    are told; it leaves 1024x768 in the registry;
//! 2. the desktop starts, and takes that size; Settings' Display page tries
//!    a size, goes back, goes back by itself, and keeps [`LAST`];
//! 3. with a maximized window, a snapped one, one wider than the small
//!    screens, one at the bottom right and the Calculator open, the VNC client changes the size [`CHANGES`]
//!    times, last to [`LAST`]. Then the desktop is ended, every window is
//!    painted anew, and the desktop starts again: what it draws must be,
//!    pixel for pixel, what was there. (The desktop with the changes found
//!    the windows open, too: the dock of a shell that started them itself
//!    knows which belong together.)

use super::vnc::Client;
use super::{Part, Run, waits};
use crate::png::{self, Rgb};
use crate::qemu::{self, Display, Machine, Qmp, Session};
use crate::ctests;
use std::path::Path;
use std::time::{Duration, Instant};

const CHECK: &str = "23-sized-fifty-times";
const CHANGES: usize = 50;
/// The sizes the client asks for, in turn; none is next to itself, and the
/// smallest comes right before [`LAST`].
const SIZES: [[u16; 2]; 9] = [[800, 600], [1920, 1080], [1366, 768], [640, 480], [1024, 768], [2560, 1440], [1280, 720], [720, 1280], [1111, 777]];
/// The last one: the one Settings kept, which the new desktop takes too.
const LAST: [u16; 2] = [1600, 900];

/// Called by the step `gpu`.
pub fn run(run: &Run) -> Result<Part, String> {
    let out = run.dir.join("gpu-modes");
    std::fs::create_dir_all(&out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let Some((program, data)) = ctests::build_program(&crate::root().join("desktop/tests/programs"), "winsizes", &out)? else {
        let line = "changes of the screen's size: skipped (no MSVC or MinGW toolchain found)\n";
        print!("    {line}");
        return Ok(Part { report: line.into(), ..Part::default() });
    };
    let disk = out.join("disk.img");
    ctests::make_disk(&disk, &[(program.clone(), data)])?;
    let (qmp, vnc) = (qemu::free_port()?, vnc_port()?);
    let mut cmd = run.q.command(&Machine {
        iso: Some(run.iso.into()),
        disks: vec![qemu::Disk { path: disk, bus: qemu::Bus::Nvme }],
        qmp_port: Some(qmp),
        vnc_port: Some(vnc),
        vars: out.join("vars.fd"),
        ..Machine::default()
    })?;
    cmd.args(qemu::usb_args_on(Display::VirtioGpu));
    let mut s = Session::start(cmd, None, false)?;
    let done = drive(&mut s, qmp, vnc, &program, &out);
    s.kill();
    let (mut lines, stderr) = s.finish();
    let log = run.dir.join("gpu-modes-serial.log");
    crate::write(&log, lines.join("\n").as_bytes())?;
    let took = done.map_err(|e| format!("{e} (log: {}) {}", log.display(), stderr.trim()))?;
    let report = format!("the screen's size: {CHANGES} changes under the desktop with five windows open, {} ms each; the picture is the one drawn from new\n", took.as_millis() / CHANGES as u128);
    print!("    {report}");
    lines.push(waits::checked(CHECK));
    Ok(Part { report, lines })
}

/// A free port that QEMU can name as a VNC display (from 5900 on).
fn vnc_port() -> Result<u16, String> {
    (0..50).find_map(|_| qemu::free_port().ok().filter(|p| *p >= 5900)).ok_or("no free port for VNC".into())
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The machine under test, by its serial lines, its keyboard and its screen.
struct Desk<'a> {
    s: &'a mut Session,
    qmp: Qmp,
    out: &'a Path,
}

/// Returns how long the changes took.
fn drive(s: &mut Session, qmp: u16, vnc: u16, program: &str, out: &Path) -> Result<Duration, String> {
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(120)).ok_or("the shell did not start")?;
    let letter = s.lines.iter().find(|l| l.contains("\"OPOS-CTEST\"")).and_then(|l| l.split_whitespace().next().map(String::from)).ok_or("the disk of winsizes was not mounted")?;
    let program = format!("{letter}\\ctests\\{program}");
    s.send_serial(&format!("run {program} check\n"))?;
    ended(s, "check", secs(60))?;
    s.wait_for(|l| l.contains("OPOS-RUN"), secs(20)).ok_or("winsizes check did not end")?;
    for (name, command) in [("Displaypage", "settings.exe display"), ("Choosesize", &format!("{program} settings")), ("Showsizes", &format!("{program} show"))] {
        s.send_serial(&format!("reg set HKLM\\SOFTWARE\\OpOS\\Shell\\Programs\\{name} Command {command}\n"))?;
        s.wait_for(|l| l.contains("OPOS-REG set Command"), secs(20)).ok_or(format!("registering {name} failed"))?;
    }

    let mut d = Desk { s, qmp: Qmp::connect(qmp)?, out };
    d.start([1024, 768])?;
    d.open("displaypage", "settings: ready")?;
    d.settle("settings-display")?;
    d.open("choosesize", "opshell: started Choosesize")?;
    ended(d.s, "settings", secs(90))?;
    d.settle("settings-kept")?;
    d.qmp.inject("key:alt:down key:f4 key:alt:up")?;

    d.open("showsizes", "winsizes: showing")?;
    d.open("calculator", "opshell: started Calculator")?;
    d.settle("before")?;
    d.end()?;
    d.start(LAST)?;
    d.settle("found")?;
    let mut client = Client::connect(vnc)?;
    let start = Instant::now();
    for i in 0..CHANGES {
        let [w, h] = if i + 1 == CHANGES { LAST } else { SIZES[i % SIZES.len()] };
        client.resize(w, h)?;
        d.said(&format!("opshell: the screen is {w}x{h}")).map_err(|e| format!("change {}: {e}", i + 1))?;
    }
    let took = start.elapsed();
    let changed = d.settle("changed")?;

    d.end()?;
    d.s.send_serial(&format!("run {program} repaint\n"))?;
    ended(d.s, "repaint", secs(30))?;
    d.said("OPOS-RUN winsizes")?;
    d.start(LAST)?;
    let new = d.settle("new")?;
    same(&changed, &new, out)?;
    Ok(took)
}

/// Waits until winsizes has done `mode`, with nothing wrong.
fn ended(s: &mut Session, mode: &str, timeout: Duration) -> Result<(), String> {
    let line = s.wait_for(|l| l.contains(&format!("winsizes: {mode} done")) || l.contains("KERNEL PANIC"), timeout).ok_or(format!("winsizes {mode} did not end"))?;
    if line.contains(" 0 wrong") {
        return Ok(());
    }
    let wrong: Vec<&str> = s.lines.iter().filter_map(|l| Some(l.split_once("winsizes: wrong: ")?.1.trim())).collect();
    Err(format!("winsizes {mode}: {}\n{}", line.trim(), wrong.join("\n")))
}

impl Desk<'_> {
    /// Starts the desktop, which must come up at `size`.
    fn start(&mut self, [w, h]: [u16; 2]) -> Result<(), String> {
        self.s.send_serial("run opcomp desktop\n")?;
        let line = self.s.wait_for(|l| l.contains("opshell: ready"), secs(60)).ok_or("the desktop did not start")?;
        if line.contains(&format!("{w}x{h}")) { Ok(()) } else { Err(format!("the desktop is not at {w}x{h}, the size kept: {}", line.trim())) }
    }

    /// Ends it, with Ctrl+Alt+End.
    fn end(&mut self) -> Result<(), String> {
        self.qmp.inject("key:ctrl:down key:alt:down key:end key:alt:up key:ctrl:up")?;
        self.said("OPOS-RUN opcomp.exe")
    }

    fn said(&mut self, what: &str) -> Result<(), String> {
        self.s.wait_for(|l| l.contains(what), secs(30)).map(|_| ()).ok_or(format!("nothing said {what:?}"))
    }

    /// Starts `program` from the launcher, and waits for a line with `ready`.
    fn open(&mut self, program: &str, ready: &str) -> Result<(), String> {
        self.qmp.inject("key:meta_l")?;
        self.said("opshell: launcher open")?;
        self.qmp.inject(&format!("type:{program}"))?;
        std::thread::sleep(Duration::from_millis(500));
        self.qmp.inject("key:ret")?;
        self.said(ready).map_err(|e| format!("starting {program}: {e}"))
    }

    /// The screen once it has stayed the same for a second.
    fn settle(&mut self, name: &str) -> Result<Rgb, String> {
        let path = self.out.join(format!("{name}.ppm"));
        let end = Instant::now() + secs(40);
        let (mut last, mut since) = (None, Instant::now());
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(250));
            self.qmp.screendump(&path, "ppm")?;
            let now = Some(png::decode_ppm(&crate::read(&path)?)?);
            if now != last {
                (last, since) = (now, Instant::now());
            } else if since.elapsed() > secs(1) {
                let img = last.ok_or("no picture")?;
                crate::write(&path.with_extension("png"), &png::encode(&img))?;
                return Ok(img);
            }
        }
        Err(format!("the screen does not come to rest ({name})"))
    }
}

/// Whether the two pictures are the same; where they first are not, if not.
fn same(changed: &Rgb, new: &Rgb, out: &Path) -> Result<(), String> {
    let [w, h] = LAST.map(u32::from);
    for (what, img) in [("after the changes", changed), ("from new", new)] {
        if (img.width, img.height) != (w, h) {
            return Err(format!("the picture {what} is {}x{}, not {w}x{h}", img.width, img.height));
        }
    }
    let differ: Vec<usize> = changed.data.chunks(3).zip(new.data.chunks(3)).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
    let Some(&first) = differ.first() else { return Ok(()) };
    Err(format!("after {CHANGES} changes {} pixels differ from the picture drawn from new, first at {},{} (changed.png and new.png in {})", differ.len(), first % w as usize, first / w as usize, out.display()))
}
