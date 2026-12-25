//! `cargo xtask frames`: the desktop's frame-rate tests alone.
//!
//! `opcomp frames` plays the scenes that measure frames (the theme's, the
//! shell's, the real programs'); every test prints one `OPOS-METRIC
//! frame_time` line. Five runs with eight processors; of each test the
//! middle run counts, by the ticks it missed. The tests in [`JUDGED`] may
//! miss one tick; all others, and everything with four processors, are
//! figures.
//!
//! The figures mean something on a quiet PC only, so the command refuses to
//! start, and to judge a run, while others use more than a tenth of it.
//! `--anyway` measures all the same and judges nothing.

use crate::qemu::{self, Qmp, Session};
use crate::{ctests, gui, netpeer};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The tests that must reach 60 frames a second: windows of the theme
/// scene, the shell's launcher and dock, windows of the real programs.
const JUDGED: &[&str] = &[
    "theme/open",
    "theme/minimize",
    "theme/restore",
    "theme/close",
    "shell/launcher-open",
    "shell/launcher-close",
    "shell/minimize-dock",
    "shell/restore-dock",
    "programs/close",
    "programs/minimize",
    "programs/restore",
    "programs/close-swatches",
];
/// Ticks a judged test may miss.
const MAY_MISS: f64 = 1.0;
/// How much of the PC others may use, in percent.
pub const MAY_BE_BUSY: f64 = 10.0;

const HELP: &str = "frames [--anyway] [--runs N] [--cpus N] [--iso FILE] [--display vga|virtio]
  --anyway   also on a busy PC; nothing is judged
  --runs N   runs with eight processors (default 5)
  --cpus N   only runs with N processors
  --iso F    measure this image rather than build one (to compare two)";

struct Options {
    anyway: bool,
    runs: usize,
    cpus: Option<u32>,
    iso: Option<PathBuf>,
    display: qemu::Display,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options { anyway: false, runs: 5, cpus: None, iso: None, display: qemu::Display::Vga };
    let mut args = args.iter();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value\n{HELP}"));
        match a.as_str() {
            "--anyway" => o.anyway = true,
            "--runs" => o.runs = value()?.parse().ok().filter(|&n| n > 0).ok_or("--runs takes a number above 0")?,
            "--cpus" => o.cpus = Some(value()?.parse().ok().filter(|&n| n > 0).ok_or("--cpus takes a number above 0")?),
            "--iso" => o.iso = Some(value()?.into()),
            "--display" => {
                o.display = match value()?.as_str() {
                    "vga" => qemu::Display::Vga,
                    "virtio" => qemu::Display::VirtioGpu,
                    other => return Err(format!("no display {other:?}\n{HELP}")),
                }
            }
            _ => return Err(format!("frames does not know {a:?}\n{HELP}")),
        }
    }
    Ok(o)
}

pub fn command(args: &[String]) -> Result<(), String> {
    let o = options(args)?;
    let iso = match &o.iso {
        Some(i) => i.clone(),
        None => crate::make_iso()?,
    };
    let _lock = crate::par::test_lock()?;
    if !o.anyway {
        quiet("before the first run", busy_for(Duration::from_secs(5)))?;
    }
    let dir = crate::out_dir().join("frames");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let bench = Bench::new(&iso, &dir, o.display)?;
    let mut report = String::new();
    let mut failed = Vec::new();
    // Eight are judged; four are for the figures.
    let machines = match o.cpus {
        Some(n) => vec![(n, o.runs)],
        None => vec![(8, o.runs), (4, o.runs.div_ceil(2))],
    };
    for (cpus, runs) in machines {
        crate::step(&format!("The desktop's frame rates with {cpus} processors, {runs} runs"));
        let mut all = Vec::new();
        for n in 1..=runs {
            let (tests, busy) = bench.run(cpus)?;
            println!("    run {n}: {} tests, {busy:.0}% of the PC used by others", tests.len());
            if !o.anyway {
                quiet(&format!("during run {n}"), busy)?;
            }
            all.push(tests);
        }
        let judge = cpus == 8 && !o.anyway;
        let (table, bad) = summary(&all, judge);
        println!("{table}");
        report.push_str(&format!("{cpus} processors, {runs} runs:\n{table}"));
        failed.extend(bad);
    }
    crate::write(&dir.join("report.txt"), report.as_bytes())?;
    if o.anyway {
        println!("Measured on a PC in use: nothing was judged.");
    }
    if failed.is_empty() { Ok(()) } else { Err(format!("below 60 frames a second:\n  {}", failed.join("\n  "))) }
}

fn quiet(when: &str, busy: f64) -> Result<(), String> {
    if busy <= MAY_BE_BUSY {
        return Ok(());
    }
    Err(format!("others used {busy:.0}% of the PC {when}: frame rates measured now mean nothing (--anyway measures without judging)"))
}

/// One test's figures: the fields of its `frame_time` line.
type Test = BTreeMap<String, f64>;
/// A run's tests, by scene and name, in the order they ran.
type Tests = Vec<(String, Test)>;

/// The machine and the disk with the programs.
struct Bench {
    q: qemu::Qemu,
    iso: PathBuf,
    dir: PathBuf,
    disk: PathBuf,
    theme: String,
    snap: String,
    display: qemu::Display,
}

impl Bench {
    fn new(iso: &Path, dir: &Path, display: qemu::Display) -> Result<Bench, String> {
        let src = crate::root().join("desktop/tests/programs");
        let out = dir.join("programs");
        let program = |name: &str| ctests::build_program(&src, name, &out)?.ok_or(String::from("the frame-rate tests need MSVC or MinGW for their programs"));
        let (theme, snap) = (program("wintheme")?, program("winsnap")?);
        let names = (theme.0.clone(), snap.0.clone());
        let mut files = vec![theme, snap];
        files.extend(gui::real_programs(&out)?);
        let disk = dir.join("frames-nvme.img");
        ctests::make_disk(&disk, &files)?;
        Ok(Bench { q: qemu::locate()?, iso: iso.to_path_buf(), dir: dir.to_path_buf(), disk, theme: names.0, snap: names.1, display })
    }

    /// One run: its tests, and how busy others kept the PC.
    fn run(&self, cpus: u32) -> Result<(Tests, f64), String> {
        let port = qemu::free_port()?;
        let mut cmd = self.q.command(&qemu::Machine {
            iso: Some(self.iso.clone()),
            disks: vec![qemu::Disk { path: self.disk.clone(), bus: qemu::Bus::Nvme }],
            cpus,
            qmp_port: Some(port),
            vars: self.dir.join("vars.fd"),
            ..qemu::Machine::default()
        })?;
        cmd.args(qemu::usb_args_on(self.display));
        cmd.args(netpeer::slirp_args(netpeer::Model::VirtioNet));
        let mut s = Session::start(cmd, None, false)?;
        let outcome = self.drive(&mut s, port);
        let (lines, stderr) = s.finish();
        let log = self.dir.join("serial.log");
        crate::write(&log, lines.join("\n").as_bytes())?;
        let busy = outcome.map_err(|e| format!("{e} (log: {}) {}", log.display(), stderr.trim()))?;
        Ok((tests(&lines), busy))
    }

    fn drive(&self, s: &mut Session, port: u16) -> Result<f64, String> {
        let secs = Duration::from_secs;
        s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).ok_or("the shell did not start")?;
        let mut qmp = Qmp::connect(port)?;
        let disk = s.lines.iter().find(|l| l.contains("\"OPOS-CTEST\"")).and_then(|l| l.split_whitespace().next());
        let letter = disk.map(String::from).ok_or("the programs' disk was not mounted")?;
        gui::register_programs(s, &letter, &self.snap)?;
        let folder = format!("{letter}\\ctests");
        let before = times(s);
        s.send_serial(&format!("run opcomp frames {folder}\\{} {folder}\\{} {folder}\n", self.theme, self.snap))?;
        loop {
            let of_ours = |l: &str| ["OPOS-GUI-SHOT", "OPOS-GUI-DONE", "OPOS-RUN", "OPOS-INJECT ", "OPOS-INJECT-PACED "].iter().any(|w| l.contains(w));
            let line = s.wait_for(of_ours, secs(300)).ok_or("opcomp.exe stopped showing scenes")?;
            if let Some((_, rest)) = line.split_once("OPOS-INJECT-PACED ") {
                let (count, gap, spec) = paced(rest).ok_or(format!("bad paced injection: {}", line.trim()))?;
                qmp.inject_paced(spec, count, Duration::from_millis(gap))?;
            } else if let Some((_, spec)) = line.split_once("OPOS-INJECT ") {
                qmp.inject(spec.trim())?;
            } else if line.contains("OPOS-GUI-SHOT") {
                // (The desktop step compares the pictures.)
                s.send_serial("\n")?;
            } else if line.contains("OPOS-GUI-DONE failures=0") {
                break;
            } else {
                return Err(format!("opcomp.exe: {}", line.trim()));
            }
        }
        Ok(others_share(before, times(s)))
    }
}

/// `COUNT GAP_MS SPEC`.
fn paced(rest: &str) -> Option<(u32, u64, &str)> {
    let mut f = rest.trim().splitn(3, ' ');
    Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?))
}

/// The `frame_time` lines of a run, each under its scene's name: two scenes
/// have a test `minimize`.
fn tests(lines: &[String]) -> Tests {
    let mut scene = "theme";
    let mut out: Tests = Vec::new();
    for l in lines {
        if l.contains("OPOS-GUI-SHOT shell-light-restarted") {
            scene = "programs"; // the shell scene's last shot
        }
        let Some((_, fields)) = l.split_once("OPOS-METRIC frame_time ") else { continue };
        let mut name = "";
        let mut test = Test::new();
        for (k, v) in fields.split_whitespace().filter_map(|f| f.split_once('=')) {
            match v.parse() {
                Ok(n) => drop(test.insert(k.into(), n)),
                Err(_) => name = v,
            }
        }
        if name == "dock" {
            scene = "shell"; // its first
        }
        out.push((format!("{scene}/{name}"), test));
    }
    out
}

/// The middle run of each test as a table, and the judged tests that missed
/// too much or did not run.
fn summary(runs: &[Tests], judge: bool) -> (String, Vec<String>) {
    let mut names: Vec<&str> = Vec::new();
    for (n, _) in runs.iter().flatten() {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    let mut table = format!("{:<26}{:>7}{:>16}{:>7}{:>17}{:>17}{:>17}\n", "test", "frames", "missed (all)", "fps", "build ms (max)", "compose ms (max)", "present ms (max)");
    let mut failed = Vec::new();
    for name in &names {
        let mut of: Vec<&Test> = runs.iter().filter_map(|r| r.iter().find(|t| t.0 == *name).map(|t| &t.1)).collect();
        let get = |t: &Test, k: &str| t.get(k).copied().unwrap_or(f64::NAN);
        of.sort_by(|a, b| (get(a, "missed"), get(a, "compose_us_avg")).partial_cmp(&(get(b, "missed"), get(b, "compose_us_avg"))).unwrap_or(std::cmp::Ordering::Equal));
        let t = of[of.len() / 2];
        let missed: Vec<String> = of.iter().map(|t| get(t, "missed").to_string()).collect();
        let ms = |what: &str| format!("{:.1} ({:.1})", get(t, &format!("{what}_us_avg")) / 1000.0, get(t, &format!("{what}_us_max")) / 1000.0);
        table.push_str(&format!(
            "{name:<26}{:>7}{:>16}{:>7.1}{:>17}{:>17}{:>17}\n",
            get(t, "frames"),
            format!("{} ({})", get(t, "missed"), missed.join(" ")),
            get(t, "fps"),
            ms("build"),
            ms("compose"),
            ms("present")
        ));
        if judge && JUDGED.contains(name) && !(get(t, "missed") <= MAY_MISS) {
            failed.push(format!("{name}: {} ticks missed in the middle run ({} fps)", get(t, "missed"), get(t, "fps")));
        }
    }
    if judge {
        let in_all = |name: &str| runs.iter().all(|r| r.iter().any(|t| t.0 == name));
        failed.extend(JUDGED.iter().filter(|j| !in_all(j)).map(|j| format!("{j}: did not run each time")));
    }
    (table, failed)
}

/// The PC's processor time so far: (idle, all).
#[cfg(windows)]
fn cpu_times() -> (Duration, Duration) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimes(idle: *mut [u32; 2], kernel: *mut [u32; 2], user: *mut [u32; 2]) -> i32;
    }
    let (mut idle, mut kernel, mut user) = ([0; 2], [0; 2], [0; 2]);
    // SAFETY: three FILETIMEs.
    unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    let time = |t: [u32; 2]| Duration::from_nanos((u64::from(t[1]) << 32 | u64::from(t[0])) * 100);
    // (The kernel's time includes the idle time.)
    (time(idle), time(kernel) + time(user))
}

#[cfg(not(windows))]
fn cpu_times() -> (Duration, Duration) {
    (Duration::ZERO, Duration::ZERO)
}

pub type Times = ((Duration, Duration), Option<Duration>);

/// The moment, for [`others_share`].
pub fn times(s: &Session) -> Times {
    (cpu_times(), s.cpu_time())
}

/// How much of the PC was used between two moments by all but the machine
/// under test, in percent.
pub fn others_share(a: Times, b: Times) -> f64 {
    let all = (b.0.1.saturating_sub(a.0.1)).as_secs_f64();
    let idle = (b.0.0.saturating_sub(a.0.0)).as_secs_f64();
    let ours = b.1.unwrap_or_default().saturating_sub(a.1.unwrap_or_default()).as_secs_f64();
    if all == 0.0 { 0.0 } else { ((all - idle - ours) / all * 100.0).max(0.0) }
}

fn busy_for(d: Duration) -> f64 {
    let a = cpu_times();
    std::thread::sleep(d);
    others_share((a, None), (cpu_times(), None))
}

#[cfg(test)]
mod self_tests {
    use super::*;

    fn run(missed: [u32; 2]) -> Tests {
        let line = |name: &str, m: u32| format!("[1.0] OPOS-METRIC frame_time test={name} frames=10 missed={m} fps=60.0 compose_us_avg=1500 compose_us_max=2000");
        let lines: Vec<String> = [
            line("open", missed[0]),
            "OPOS-GUI-SHOT theme".into(),
            line("minimize", 0),
            line("dock", 7),
            "OPOS-GUI-SHOT shell".into(),
            line("launcher-open", missed[1]),
            "OPOS-GUI-SHOT shell-light-restarted plane=1,2".into(),
            line("minimize", 5),
        ]
        .to_vec();
        tests(&lines)
    }

    #[test]
    fn tests_are_told_apart_by_their_scene() {
        let names: Vec<String> = run([0, 0]).into_iter().map(|t| t.0).collect();
        assert_eq!(names, ["theme/open", "theme/minimize", "shell/dock", "shell/launcher-open", "programs/minimize"]);
    }

    #[test]
    fn the_middle_run_is_judged() {
        let runs = [run([9, 0]), run([1, 2]), run([0, 3])];
        let (table, failed) = summary(&runs, true);
        assert!(table.contains("1 (0 1 9)"), "{table}");
        let of = |n: &str| failed.iter().any(|f| f.starts_with(n));
        assert!(!of("theme/open") && !of("theme/minimize:") && !of("shell/dock"));
        assert!(of("shell/launcher-open: 2 ticks") && of("programs/minimize: 5 ticks"), "{failed:?}");
        assert!(of("programs/restore: did not run"), "a test that is gone fails");
        let mut less = runs.clone();
        less[1].retain(|t| t.0 != "theme/open");
        assert!(summary(&less, true).1.iter().any(|f| f.starts_with("theme/open: did not run")), "one that is gone once, too");
        assert!(summary(&runs, false).1.is_empty(), "figures are not judged");
    }
}
