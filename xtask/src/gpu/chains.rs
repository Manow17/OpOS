//! Windows that present whole pictures (`gpu/tests/chains`): the desktop
//! with windows that present beside each other, one whose program hangs and
//! one that is sized. The compositor checks each picture before and after it
//! reads it; here the screen is looked at. With either renderer. Piece 15's.

use super::waits::checked;
use super::{Part, Run};
use crate::png::{self, Rgb};
use crate::qemu::{self, Machine, Qmp, Session};
use std::fs;
use std::thread::sleep;
use std::time::Duration;

/// The colours and sizes of `gpu/tests/chains/src/{picture,raw}.rs`.
const BLUE: [u8; 3] = [0x20, 0x60, 0xE0];
const GREEN: [u8; 3] = [0x20, 0xA0, 0x40];
/// What GDI fills the windows with (`sys.rs`).
const GDI: [u8; 3] = [0xF0, 0x80, 0];
const BORDER: [u8; 3] = [0xFF, 0, 0xFF];
const GREY: [u8; 3] = [0x30; 3];
const WHITE: [u8; 3] = [0xFF; 3];
const BAR: usize = 20;
/// The second window's client area: its place and size are given to
/// CreateWindow, inside a frame of Windows' sizes.
const SECOND: [i32; 4] = [700, 60, 420, 300];
/// Longer than any animation of the desktop.
const SETTLED: Duration = Duration::from_millis(900);
/// Fewer pictures than this were hardly a test.
const ENOUGH: u64 = 200;

/// The compositor's renderers; each has a machine of its own.
const RENDERERS: [&str; 2] = ["cpu", "gpu"];

/// Called by the step `gpu`.
pub fn run(run: &Run) -> Result<Part, String> {
    let (mut part, mut failed) = (Part::default(), Vec::new());
    for (renderer, done) in RENDERERS.iter().zip(crate::par::map(&RENDERERS, RENDERERS.len(), |r| desktop(run, r))) {
        match done {
            Ok(p) => {
                part.report.push_str(&p.report);
                part.lines.extend(p.lines);
            }
            Err(e) => failed.push(format!("the {renderer} renderer: {e}")),
        }
    }
    if !failed.is_empty() {
        return Err(failed.join("\n"));
    }
    part.lines.extend(["15-pictures-never-change-while-read", "15-ready-never-comes", "15-sized-while-presenting"].map(checked));
    Ok(part)
}

/// The whole of it, drawn by `renderer`.
fn desktop(run: &Run, renderer: &'static str) -> Result<Part, String> {
    let port = qemu::free_port()?;
    let cmd = run.q.command(&Machine { iso: Some(run.iso.into()), qmp_port: Some(port), vars: run.dir.join(format!("gpu-chains-{renderer}-vars.fd")), ..Machine::default() })?;
    let mut s = Session::start(cmd, None, false)?;
    let done = Qmp::connect(port).and_then(|qmp| Looks { s: &mut s, qmp, run, renderer }.all());
    s.kill();
    let (lines, stderr) = s.finish();
    let log = run.dir.join(format!("gpu-chains-{renderer}-serial.log"));
    crate::write(&log, lines.join("\n").as_bytes())?;
    let read = done.and_then(|()| drawn_by(&lines, renderer)).and_then(|()| pictures(&lines)).map_err(|e| {
        let said: Vec<&str> = lines.iter().filter(|l| ["gpuchain: FAILED", "changed while", "is lost", "panic"].iter().any(|w| l.contains(w))).map(|l| l.trim()).take(8).collect();
        format!("{e} (log: {}) {}\n{}", log.display(), stderr.trim(), said.join("\n"))
    })?;
    let mut report = format!("Windows with chains, the {renderer} renderer: {read} pictures read by the compositor, none changed\n");
    for metric in lines.iter().filter_map(|l| l.split_once("OPOS-METRIC ")) {
        report.push_str(&format!("  [{renderer}] {}\n", metric.1));
    }
    Ok(Part { report, lines })
}

/// Whether that renderer drew, to the end.
fn drawn_by(lines: &[String], renderer: &str) -> Result<(), String> {
    let said = |what: &str| lines.iter().any(|l| l.contains(what));
    if said("opcomp: the GPU renderer draws") != (renderer == "gpu") || said("renderer is lost") {
        return Err(format!("the {renderer} renderer did not draw it all"));
    }
    Ok(())
}

/// What the compositor said of the pictures it read: how many.
pub fn pictures(lines: &[String]) -> Result<u64, String> {
    let (mut read, mut changed) = (0, 0);
    for l in lines.iter().filter_map(|l| l.split_once("OPOS-CHAINS ")) {
        let number = |key: &str| l.1.split_whitespace().find_map(|w| w.strip_prefix(key)?.parse::<u64>().ok()).ok_or(format!("a line without {key}: {}", l.1));
        read += number("read=")?;
        changed += number("changed=")?;
    }
    if changed > 0 {
        return Err(format!("{changed} of {read} pictures changed while the compositor read them"));
    }
    if read < ENOUGH {
        return Err(format!("the compositor read only {read} pictures"));
    }
    Ok(read)
}

struct Looks<'a> {
    s: &'a mut Session,
    qmp: Qmp,
    run: &'a Run<'a>,
    renderer: &'static str,
}

/// A rectangle on the screen: left, top, right, bottom.
pub type Area = [i32; 4];

impl Looks<'_> {
    /// The program's parts, one after the other.
    fn all(&mut self) -> Result<(), String> {
        self.s.wait_for(|l| l.contains("OPOS-SHELL-READY"), Duration::from_secs(120)).ok_or("the shell did not start")?;
        self.s.send_serial(&format!("reg set HKLM\\SOFTWARE\\OpOS\\Gpu Renderer {}\n", self.renderer))?;
        self.s.wait_for(|l| l.contains("OPOS-REG set Renderer"), Duration::from_secs(20)).ok_or("the registry did not take the value")?;
        self.s.send_serial("run gpuchain.exe\n")?;

        let first = area(&self.says("gpuchain: two windows")?)?;
        sleep(SETTLED);
        let shot = self.shot("two")?;
        framed(&shot, first, BLUE).map_err(|e| format!("the first window: {e}"))?;
        let mut bar = one_bar(&shot, SECOND)?;
        self.space()?;

        let hung = area(&self.says("gpuchain: hangs")?)?;
        self.says("gpuchain: one hangs")?;
        sleep(SETTLED);
        let shot = self.shot("hung")?;
        framed(&shot, hung, GREEN).map_err(|e| format!("the window of the program that hangs: {e}"))?;
        framed(&shot, first, BLUE).map_err(|e| format!("the window beside it: {e}"))?;
        // The others go on, and the desktop answers.
        sleep(Duration::from_millis(200));
        if same(&shot, &self.shot("hung-later")?, first) {
            return Err("the window beside a program that hangs stands still".into());
        }
        self.qmp.inject("key:meta_l")?;
        self.says("opshell: launcher open")?;
        self.qmp.inject("key:esc")?;
        sleep(SETTLED);
        // The new window took the focus: a click gives it back to the first,
        // which lies left of the pointer (it starts in the screen's middle).
        self.qmp.inject("rel:-200:0")?;
        self.qmp.inject("btn:left:down")?;
        self.qmp.inject("btn:left:up")?;
        sleep(SETTLED);
        self.shot("clicked")?;
        self.space()?;
        self.says("gpuchain: it was killed")?;
        sleep(SETTLED);
        if framed(&self.shot("killed")?, hung, GREEN).is_ok() {
            return Err("the window of a killed program still shows".into());
        }
        self.space()?;

        // What GDI drew shows while no picture was ever ready, and after the
        // chain.
        let third = area(&self.says("gpuchain: none is ready")?)?;
        sleep(SETTLED);
        filled(&self.shot("none-ready")?, third).map_err(|e| format!("a window whose first picture never came: {e}"))?;
        self.space()?;
        self.says("gpuchain: the first is ready")?;
        sleep(SETTLED);
        framed(&self.shot("first-ready")?, third, GREEN).map_err(|e| format!("a window's first picture: {e}"))?;
        self.space()?;
        self.says("gpuchain: its chain ended")?;
        sleep(SETTLED);
        filled(&self.shot("ended")?, third).map_err(|e| format!("a window whose chain ended: {e}"))?;
        self.space()?;

        let sized = area(&self.says("gpuchain: sized")?)?;
        sleep(SETTLED);
        let shot = self.shot("sized")?;
        framed(&shot, sized, BLUE).map_err(|e| format!("the window that was sized: {e}"))?;
        // It moves on between the pictures, and is behind the frame for a
        // moment only.
        for n in 0..5 {
            bar |= one_bar(&if n == 0 { shot.clone() } else { self.shot("bar")? }, SECOND)?;
            if bar {
                break;
            }
            sleep(Duration::from_millis(150));
        }
        if !bar {
            return Err("the second window never shows its bar".into());
        }
        self.space()?;
        let stretched = area(&self.says("gpuchain: stretched")?)?;
        sleep(SETTLED);
        framed(&self.shot("stretched")?, stretched, BLUE).map_err(|e| format!("the picture of another size: {e}"))?;
        self.space()?;

        self.says("gpuchain: done")?;
        let l = self.s.wait_for(|l| l.contains("OPOS-RUN gpuchain.exe"), Duration::from_secs(20)).ok_or("gpuchain did not end")?;
        if !l.contains("exit=0x00000000") {
            return Err(l.trim().into());
        }
        Ok(())
    }

    /// Waits for a line, or for the program's failure.
    fn says(&mut self, what: &str) -> Result<String, String> {
        let l = self.s.wait_for(|l| l.contains(what) || l.contains("gpuchain: FAILED") || l.contains("OPOS-RUN gpuchain.exe") || l.contains("KERNEL PANIC"), Duration::from_secs(90));
        l.filter(|l| l.contains(what)).ok_or(format!("{what:?} was not said"))
    }

    fn space(&mut self) -> Result<(), String> {
        self.qmp.inject("key:spc")
    }

    /// What the screen shows, left in `gpu-chains-<renderer>-<name>.png`.
    fn shot(&mut self, name: &str) -> Result<Rgb, String> {
        let ppm = self.run.dir.join(format!("gpu-chains-{}.ppm", self.renderer));
        self.qmp.screendump(&ppm, "ppm")?;
        let img = png::decode_ppm(&fs::read(&ppm).map_err(|e| format!("reading {}: {e}", ppm.display()))?)?;
        let _ = fs::remove_file(&ppm);
        crate::write(&self.run.dir.join(format!("gpu-chains-{}-{name}.png", self.renderer)), &png::encode(&img))?;
        Ok(img)
    }
}

/// `client=left,top,right,bottom` of a line.
pub fn area(line: &str) -> Result<Area, String> {
    let bad = || format!("no client area in {line:?}");
    let all = line.split_whitespace().find_map(|w| w.strip_prefix("client=")).ok_or_else(bad)?;
    let v: Vec<i32> = all.split(',').filter_map(|n| n.parse().ok()).collect();
    v.try_into().map_err(|_| bad())
}

fn at(img: &Rgb, x: i32, y: i32) -> [u8; 3] {
    let inside = |v: i32, max: u32| (0..max as i32).contains(&v);
    if inside(x, img.width) && inside(y, img.height) { img.pixel(x as u32, y as u32) } else { [0; 3] }
}

/// Whether a picture fills the area: its border at each side, its square in
/// the middle.
fn framed(img: &Rgb, [l, t, r, b]: Area, color: [u8; 3]) -> Result<(), String> {
    let (x, y) = ((l + r) / 2, (t + b) / 2);
    for (what, x, y, want) in [("the middle", x, y, color), ("the left side", l + 1, y, BORDER), ("the top", x, t + 1, BORDER), ("the right side", r - 2, y, BORDER), ("the bottom", x, b - 2, BORDER)] {
        let is = at(img, x, y);
        if is != want {
            return Err(format!("{what} is {is:02x?} at ({x}, {y}), not {want:02x?}"));
        }
    }
    Ok(())
}

/// Whether the area shows what GDI drew, all of it but the window's round
/// corners.
fn filled(img: &Rgb, [l, t, r, b]: Area) -> Result<(), String> {
    const CORNER: i32 = 8;
    let round = |x: i32, y: i32| y >= b - CORNER && (x < l + CORNER || x >= r - CORNER);
    let wrong = (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).find(|&(x, y)| !round(x, y) && at(img, x, y) != GDI);
    wrong.map_or(Ok(()), |(x, y)| Err(format!("({x}, {y}) is {:02x?}, not GDI's {GDI:02x?}", at(img, x, y))))
}

/// Whether the window's rows, away from its frame, are grey but for one bar
/// at the same place in all; true: the bar is there, and not under the frame.
fn one_bar(img: &Rgb, [x, y, cx, cy]: [i32; 4]) -> Result<bool, String> {
    const FRAME: i32 = 12;
    let row = |y: i32| -> Vec<[u8; 3]> { (x + FRAME..x + cx - FRAME).map(|x| at(img, x, y)).collect() };
    let middle = row(y + cy / 2);
    let white: Vec<usize> = (0..middle.len()).filter(|&i| middle[i] == WHITE).collect();
    let in_one = white.windows(2).all(|w| w[1] == w[0] + 1);
    // (Part of it may be under the frame's edge.)
    let whole = white.len() == BAR || white.first() == Some(&0) || white.last() == Some(&(middle.len() - 1)) || white.is_empty();
    if !in_one || !whole || middle.iter().any(|p| *p != GREY && *p != WHITE) {
        return Err(format!("the second window shows more than one bar: {} white pixels in a row", white.len()));
    }
    match (y + 48..y + cy - FRAME).find(|&y| row(y) != middle) {
        Some(y) => Err(format!("row {y} of the second window is not like its middle")),
        None => Ok(!white.is_empty()),
    }
}

/// Whether nothing changed in the area.
fn same(a: &Rgb, b: &Rgb, [l, t, r, bottom]: Area) -> bool {
    (t..bottom).all(|y| (l..r).all(|x| at(a, x, y) == at(b, x, y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This part alone, on the image `cargo xtask iso` made:
    /// `cargo test -p xtask chains::tests::alone -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts QEMU"]
    fn alone() {
        let (q, dir) = (qemu::locate().unwrap(), crate::out_dir());
        match run(&Run { q: &q, iso: &dir.join("opos.iso"), dir: &dir }) {
            Ok(p) => println!("{}{}", p.report, p.lines.iter().filter(|l| l.contains("OPOS-CHECKED")).cloned().collect::<Vec<_>>().join("\n")),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_bar_too_many_is_seen() {
        let mut img = Rgb::new(200, 100);
        let paint = |img: &mut Rgb, x0: u32, x1: u32, c: [u8; 3]| (0..100).for_each(|y| (x0..x1).for_each(|x| img.set(x, y, c)));
        paint(&mut img, 0, 200, GREY);
        assert_eq!(one_bar(&img, [0, 0, 200, 100]), Ok(false));
        paint(&mut img, 60, 80, WHITE);
        assert_eq!(one_bar(&img, [0, 0, 200, 100]), Ok(true));
        img.set(150, 70, WHITE);
        assert!(one_bar(&img, [0, 0, 200, 100]).is_err());
        paint(&mut img, 0, 200, GREY);
        paint(&mut img, 60, 80, WHITE);
        paint(&mut img, 87, 107, WHITE);
        assert!(one_bar(&img, [0, 0, 200, 100]).is_err());
    }

    #[test]
    fn a_picture_left_behind_is_seen() {
        let mut img = Rgb::new(60, 50);
        (0..50).for_each(|y| (0..60).for_each(|x| img.set(x, y, GDI)));
        img.set(1, 49, BORDER); // in a round corner
        assert!(filled(&img, [0, 0, 60, 50]).is_ok());
        img.set(30, 49, BORDER);
        assert!(filled(&img, [0, 0, 60, 50]).is_err());
    }

    #[test]
    fn changed_pictures_and_too_few_fail() {
        let line = |s: &str| vec![s.to_string()];
        assert_eq!(pictures(&line("[x] OPOS-CHAINS read=500 changed=0")), Ok(500));
        assert!(pictures(&line("OPOS-CHAINS read=500 changed=1")).is_err());
        assert!(pictures(&line("OPOS-CHAINS read=5 changed=0")).is_err());
        assert!(pictures(&[]).is_err());
    }

    #[test]
    fn an_area_is_read() {
        assert_eq!(area("gpuchain: sized: client=1,-2,30,40"), Ok([1, -2, 30, 40]));
        assert!(area("gpuchain: sized").is_err());
    }
}
