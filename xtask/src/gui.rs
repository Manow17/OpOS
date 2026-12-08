//! The desktop's headless tests: OpOS boots, the shell runs the compositor
//! in its test mode (`opcomp test`), and for each scene it shows the
//! harness takes a screenshot through QMP and compares it with the
//! reference image in `desktop/tests/golden/`.
//!
//! * The comparison is exact: the software compositor is integer
//!   arithmetic. On a mismatch the actual image and a difference image
//!   (changed pixels magenta, the rest dimmed) go to `build/gui/`.
//! * `damage-full` (the final state of the `damage` scene drawn whole)
//!   must equal `damage` (the same state reached by damage-limited
//!   updates) pixel for pixel, whatever the reference says.
//! * One scene is also saved by QEMU as a PNG (zlib's encoder); the
//!   harness's own PNG reader must read it as the same pixels as the PPM.
//! * After the compositor exits, the console must have the screen again.
//! * `OPOS_GUI_BLESS=1` writes the reference images instead of comparing;
//!   look at them before committing them.

use crate::png::{self, Rgb};
use crate::qemu::{self, Qemu, Qmp, Session};
use std::fs;
use std::path::Path;
use std::time::Duration;

/// The scenes `opcomp test` shows, in order.
const SCENES: &[&str] = &["layers", "damage", "damage-full", "animation"];
/// The console's background colour (kernel/src/console.rs).
const CONSOLE_BG: [u8; 3] = [0x0D, 0x11, 0x17];

pub fn run(q: &Qemu, iso: &Path, dir: &Path, golden: &Path, memory_mb: u32, cpus: u32) -> Result<String, String> {
    let out = dir.join("gui");
    fs::create_dir_all(&out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let bless = std::env::var("OPOS_GUI_BLESS").is_ok_and(|v| v == "1");
    let port = qemu::free_port()?;
    let cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks: Vec::new(),
        memory_mb,
        cpus,
        headless: true,
        cmdline: None,
        debug_exit: false,
        monitor_port: None,
        qmp_port: Some(port),
        vars: dir.join("gui-vars.fd"),
    })?;
    let mut s = Session::start(cmd, None, false)?;
    let outcome = drive(&mut s, port, &out, golden, bless);
    let (lines, stderr) = s.finish();
    let log = dir.join("gui-serial.log");
    fs::write(&log, lines.join("\n")).map_err(|e| format!("writing {}: {e}", log.display()))?;
    let summary = outcome.map_err(|e| {
        let qemu = if stderr.trim().is_empty() { String::new() } else { format!("\nqemu stderr:\n{}", stderr.trim()) };
        format!("{e} (log: {}){qemu}", log.display())
    })?;
    let mut report = format!("{summary}\n");
    for l in &lines {
        if let Some((_, m)) = l.split_once("OPOS-METRIC ") {
            println!("    {m}");
            report.push_str(&format!("  {m}\n"));
        }
    }
    Ok(report)
}

fn read_ppm(path: &Path) -> Result<Rgb, String> {
    png::decode_ppm(&fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?)
}

/// Compares `img` with the reference `name.png`; on a mismatch writes the
/// actual and difference images and returns the reason.
fn compare(img: &Rgb, name: &str, golden: &Path, out: &Path) -> Result<(), String> {
    let path = golden.join(format!("{name}.png"));
    let want = match fs::read(&path) {
        Ok(b) => png::decode(&b).map_err(|e| format!("reading {}: {e}", path.display()))?,
        Err(_) => return Err(format!("no reference image {} (run with OPOS_GUI_BLESS=1 to make one, then look at it)", path.display())),
    };
    if (want.width, want.height) != (img.width, img.height) {
        return Err(format!("{name}: the screen is {}x{}, the reference {}x{}", img.width, img.height, want.width, want.height));
    }
    if want.data == img.data {
        return Ok(());
    }
    let mut diff = Rgb::new(img.width, img.height);
    let (mut n, mut worst, mut first) = (0u64, 0u8, None);
    for y in 0..img.height {
        for x in 0..img.width {
            let (a, b) = (img.pixel(x, y), want.pixel(x, y));
            if a == b {
                diff.set(x, y, a.map(|c| c / 4));
            } else {
                n += 1;
                worst = worst.max((0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap());
                first.get_or_insert((x, y, a, b));
                diff.set(x, y, [255, 0, 255]);
            }
        }
    }
    let actual = out.join(format!("{name}-actual.png"));
    let diffp = out.join(format!("{name}-diff.png"));
    let _ = fs::write(&actual, png::encode(img));
    let _ = fs::write(&diffp, png::encode(&diff));
    let (x, y, a, b) = first.unwrap();
    Err(format!(
        "{name}: {n} pixels differ from the reference (largest channel difference {worst}; first at ({x},{y}): {a:?} instead of {b:?}); see {} and {}",
        actual.display(),
        diffp.display()
    ))
}

fn drive(s: &mut Session, port: u16, out: &Path, golden: &Path, bless: bool) -> Result<String, String> {
    let secs = Duration::from_secs;
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).ok_or("the shell did not start")?;
    let mut qmp = Qmp::connect(port)?;
    s.send_serial("run opcomp test\n")?;
    s.wait_for(|l| l.contains("OPOS-GUI-BEGIN"), secs(60)).ok_or("opcomp.exe did not start its test")?;
    let mut shots: Vec<(String, Rgb)> = Vec::new();
    let mut failures = Vec::new();
    let mut png_checked = false;
    loop {
        let line = s
            .wait_for(|l| l.contains("OPOS-GUI-SHOT") || l.contains("OPOS-GUI-DONE") || l.contains("OPOS-RUN"), secs(300))
            .ok_or("opcomp.exe stopped showing scenes")?;
        if line.contains("OPOS-RUN") {
            return Err(format!("opcomp.exe ended early: {}", line.trim()));
        }
        if let Some((_, rest)) = line.split_once("OPOS-GUI-DONE") {
            if rest.trim() != "failures=0" {
                return Err(format!("opcomp.exe reported {}", rest.trim()));
            }
            break;
        }
        let name = line.split_once("OPOS-GUI-SHOT ").map(|x| x.1.trim().to_string()).unwrap_or_default();
        if !SCENES.contains(&name.as_str()) {
            return Err(format!("opcomp.exe showed an unknown scene {name:?}"));
        }
        let ppm = out.join(format!("{name}.ppm"));
        let _ = fs::remove_file(&ppm);
        qmp.screendump(&ppm, "ppm")?;
        let img = read_ppm(&ppm)?;
        if !png_checked {
            // QEMU's own PNG (written with zlib) must read back as the
            // same pixels with the harness's reader.
            let p = out.join(format!("{name}-qemu.png"));
            let _ = fs::remove_file(&p);
            qmp.screendump(&p, "png")?;
            let theirs = png::decode(&fs::read(&p).map_err(|e| e.to_string())?).map_err(|e| format!("reading QEMU's PNG: {e}"))?;
            if theirs != img {
                failures.push(format!("{name}: QEMU's PNG and PPM screenshots read differently"));
            }
            png_checked = true;
        }
        if bless && name != "damage-full" {
            fs::create_dir_all(golden).map_err(|e| e.to_string())?;
            let p = golden.join(format!("{name}.png"));
            fs::write(&p, png::encode(&img)).map_err(|e| format!("writing {}: {e}", p.display()))?;
            println!("    wrote {}", p.display());
        } else if !bless && name != "damage-full" {
            if let Err(e) = compare(&img, &name, golden, out) {
                failures.push(e);
            }
        }
        println!("    {name}: {}x{} captured", img.width, img.height);
        shots.push((name, img));
        s.send_serial("\n")?;
    }
    let run = s.wait_for(|l| l.contains("OPOS-RUN opcomp.exe"), secs(60)).ok_or("opcomp.exe did not exit")?;
    if !run.contains("exit=0x00000000") {
        failures.push(format!("opcomp.exe: {}", run.trim()));
    }
    let names: Vec<&str> = shots.iter().map(|(n, _)| n.as_str()).collect();
    if names != SCENES {
        failures.push(format!("scenes shown: {names:?}, expected {SCENES:?}"));
    }
    let get = |n: &str| shots.iter().find(|(m, _)| m == n).map(|(_, i)| i);
    if let (Some(a), Some(b)) = (get("damage"), get("damage-full")) {
        if a != b {
            let n = a.data.chunks(3).zip(b.data.chunks(3)).filter(|(x, y)| x != y).count();
            failures.push(format!("the damage-limited frame differs from the full redraw in {n} pixels"));
        }
    }
    // The console has the screen again: cleared to its background, with
    // the shell's text on it.
    s.send_serial("echo gui-console-back\n")?;
    s.wait_for(|l| l.trim() == "gui-console-back", secs(20)).ok_or("the shell did not answer after the compositor")?;
    let ppm = out.join("console.ppm");
    qmp.screendump(&ppm, "ppm")?;
    let img = read_ppm(&ppm)?;
    let total = u64::from(img.width) * u64::from(img.height);
    let bg = img.data.chunks(3).filter(|p| *p == CONSOLE_BG).count() as u64;
    if bg * 100 < total * 90 || bg == total {
        failures.push(format!("after the compositor the console does not have the screen: {}% of it is the console's background", bg * 100 / total));
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    Ok(if bless {
        format!("gui: reference images written for {} scenes (review them before committing)", SCENES.len() - 1)
    } else {
        "gui: scenes layers, damage and animation match their reference images; the damage-limited frame equals the full redraw; QEMU's PNG reads back as its PPM; the console takes the screen back".into()
    })
}
