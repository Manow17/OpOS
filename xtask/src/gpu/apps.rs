//! Programs that draw through the graphics layer (`gpu/tests/apps`), on the
//! desktop, on the software adapter: the phase's exit tests. Piece 25's.
//!
//! * [`beside`]: three of them beside each other. Each shows what the same
//!   scene gives on the build host; each is sized with the mouse; one hangs and
//!   is ended through Task Manager, and the others go on.
//! * [`long`]: two of them draw while the desktop animates.
//! * [`figures`]: Task Manager's page of the GPUs beside a test engine that is
//!   kept busy.
//!
//! `gpudesk.exe` starts the desktop and takes orders over the serial port.

use super::waits::checked;
use super::{Part, Run};
use crate::png::{self, Rgb};
use crate::qemu::{self, Machine, Qmp, Session};
use opos_gpu_apps::{STILL, native};
use std::env;
use std::fs;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How far a channel may be from the host's picture: sines and roots may
/// differ in the last bits.
const NEAR: u8 = 2;
/// A window's lower corners are round.
const CORNER: i32 = 10;
/// Longer than any animation of the desktop.
const SETTLED: Duration = Duration::from_millis(900);
/// How long a closed window may keep its last picture.
const GOES: Duration = Duration::from_secs(10);
/// How long two programs draw beside an animating desktop, in seconds.
const LONG: u64 = 120;
/// The longest that one of them may go without a new picture. (It says how many
/// there are after two to five of them: every 8 s where the slowest is drawn.)
const STALLED: Duration = Duration::from_secs(15);
/// The virtual keys the programs know.
const SPACE: u32 = 0x20;
const H: u32 = 0x48;

/// The programs' windows: name, left, top, width, height.
const PLACES: [(&str, [i32; 4]); 3] = [("cubes", [30, 40, 560, 380]), ("particles", [640, 40, 560, 380]), ("gpuresize", [60, 425, 420, 220])];
/// How far each window's corner is pulled in one of the [`PULLS`] steps.
const PULL: [(i32, i32); 3] = [(-4, -2), (-5, -1), (9, 1)];
const PULLS: u32 = 40;

type Check = (&'static str, &'static str, fn(&mut Desk) -> Result<String, String>);
const CHECKS: &[Check] = &[
    ("25-three-programs-sized-hung-killed", "beside", beside),
    ("25-two-programs-beside-an-animating-desktop", "long", long),
    ("25-task-managers-figures", "figures", figures),
];

/// Called by the step `gpu`.
pub fn run(run: &Run) -> Result<Part, String> {
    some(run, |_| true)
}

fn some(run: &Run, wanted: impl Fn(&str) -> bool) -> Result<Part, String> {
    let (mut part, mut failed) = (Part::default(), Vec::new());
    let checks: Vec<&Check> = CHECKS.iter().filter(|c| wanted(c.1)).collect();
    // (Each draws with all the processors it has.)
    for (check, done) in checks.iter().zip(crate::par::map(&checks, 2, |c| desk(run, c))) {
        match done {
            Ok(report) => {
                part.report.push_str(&report);
                part.lines.push(checked(check.0));
            }
            Err(e) => failed.push(format!("{}: {e}", check.0)),
        }
    }
    if failed.is_empty() { Ok(part) } else { Err(failed.join("\n")) }
}

/// A machine with the desktop, for one check.
fn desk(run: &Run, &(_, name, check): &Check) -> Result<String, String> {
    let port = qemu::free_port()?;
    let cmdline = (name == "figures").then(|| "opos.fakes".to_string());
    let cmd = run.q.command(&Machine { iso: Some(run.iso.into()), memory_mb: 1024, qmp_port: Some(port), cmdline, vars: run.dir.join(format!("gpu-apps-{name}-vars.fd")), ..Machine::default() })?;
    let mut s = Session::start(cmd, None, false)?;
    let done = Qmp::connect(port).and_then(|qmp| {
        let mut desk = Desk { s: &mut s, qmp, run, name, seen: 0, came: Vec::new() };
        desk.s.wait_for(|l| l.contains("OPOS-SHELL-READY"), Duration::from_secs(120)).ok_or("the shell did not start")?;
        desk.s.send_serial("run gpudesk.exe\n")?;
        desk.says("gpudesk: ready")?;
        let report = check(&mut desk)?;
        desk.order("end")?;
        Ok(report)
    });
    s.kill();
    let (lines, stderr) = s.finish();
    let log = run.dir.join(format!("gpu-apps-{name}-serial.log"));
    crate::write(&log, lines.join("\n").as_bytes())?;
    let mut report = done.and_then(|r| unchanged(&lines).map(|n| format!("{r}, {n} pictures read by the compositor, none changed\n"))).map_err(|e| {
        let said: Vec<&str> = lines.iter().filter(|l| ["FAILED", "changed while", "is lost", "PANIC", "panicked"].iter().any(|w| l.contains(w))).map(|l| l.trim()).take(8).collect();
        format!("{e} (log: {}) {}\n{}", log.display(), stderr.trim(), said.join("\n"))
    })?;
    for metric in lines.iter().filter_map(|l| l.split_once("OPOS-METRIC gpu_")) {
        report.push_str(&format!("  OPOS-METRIC gpu_{} ({name})\n", metric.1.trim()));
    }
    Ok(report)
}

/// How many pictures the compositor read; an error if one changed meanwhile.
fn unchanged(lines: &[String]) -> Result<u64, String> {
    let (mut read, mut changed) = (0, 0);
    for l in lines.iter().filter(|l| l.contains("OPOS-CHAINS ")) {
        read += number(l, "read=")?;
        changed += number(l, "changed=")?;
    }
    if changed > 0 || read == 0 { Err(format!("{changed} of {read} pictures changed while the compositor read them")) } else { Ok(read) }
}

struct Desk<'a> {
    s: &'a mut Session,
    qmp: Qmp,
    run: &'a Run<'a>,
    name: &'static str,
    /// The serial lines before this one were waited for.
    seen: usize,
    /// When each of those was read.
    came: Vec<Instant>,
}

/// A rectangle on the screen: left, top, right, bottom.
type Area = [i32; 4];

impl Desk<'_> {
    /// Waits for a line that comes after those waited for before.
    fn says(&mut self, what: &str) -> Result<String, String> {
        self.says_within(what, 90)
    }

    fn says_within(&mut self, what: &str, seconds: u64) -> Result<String, String> {
        let end = std::time::Instant::now() + Duration::from_secs(seconds);
        loop {
            while let Some(l) = self.s.lines.get(self.seen) {
                self.seen += 1;
                self.came.push(Instant::now());
                if l.contains(what) {
                    return Ok(l.clone());
                }
                if ["FAILED", "KERNEL PANIC", "OPOS-RUN gpudesk"].iter().any(|w| l.contains(w)) {
                    return Err(format!("waiting for {what:?}: {}", l.trim()));
                }
            }
            if std::time::Instant::now() > end {
                return Err(format!("{what:?} was not said"));
            }
            let _ = self.s.wait_for(|_| true, Duration::from_millis(200));
        }
    }

    /// Has gpudesk do something, and waits until it is done; where its lines
    /// begin.
    fn order(&mut self, order: &str) -> Result<usize, String> {
        self.order_within(order, 90)
    }

    fn order_within(&mut self, order: &str, seconds: u64) -> Result<usize, String> {
        let from = self.s.lines.len();
        self.s.send_serial(&format!("{order}\n"))?;
        self.says_within(&format!("gpudesk: did {order}"), seconds)?;
        Ok(from)
    }

    /// The memory of all programs on the software adapter.
    fn memory(&mut self) -> Result<u64, String> {
        let from = self.order("figures")?;
        // (The software adapter is always the last.)
        let line = self.s.lines[from..].iter().rfind(|l| l.contains("gpudesk: adapter=")).ok_or("gpudesk told no figures")?;
        number(line, "memory=")
    }

    /// The same once it is no more than `empty`, or after [`GOES`]: a window
    /// that closes takes its program's last picture along until it is gone.
    fn memory_back(&mut self, empty: u64) -> Result<u64, String> {
        let end = Instant::now() + GOES;
        loop {
            let left = self.memory()?;
            if left <= empty || Instant::now() > end {
                return Ok(left);
            }
            sleep(Duration::from_millis(200));
        }
    }

    /// Starts a program and waits for its pictures; its client area.
    fn start(&mut self, (name, [l, t, w, h]): (&str, [i32; 4])) -> Result<Area, String> {
        self.order(&format!("start {name} {l} {t} {w} {h}"))?;
        self.pictures(name, 3)?;
        area(&self.says(&format!("{name}: shown="))?)
    }

    /// Waits until the program has presented that many more pictures.
    fn pictures(&mut self, name: &str, more: u64) -> Result<(), String> {
        let what = format!("{name}: shown=");
        let first = number(&self.says(&what)?, "shown=")?;
        while number(&self.says(&what)?, "shown=")? < first + more {}
        Ok(())
    }

    /// Has the program stand still, and holds its window against the host's
    /// picture; the largest difference.
    fn still(&mut self, name: &str) -> Result<u8, String> {
        self.order(&format!("key {name} {SPACE}"))?;
        let at = area(&self.says(&format!("{name}: still"))?)?;
        sleep(SETTLED);
        let shot = self.shot(&format!("{name}-still"))?;
        let want = native::picture(name, STILL, (at[2] - at[0]) as u32, (at[3] - at[1]) as u32);
        self.order(&format!("key {name} {SPACE}"))?;
        near(&shot, at, &want).map_err(|e| format!("{name}: {e}"))
    }

    /// Sizes a program's window by its lower right corner while it draws.
    fn pull(&mut self, name: &str, by: (i32, i32)) -> Result<(), String> {
        let [.., r, b] = area(&self.says(&format!("{name}: shown="))?)?;
        self.order(&format!("cursor {} {}", r + 2, b + 2))?;
        self.qmp.inject("btn:left:down")?;
        self.qmp.inject_paced(&format!("rel:{}:{}", by.0, by.1), PULLS, Duration::from_millis(30))?;
        self.shot(&format!("{name}-sizing"))?;
        self.qmp.inject("btn:left:up")?;
        let to = area(&self.says(&format!("{name}: sized"))?)?;
        let want = [r + by.0 * PULLS as i32, b + by.1 * PULLS as i32];
        if to[2..] != want { Err(format!("{name} was not sized: its corner went from {:?} to {:?}, not {want:?}", [r, b], &to[2..])) } else { Ok(()) }
    }

    /// Opens Task Manager from the launcher, which gives it the keyboard.
    fn task_manager(&mut self) -> Result<(), String> {
        self.qmp.inject("key:meta_l")?;
        self.says("opshell: launcher open")?;
        self.qmp.inject("type:task")?;
        sleep(SETTLED);
        self.qmp.inject("key:ret")?;
        self.says("taskmgr: ready")?;
        sleep(SETTLED);
        Ok(())
    }

    /// Ends a program through Task Manager, which is open and in front, as a
    /// person would.
    fn end_task(&mut self, name: &str) -> Result<(), String> {
        self.qmp.inject(&format!("type:{name}"))?;
        sleep(SETTLED);
        self.shot("task-manager")?;
        self.qmp.inject("key:delete")?;
        sleep(SETTLED);
        self.shot("end-task")?;
        self.qmp.inject("key:y")?;
        self.says(&format!("taskmgr: ended {name}.exe"))?;
        self.order(&format!("ended {name}"))?;
        Ok(())
    }

    /// What the screen shows, left in `gpu-apps-<check>-<name>.png`.
    fn shot(&mut self, name: &str) -> Result<Rgb, String> {
        let ppm = self.run.dir.join(format!("gpu-apps-{}.ppm", self.name));
        self.qmp.screendump(&ppm, "ppm")?;
        let img = png::decode_ppm(&fs::read(&ppm).map_err(|e| format!("reading {}: {e}", ppm.display()))?)?;
        let _ = fs::remove_file(&ppm);
        crate::write(&self.run.dir.join(format!("gpu-apps-{}-{name}.png", self.name)), &png::encode(&img))?;
        Ok(img)
    }
}

fn beside(desk: &mut Desk) -> Result<String, String> {
    let empty = desk.memory()?;
    let mut far = 0;
    let [cubes, particles, sized] = PLACES;
    for place in [particles, sized] {
        desk.start(place)?;
    }
    let without = desk.memory()?;
    desk.start(cubes)?;
    desk.order("cursor 1240 600")?;
    for (name, _) in PLACES {
        far = far.max(desk.still(name)?);
    }

    for ((name, _), by) in PLACES.into_iter().zip(PULL) {
        desk.pull(name, by)?;
    }
    desk.order("cursor 1240 600")?;
    for (name, _) in PLACES {
        far = far.max(desk.still(name)?);
    }

    // One hangs, and is ended.
    desk.order(&format!("key cubes {H}"))?;
    desk.says("cubes: hangs")?;
    for (name, _) in [particles, sized] {
        desk.pictures(name, 5).map_err(|e| format!("beside a program that hangs: {e}"))?;
    }
    desk.task_manager()?;
    desk.end_task("cubes")?;
    for (name, _) in [particles, sized] {
        desk.pictures(name, 5).map_err(|e| format!("after one was ended: {e}"))?;
    }
    // Its memory came back. (The others' does not change; the one that was
    // sized is told apart by ending it.)
    for (name, _) in [sized, particles] {
        desk.order(&format!("close {name}"))?;
        desk.order(&format!("ended {name}"))?;
    }
    let left = desk.memory_back(empty)?;
    if left > empty || without <= empty {
        return Err(format!("GPU memory: {empty} bytes before the programs, {without} with two, {left} after all"));
    }
    desk.start(cubes)?;
    far = far.max(desk.still("cubes")?);
    Ok(format!("Three programs beside each other, sized, hung and ended: within {far} in 255 of the host's pictures"))
}

fn long(desk: &mut Desk) -> Result<String, String> {
    let seconds = env::var("OPOS_GPU_LONG").ok().and_then(|v| v.parse().ok()).unwrap_or(LONG);
    let empty = desk.memory()?;
    let two = &PLACES[..2];
    for place in two {
        desk.start(*place)?;
    }
    let before = desk.memory()?;
    let start = Instant::now();
    let from = desk.order_within(&format!("churn {seconds}"), seconds + 60)?;
    let lines = desk.s.lines[from..desk.seen].to_vec();
    let came: Vec<Duration> = desk.came[from..].iter().map(|at| at.saturating_duration_since(start)).collect();
    let after = desk.memory()?;
    if after != before {
        return Err(format!("the programs' GPU memory went from {before} to {after} bytes"));
    }
    let mut report = format!("Two programs for {seconds} s beside an animating desktop");
    for (name, _) in two {
        let said = lines.iter().zip(&came).filter(|(l, _)| l.contains(&format!("{name}: shown=")));
        let shown = said.map(|(l, at)| Ok((*at, number(l, "shown=")?))).collect::<Result<Vec<_>, String>>()?;
        let pictures = went_on(&shown, came[came.len() - 1], seconds / 4).map_err(|e| format!("{name} did not go on all the time: {e}: {shown:.1?}"))?;
        report.push_str(&format!(", {name} {pictures} pictures"));
    }
    let rounds = lines.iter().find(|l| l.contains("churn rounds=")).map_or(Ok(0), |l| number(l, "rounds="))?;
    if rounds < seconds / 20 {
        return Err(format!("the desktop animated only {rounds} windows"));
    }
    for (name, _) in two {
        desk.still(name)?;
        desk.order(&format!("close {name}"))?;
        desk.order(&format!("ended {name}"))?;
    }
    let left = desk.memory_back(empty)?;
    if left > empty {
        return Err(format!("{left} bytes of GPU memory are left, {empty} were before"));
    }
    Ok(format!("{report}, {rounds} windows opened and closed"))
}

/// How many pictures came until `end`, where a program said at times how many
/// it had shown: at least `least`, and new ones all the time.
fn went_on(shown: &[(Duration, u64)], end: Duration, least: u64) -> Result<u64, String> {
    let (Some(first), Some(last)) = (shown.first(), shown.last()) else { return Err("it said nothing".into()) };
    if shown.windows(2).any(|w| w[1].1 <= w[0].1) {
        return Err("no new picture".into());
    }
    let times = || shown.iter().map(|s| s.0);
    let longest = times().chain([end]).zip([Duration::ZERO].into_iter().chain(times())).map(|(to, from)| to.saturating_sub(from)).max();
    if longest > Some(STALLED) {
        return Err(format!("nothing new for {:.1?}", longest.unwrap_or_default()));
    }
    let pictures = last.1 - first.1;
    if pictures < least { Err(format!("{pictures} pictures, not {least}")) } else { Ok(pictures) }
}

/// How far Task Manager may be from what the engines wrote themselves, in
/// percent of their time.
const ABOUT: u64 = 12;

fn figures(desk: &mut Desk) -> Result<String, String> {
    const LOAD: u64 = 60;
    desk.start(PLACES[1])?;
    desk.task_manager()?;
    // (Its answer comes when it is over.)
    desk.s.send_serial(&format!("load {LOAD} 25\n"))?;
    sleep(Duration::from_secs(8));
    // The first tab is the processes', the next the test engine's: Ctrl+Tab.
    let mut told = Vec::new();
    for page in ["engine", "software"] {
        desk.qmp.inject("key:ctrl:down key:tab key:ctrl:up")?;
        told.push(desk.says("taskmgr: gpu ")?);
        sleep(SETTLED);
        desk.shot(page)?;
    }
    desk.qmp.inject("key:ctrl:down key:tab key:ctrl:up")?;
    let [engine, software] = &told[..] else { return Err("two pages".into()) };
    if number(engine, "jobs=")? == 0 || number(software, "memory=")? < 1 << 20 {
        return Err(format!("no figures: {} and {}", engine.trim(), software.trim()));
    }
    sleep(SETTLED);
    desk.shot("processes")?;
    // A click on the heading "GPU" (from the screen's middle, where the mouse
    // starts) puts the process first that has the engine work.
    desk.qmp.inject("rel:-100:-163")?;
    desk.qmp.inject("btn:left:down")?;
    desk.qmp.inject("btn:left:up")?;
    let first = desk.says("taskmgr: by GPU: first ")?;
    if !first.contains("gpudesk.exe") || number(&first, "gpu_memory=")? == 0 {
        return Err(format!("the process with the engine is not told: {}", first.trim()));
    }
    desk.says("gpudesk: did load")?;
    // Held against the same time as the engine wrote it: how long a job takes
    // is the PC's affair, and it is no less than what was asked for.
    let mut report = String::from("Task Manager:");
    for (line, kinds) in [(engine, &[("graphics=", "graphics="), ("compute=", "compute="), ("copy=", "copy=")][..]), (&first, &[("gpu=", "graphics=")][..])] {
        desk.s.send_serial(&format!("busy {} {}\n", number(line, "from=")?, number(line, "to=")?))?;
        let wrote = desk.says("gpudesk: engine ")?;
        for (kind, its) in kinds {
            let (is, was) = (number(line, kind)?, number(&wrote, its)?);
            if is == 0 || is.abs_diff(was) > ABOUT {
                return Err(format!("the test engine was busy {was} % of the time, not {kind}{is}"));
            }
            report.push_str(&format!(" {kind}{is}% ({was}%)"));
        }
    }
    desk.order("close particles")?;
    desk.order("ended particles")?;
    Ok(format!("{report} of a test engine that is given work for {LOAD}, {} and {}% of the time (in brackets: by the times it wrote)", LOAD / 2, LOAD / 4))
}

/// The number after `key` in a line.
fn number(line: &str, key: &str) -> Result<u64, String> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)?.parse().ok()).ok_or(format!("no {key} in {line:?}"))
}

/// `client=left,top,right,bottom` of a line.
fn area(line: &str) -> Result<Area, String> {
    let all = line.split_whitespace().find_map(|w| w.strip_prefix("client=")).unwrap_or("");
    let v: Vec<i32> = all.split(',').filter_map(|n| n.parse().ok()).collect();
    v.try_into().map_err(|_| format!("no client area in {line:?}"))
}

/// Holds an area of the screen, but for the window's round corners, against a
/// picture; the largest difference of a channel, an error if above [`NEAR`].
fn near(shot: &Rgb, [l, t, r, b]: Area, want: &native::Picture) -> Result<u8, String> {
    if l < 0 || t < 0 || r > shot.width as i32 || b > shot.height as i32 {
        return Err(format!("({l}, {t}) to ({r}, {b}) is not all on the screen"));
    }
    let (mut most, mut wrong) = ((0, String::new()), 0);
    for (y, x) in (t..b).flat_map(|y| (l..r).map(move |x| (y, x))) {
        if y >= b - CORNER && (x < l + CORNER || x >= r - CORNER) {
            continue;
        }
        let (is, want) = (shot.pixel(x as u32, y as u32), want.at((x - l) as u32, (y - t) as u32));
        let far = is.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
        wrong += u32::from(far > NEAR);
        if far > most.0 {
            most = (far, format!("({}, {}) is {is:?}, not {want:?}", x - l, y - t));
        }
    }
    if wrong > 0 { Err(format!("{wrong} pixels are not the host's; {}", most.1)) } else { Ok(most.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of the checks alone (OPOS_GPU_APPS names it), on the image
    /// `cargo xtask iso` made:
    /// `cargo test -p xtask apps::tests::alone -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts QEMU"]
    fn alone() {
        let (q, dir) = (qemu::locate().unwrap(), crate::out_dir());
        let name = env::var("OPOS_GPU_APPS").unwrap_or_default();
        match some(&Run { q: &q, iso: &dir.join("opos.iso"), dir: &dir }, |n| name.is_empty() || n == name) {
            Ok(p) => println!("{}{}", p.report, p.lines.join("\n")),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_pixel_of_another_picture_is_seen() {
        let want = native::picture("gpuresize", 3, 60, 40);
        let mut shot = Rgb::new(80, 60);
        (0..40).for_each(|y| (0..60).for_each(|x| shot.set(x + 5, y + 7, want.at(x, y))));
        shot.set(5, 46, [1, 2, 3]); // in a round corner
        let at = [5, 7, 65, 47];
        assert_eq!(near(&shot, at, &want), Ok(0));
        let [r, g, b] = want.at(30, 20);
        shot.set(35, 27, [r ^ 1, g, b]);
        assert_eq!(near(&shot, at, &want), Ok(1));
        shot.set(35, 27, [r ^ 8, g, b]);
        assert!(near(&shot, at, &want).unwrap_err().starts_with("1 pixels"));
        assert!(near(&shot, [30, 7, 90, 47], &want).is_err());
    }

    /// Slow pictures are no stall, however few lines tell of them; a stall is
    /// one also where many lines came before it.
    #[test]
    fn a_program_that_stalls_is_seen() {
        let at = Duration::from_secs;
        let end = at(120);
        // One picture, then four, over and over: 28 lines in two minutes.
        let slow: Vec<_> = (0..28).map(|i| (at(2 + i * 17 / 4), 10 + i / 2 * 5 + i % 2)).collect();
        assert_eq!(went_on(&slow, end, 30), Ok(66));
        let fast: Vec<_> = (1..60).map(|i| (at(2 * i), 20 * i)).collect();
        assert_eq!(went_on(&fast, end, 30), Ok(1160));
        assert!(went_on(&fast[..40], end, 30).unwrap_err().starts_with("nothing new for 40"));
        assert!(went_on(&fast[20..], end, 30).unwrap_err().starts_with("nothing new for 42"));
        let gap: Vec<_> = fast.iter().filter(|s| !(at(50)..at(70)).contains(&s.0)).copied().collect();
        assert!(went_on(&gap, end, 30).unwrap_err().starts_with("nothing new for 22"));
        let few: Vec<_> = (1..12).map(|i| (at(10 * i), i)).collect();
        assert_eq!(went_on(&few, end, 30), Err("10 pictures, not 30".into()));
        let same: Vec<_> = fast.iter().map(|s| (s.0, s.1.min(400))).collect();
        assert!(went_on(&same, end, 30).is_err() && went_on(&[], end, 0).is_err());
    }

    #[test]
    fn lines_are_read() {
        let line = "[  12.3] cubes: shown=41 client=1,-2,30,40";
        assert_eq!((number(line, "shown="), area(line)), (Ok(41), Ok([1, -2, 30, 40])));
        assert!(number(line, "read=").is_err() && area("cubes: shown=41").is_err());
        let chains = |c: &str| unchanged(&["OPOS-CHAINS read=5 changed=0".into(), format!("OPOS-CHAINS read=7 changed={c}")]);
        assert_eq!(chains("0"), Ok(12));
        assert!(chains("1").is_err() && unchanged(&[]).is_err());
    }
}
