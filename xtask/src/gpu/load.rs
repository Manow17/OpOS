//! What goes on beside a game (`gpu/tests/chains/src/gpuload.rs`, Phase 9):
//! its late pictures while hogs want every processor, with Game Mode off and
//! on, and a hostile "game" that takes all it can get, which Task Manager
//! ends, opened and used with the keyboard, while another program's sound
//! goes on. Then Settings' page of Game Mode, with the keyboard too, and the
//! dock, which is away while a window in front covers the screen.

use super::frames::{self, MAY_BE_BUSY};
use super::{Part, Run};
use crate::qemu::{self, Display, Machine, Qmp, Session};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Of a game's pictures with Game Mode on, at most this many percent are
/// late, on a quiet PC.
const MAY_BE_LATE: f64 = 2.0;
/// The sound was there if at most every this many-th buffer came too late.
const GAPS: u64 = 10;

/// Called by the step `gpu`. The pictures are counted with no other machine
/// beside this one.
pub fn run(run: &Run) -> Result<Part, String> {
    let (busy, lines) = machine(run, "hogs", |b| b.hogs())?;
    let mut part = Part { report: format!("Beside a game: {}\n", late(&lines, busy)?), lines };
    let (hostile, settings) = std::thread::scope(|s| {
        let hostile = s.spawn(|| machine(run, "hostile", |b| b.hostile()));
        let settings = machine(run, "settings", |b| b.settings().and_then(|()| b.dock()));
        (hostile.join().unwrap_or_else(|_| Err("the harness's thread panicked".into())), settings)
    });
    let (opened, lines) = hostile?;
    let (gaps, buffers) = sound(&lines)?;
    part.report.push_str(&format!("A hostile game: the launcher came after {} ms, Task Manager ended the game, the sound stopped {gaps} times in {buffers} buffers\n", opened.as_millis()));
    part.lines.extend(lines);
    part.lines.extend(settings?.1);
    Ok(part)
}

/// Has `gpuload what` run, and `f` do its part; what that says, and the
/// machine's lines.
fn machine<T>(run: &Run, what: &str, f: impl FnOnce(&mut Beside) -> Result<T, String>) -> Result<(T, Vec<String>), String> {
    let port = qemu::free_port()?;
    let mut cmd = run.q.command(&Machine { iso: Some(run.iso.into()), qmp_port: Some(port), vars: run.dir.join(format!("gpu-load-{what}-vars.fd")), ..Machine::default() })?;
    cmd.args(qemu::usb_args_on(Display::VirtioGpu));
    let mut s = Session::start(cmd, None, false)?;
    let done = Qmp::connect(port).and_then(|qmp| {
        let mut b = Beside { s: &mut s, qmp, dir: run.dir };
        b.says("OPOS-SHELL-READY")?;
        b.s.send_serial(&format!("run gpuload.exe {what}\n"))?;
        let done = f(&mut b)?;
        b.says("gpuload: done")?;
        let l = b.says("OPOS-RUN gpuload.exe")?;
        if l.contains("exit=0x00000000") { Ok(done) } else { Err(l.trim().into()) }
    });
    s.kill();
    let (lines, stderr) = s.finish();
    let log = run.dir.join(format!("gpu-load-{what}-serial.log"));
    crate::write(&log, lines.join("\n").as_bytes())?;
    done.map(|d| (d, lines)).map_err(|e| format!("{what}: {e} (log: {}) {}", log.display(), stderr.trim()))
}

struct Beside<'a> {
    s: &'a mut Session,
    qmp: Qmp,
    dir: &'a Path,
}

impl Beside<'_> {
    /// How much of the PC others used while the pictures were counted.
    fn hogs(&mut self) -> Result<f64, String> {
        self.says("opshell: ready")?;
        let before = frames::times(self.s);
        self.says("OPOS-METRIC game_frames mode=off")?;
        self.says("game mode: gpugame")?;
        self.says("OPOS-METRIC game_frames mode=on")?;
        Ok(frames::others_share(before, frames::times(self.s)))
    }

    /// How long the launcher took beside the hostile game.
    fn hostile(&mut self) -> Result<Duration, String> {
        self.says("gpugame: takes all it can get")?;
        self.says("game mode: gpugame")?;
        sleep(Duration::from_secs(2));
        let start = Instant::now();
        self.launcher()?;
        let opened = start.elapsed();
        self.task_manager()?;
        // (It may say so before it is ready.)
        let marked = "taskmgr: gpugame.exe is in Game Mode";
        if !self.s.lines.iter().any(|l| l.contains(marked)) {
            self.says(marked)?;
        }
        self.end_the_game()?;
        Ok(opened)
    }

    fn launcher(&mut self) -> Result<(), String> {
        self.qmp.inject("key:meta_l")?;
        self.says("opshell: launcher open").map(|_| ())
    }

    /// Started from the launcher, which is open.
    fn task_manager(&mut self) -> Result<(), String> {
        self.qmp.inject("type:task")?;
        sleep(Duration::from_millis(500));
        self.qmp.inject("key:ret")?;
        self.says("taskmgr: ready").map(|_| ())
    }

    fn end_the_game(&mut self) -> Result<(), String> {
        self.qmp.inject("type:gpugame")?;
        sleep(Duration::from_millis(500));
        self.qmp.inject("key:delete")?;
        sleep(Duration::from_secs(1));
        self.qmp.inject("key:y")?;
        self.says("taskmgr: ended gpugame.exe")?;
        // Task Manager itself is closed again.
        sleep(Duration::from_millis(500));
        self.qmp.inject("key:alt:down key:f4 key:alt:up")
    }

    /// Whatever ends "covers the screen, in front" has the dock back, and
    /// what brings it again has it away.
    fn dock(&mut self) -> Result<(), String> {
        const AWAY: &str = "opshell: the dock is away";
        const BACK: &str = "opshell: the dock is back";
        self.says(AWAY)?;
        for (key, what, then) in [("m", "a window in front", [BACK, ""]), ("m", "closed again", [AWAY, ""]), ("z", "minimized for a while", [BACK, AWAY]), ("s", "a larger screen", [BACK, ""]), ("s", "the size as before", [AWAY, ""])] {
            sleep(Duration::from_millis(700));
            self.qmp.inject(&format!("key:{key}"))?;
            for said in then.iter().filter(|s| !s.is_empty()) {
                self.says(said).map_err(|e| format!("{what}: {e}"))?;
            }
        }
        // It hangs: the launcher comes all the same, and with it the dock.
        self.qmp.inject("key:h")?;
        sleep(Duration::from_secs(1));
        self.launcher()?;
        self.says(BACK)?;
        self.qmp.inject("key:esc")?;
        self.says(AWAY)?;
        self.launcher()?;
        self.says(BACK)?;
        self.task_manager()?;
        self.end_the_game()
    }

    /// The switch, a program put on the list, turned and taken off again.
    fn settings(&mut self) -> Result<(), String> {
        self.says("settings: ready")?;
        // The page looks for open programs once a second.
        self.says("calc: ready")?;
        sleep(Duration::from_secs(2));
        for (keys, said) in [
            ("key:spc", "settings: game mode off"),
            ("key:spc", "settings: game mode on"),
            // From the switch: the list, the open programs, Add.
            ("key:tab key:tab key:tab key:spc", "calc.exe: Always"),
            ("key:spc", "calc.exe: Never"),
        ] {
            sleep(Duration::from_millis(700));
            self.qmp.inject(keys)?;
            self.says(said)?;
        }
        sleep(Duration::from_millis(700));
        self.qmp.screendump(&self.dir.join("gpu-load-settings.png"), "png")?;
        self.qmp.inject("key:delete")?;
        self.says("calc.exe: as found")?;
        self.qmp.inject("key:alt:down key:f4 key:alt:up")
    }

    /// Waits for a line, or for a program's failure.
    fn says(&mut self, what: &str) -> Result<String, String> {
        let stop = [": FAILED", "OPOS-RUN gpuload.exe", "KERNEL PANIC"];
        let l = self.s.wait_for(|l| l.contains(what) || stop.iter().any(|s| l.contains(s)), Duration::from_secs(90));
        l.filter(|l| l.contains(what)).ok_or(format!("{what:?} was not said"))
    }
}

/// `key=` in a line.
fn number(line: &str, key: &str) -> Option<u64> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

/// What the lines say of the game's pictures. They are judged only if others
/// used little of the PC (`busy`, in percent).
fn late(lines: &[String], busy: f64) -> Result<String, String> {
    let read = |mode: &str| -> Result<(u64, u64, u64), String> {
        let l = lines.iter().find(|l| l.contains(&format!("OPOS-METRIC game_frames mode={mode} "))).ok_or(format!("no figures with Game Mode {mode}"))?;
        let get = |key| number(l, key).ok_or(format!("a line without {key}: {}", l.trim()));
        Ok((get("frames")?, get("late")?, get("longest_us")?))
    };
    let (off, on) = (read("off")?, read("on")?);
    let share = |(frames, late, _): (u64, u64, u64)| late as f64 * 100.0 / frames.max(1) as f64;
    let quiet = busy <= MAY_BE_BUSY;
    if quiet && (share(on) > MAY_BE_LATE || share(on) >= share(off)) {
        return Err(format!("with Game Mode {:.1}% of the pictures came late, without it {:.1}%", share(on), share(off)));
    }
    let tell = |(frames, late, longest): (u64, u64, u64)| format!("{late} of {frames} pictures late, the longest after {} ms", longest / 1000);
    Ok(format!("Game Mode off: {}; on: {} ({}{busy:.0}% of the PC used by others)", tell(off), tell(on), if quiet { "" } else { "not judged: " }))
}

/// How often the sound stopped, and of how many buffers: it must have gone on.
fn sound(lines: &[String]) -> Result<(u64, u64), String> {
    let l = lines.iter().find_map(|l| l.split_once("gpuload: the sound stopped ")).ok_or("the sound said nothing")?.1;
    let numbers: Vec<u64> = l.split_whitespace().filter_map(|w| w.parse().ok()).collect();
    let [gaps, buffers] = numbers[..] else { return Err(format!("not understood: the sound stopped {l}")) };
    if buffers == 0 || gaps * GAPS > buffers {
        return Err(format!("beside a hostile game the sound stopped {gaps} times in {buffers} buffers"));
    }
    Ok((gaps, buffers))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This part alone, on the image `cargo xtask iso` made:
    /// `cargo test -p xtask load::tests::alone -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts QEMU"]
    fn alone() {
        let (q, dir) = (qemu::locate().unwrap(), crate::out_dir());
        match run(&Run { q: &q, iso: &dir.join("opos.iso"), dir: &dir }) {
            Ok(p) => println!("{}", p.report),
            Err(e) => panic!("{e}"),
        }
    }

    fn lines(off: u32, on: u32) -> Vec<String> {
        let frames = |mode: &str, late: u32| format!("[ 9.1] OPOS-METRIC game_frames mode={mode} frames=360 late={late} longest_us=70000");
        vec![frames("off", off), frames("on", on)]
    }

    #[test]
    fn late_pictures_count_on_a_quiet_pc_only() {
        assert!(late(&lines(90, 2), 3.0).is_ok());
        assert!(late(&lines(90, 20), 3.0).is_err());
        assert!(late(&lines(0, 0), 3.0).is_err(), "Game Mode that changes nothing");
        assert!(late(&lines(0, 20), 60.0).unwrap().contains("not judged"));
        assert!(late(&lines(90, 2)[..1], 60.0).is_err());
    }

    #[test]
    fn a_sound_that_stops_is_heard() {
        let said = |gaps: u32| [format!("[12.0] gpuload: the sound stopped {gaps} times in 900 buffers")];
        assert_eq!(sound(&said(5)), Ok((5, 900)));
        assert!(sound(&said(500)).is_err());
        assert!(sound(&[]).is_err());
    }
}
