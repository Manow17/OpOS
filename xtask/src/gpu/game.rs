//! A game's windows (`gpu/tests/chains/src/gpugame.rs`, Phase 9): one that
//! covers the screen, whose pictures go there without being composed; all that
//! can come above it, which has the same frame composed; and windows inside
//! others that present. Every pixel of them is known, and compared. On either
//! display, with either renderer.

use super::chains::{Area, area, pictures};
use super::{Part, Run};
use crate::png::{self, Rgb};
use crate::qemu::{self, Display, Machine, Qmp, Session};
use std::fs;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The colours of `gpu/tests/chains/src/{picture,sys}.rs`.
const BLUE: u32 = 0x20_60E0;
const GREEN: u32 = 0x20_A040;
const RED: u32 = 0xE0_2020;
const GDI: [u8; 3] = [0xF0, 0x80, 0];
/// The window that M shows.
const MENU: Area = [300, 200, 540, 360];
/// Until then the screen must be as it is to be. (The software GPU shades a
/// window that fades in for seconds; with the CPU it is a few frames.)
const SETTLES: Duration = Duration::from_secs(15);
const AGAIN: Duration = Duration::from_millis(150);
/// How often two pictures in turn are looked at.
const TURNS: usize = 12;

const STRAIGHT: &str = "opcomp: a picture goes straight to the screen";
const COMPOSES: &str = "opcomp: composes again";

const MACHINES: [(Display, &str); 3] = [(Display::VirtioGpu, "cpu"), (Display::VirtioGpu, "gpu"), (Display::Vga, "cpu")];

/// Called by the step `gpu`.
pub fn run(run: &Run) -> Result<Part, String> {
    let (mut part, mut failed) = (Part::default(), Vec::new());
    for (&(display, renderer), done) in MACHINES.iter().zip(crate::par::map(&MACHINES, MACHINES.len(), |m| game(run, *m))) {
        match done {
            Ok(p) => {
                part.report.push_str(&p.report);
                part.lines.extend(p.lines);
            }
            Err(e) => failed.push(format!("{}, the {renderer} renderer: {e}", name(display))),
        }
    }
    if failed.is_empty() { Ok(part) } else { Err(failed.join("\n")) }
}

fn name(display: Display) -> &'static str {
    match display {
        Display::Vga => "vga",
        Display::VirtioGpu => "virtio",
    }
}

fn game(run: &Run, (display, renderer): (Display, &'static str)) -> Result<Part, String> {
    let (port, label) = (qemu::free_port()?, format!("{}-{renderer}", name(display)));
    let mut cmd = run.q.command(&Machine { iso: Some(run.iso.into()), qmp_port: Some(port), vars: run.dir.join(format!("gpu-game-{label}-vars.fd")), ..Machine::default() })?;
    cmd.args(qemu::usb_args_on(display));
    let mut s = Session::start(cmd, None, false)?;
    let done = Qmp::connect(port).and_then(|qmp| Looks { s: &mut s, qmp, run, display, label: &label, looked: 0 }.all(renderer));
    s.kill();
    let (lines, stderr) = s.finish();
    let log = run.dir.join(format!("gpu-game-{label}-serial.log"));
    crate::write(&log, lines.join("\n").as_bytes())?;
    let looked = done.and_then(|n| pictures(&lines).map(|_| n)).map_err(|e| format!("{e} (log: {}) {}", log.display(), stderr.trim()))?;
    let report = format!("A game's windows on {}, the {renderer} renderer: {looked} pictures of the screen, all as they must be\n", name(display));
    Ok(Part { report, lines })
}

struct Looks<'a> {
    s: &'a mut Session,
    qmp: Qmp,
    run: &'a Run<'a>,
    display: Display,
    label: &'a str,
    /// Pictures of the screen that were compared.
    looked: usize,
}

impl Looks<'_> {
    fn all(mut self, renderer: &str) -> Result<usize, String> {
        self.says("OPOS-SHELL-READY")?;
        self.s.send_serial(&format!("reg set HKLM\\SOFTWARE\\OpOS\\Gpu Renderer {renderer}\n"))?;
        self.says("OPOS-REG set Renderer")?;
        self.s.send_serial("run gpugame.exe\n")?;
        self.says("gpugame: covers the screen")?;
        self.above()?;
        self.key("spc")?;
        self.says("gpugame: two pictures in turn")?;
        self.in_turn()?;
        self.key("spc")?;
        for step in ["beside each other", "the other above", "moved", "sized", "one hidden", "shown again, the other closed", "a chain ended", "nothing but GDI"] {
            self.family(step)?;
        }
        let told = self.says("gpugame: one inside covers the screen")?;
        self.says(STRAIGHT)?;
        self.inside(&told, "inside-covers")?;
        self.key("spc")?;
        let told = self.says("gpugame: another above it")?;
        self.says(COMPOSES)?;
        self.inside(&told, "inside-covered")?;
        self.key("spc")?;
        self.says("gpugame: done")?;
        let l = self.says("OPOS-RUN gpugame.exe")?;
        if l.contains("exit=0x00000000") { Ok(self.looked) } else { Err(l.trim().into()) }
    }

    /// What comes above the picture that covers the screen, one after the
    /// other. Around each, and after it, the picture is whole.
    fn above(&mut self) -> Result<(), String> {
        self.says(STRAIGHT)?;
        let blue = |x, y| pattern(BLUE, x, y);
        self.whole("covers", blue)?;
        let Rgb { width, height, .. } = self.shot()?;
        let (w, h) = (width as i32, height as i32);

        self.key("m")?;
        self.says("gpugame: the menu is open")?;
        self.says(COMPOSES)?;
        self.part("menu", grown(MENU, 60), blue, |img| at(img, 420, 280) == GDI)?;
        self.key("m")?;
        self.says(STRAIGHT)?;
        self.whole("menu-closed", blue)?;

        self.key("n")?;
        self.says(COMPOSES)?;
        self.part("notification", [w / 2, 0, w, h / 2], blue, |_| true)?;
        self.says(STRAIGHT)?;
        self.whole("notification-gone", blue)?;

        self.key("volumeup")?;
        self.says(COMPOSES)?;
        self.part("volume", [0, h / 2, w, h], blue, |_| true)?;
        self.says(STRAIGHT)?;
        self.whole("volume-gone", blue)?;

        // The desktop's own window takes the front, and the dock is back.
        self.key("meta_l")?;
        self.says("opshell: launcher open")?;
        self.part("launcher", [0, 0, w, h], blue, |_| true)?;
        self.key("esc")?;
        self.says(STRAIGHT)?;
        self.whole("launcher-closed", blue)?;

        // Where the screen draws the pointer nothing else changes.
        self.key("c")?;
        self.says("gpugame: the pointer is there")?;
        if self.display == Display::Vga {
            self.says(COMPOSES)?;
            self.part("pointer", grown([w / 2, h / 2, w / 2, h / 2], 48), blue, |_| true)?;
        } else {
            self.whole("pointer", blue)?;
        }
        self.key("c")?;
        self.says("gpugame: the pointer is away")?;
        if self.display == Display::Vga {
            self.says(STRAIGHT)?;
        }
        self.whole("pointer-away", blue)
    }

    /// Never a part of one and a part of the other, composed or not. (VGA's
    /// memory is written while it is looked at: there nothing can be said.)
    fn in_turn(&mut self) -> Result<(), String> {
        if self.display == Display::Vga {
            return Ok(());
        }
        for i in 0..TURNS {
            if i == TURNS / 2 {
                self.key("volumeup")?;
                self.says(COMPOSES)?;
            }
            let img = self.shot()?;
            let color = if at(&img, 0, 0) == pattern(BLUE, 0, 0) { BLUE } else { GREEN };
            let (w, h) = (img.width as i32, img.height as i32);
            let room = if i < TURNS / 2 { None } else { Some([0, h / 2, w, h]) };
            if let Err(e) = self.compare(&img, room, |x, y| pattern(color, x, y)) {
                self.keep("in-turn", &img)?;
                return Err(format!("look {i} at two pictures in turn: {e}"));
            }
            sleep(Duration::from_millis(37));
        }
        self.says(STRAIGHT).map(|_| ())
    }

    /// The windows inside one, as the program tells of them.
    fn family(&mut self, step: &str) -> Result<(), String> {
        let told = self.says(&format!("gpugame: {step}"))?;
        self.inside(&told, &step.replace([' ', ','], "-"))?;
        self.key("spc")
    }

    fn inside(&mut self, told: &str, name: &str) -> Result<(), String> {
        let (client, layers) = (area(told)?, layers(told)?);
        let [l, t, r, b] = client;
        let whole = l == 0 && t == 0;
        // (A framed window's lower corners are round.)
        let round = |x: i32, y: i32| !whole && y >= b - t - 8 && (x < 8 || x >= r - l - 8);
        self.settles(name, |img| differs(img, client, |x, y| if round(x - l, y - t) { at(img, x, y) } else { seen(&layers, x - l, y - t) }))
            .map_err(|e| format!("{e}: {}", told.trim()))
    }

    /// Waits for a line, or for the program's failure.
    fn says(&mut self, what: &str) -> Result<String, String> {
        let stop = ["gpugame: FAILED", "cannot start gpugame", "OPOS-RUN gpugame.exe", "KERNEL PANIC"];
        let l = self.s.wait_for(|l| l.contains(what) || stop.iter().any(|s| l.contains(s)), Duration::from_secs(90));
        l.filter(|l| l.contains(what)).ok_or(format!("{what:?} was not said"))
    }

    fn key(&mut self, key: &str) -> Result<(), String> {
        self.qmp.inject(&format!("key:{key}"))
    }

    fn shot(&mut self) -> Result<Rgb, String> {
        let ppm = self.run.dir.join(format!("gpu-game-{}.ppm", self.label));
        self.qmp.screendump(&ppm, "ppm")?;
        let img = png::decode_ppm(&fs::read(&ppm).map_err(|e| format!("reading {}: {e}", ppm.display()))?)?;
        let _ = fs::remove_file(&ppm);
        Ok(img)
    }

    /// Keeps the picture for a person to look at. (Not every one: this takes
    /// longer than to look, and a notification is soon gone.)
    fn keep(&self, name: &str, img: &Rgb) -> Result<(), String> {
        crate::write(&self.run.dir.join(format!("gpu-game-{}-{name}.png", self.label)), &png::encode(img))
    }

    /// Looks until nothing is `wrong` any more. (The compositor says what it
    /// does before the screen has it.)
    fn settles(&mut self, name: &str, wrong: impl Fn(&Rgb) -> Option<Area>) -> Result<(), String> {
        let mut patience = Patience::new(SETTLES);
        loop {
            let (img, last) = patience.look(|| self.shot());
            let img = img?;
            let Some(w) = wrong(&img) else {
                self.keep(name, &img)?;
                break;
            };
            if last {
                self.keep(name, &img)?;
                return Err(format!("{name}: {w:?} is not as it must be"));
            }
            sleep(AGAIN);
        }
        self.looked += 1;
        Ok(())
    }

    /// The whole screen is the picture.
    fn whole(&mut self, name: &str, want: impl Fn(i32, i32) -> [u8; 3]) -> Result<(), String> {
        self.settles(name, |img| differs(img, all(img), &want))
    }

    /// Something comes to be seen in `room`, until it is `there`; everywhere
    /// else is the picture, at every look.
    fn part(&mut self, name: &str, room: Area, want: impl Fn(i32, i32) -> [u8; 3], there: impl Fn(&Rgb) -> bool) -> Result<(), String> {
        let mut patience = Patience::new(SETTLES);
        loop {
            let (img, late) = patience.look(|| self.shot());
            let img = img?;
            let same = self.compare(&img, Some(room), &want);
            let seen = differs(&img, room, &want).is_some() && there(&img);
            if same.is_err() || seen || late {
                self.keep(name, &img)?;
            }
            same.map_err(|e| format!("{name}: {e}"))?;
            if seen {
                return Ok(());
            }
            if late {
                return Err(format!("{name}: it is not above the picture"));
            }
            sleep(AGAIN);
        }
    }

    /// The picture as it is now, but for `room`.
    fn compare(&mut self, img: &Rgb, room: Option<Area>, want: impl Fn(i32, i32) -> [u8; 3]) -> Result<(), String> {
        self.looked += 1;
        let free = |x: i32, y: i32| room.is_some_and(|[l, t, r, b]| (l..r).contains(&x) && (t..b).contains(&y));
        let wrong = differs(img, all(img), |x, y| if free(x, y) { at(img, x, y) } else { want(x, y) });
        wrong.map_or(Ok(()), |w| Err(format!("{w:?} is not the picture's")))
    }
}

/// How long to look for something. What a look itself takes does not count:
/// QEMU writes the picture into a file, and while a busy disk holds that up,
/// for seconds, the machine stands still. So the last look is at a picture
/// taken after the whole time, never at one from before.
struct Patience {
    left: Duration,
    /// When the last look ended.
    since: Instant,
}

impl Patience {
    fn new(left: Duration) -> Patience {
        Patience { left, since: Instant::now() }
    }

    /// What `look` sees, and whether that was the last time.
    fn look<T>(&mut self, look: impl FnOnce() -> T) -> (T, bool) {
        self.left = self.left.saturating_sub(self.since.elapsed());
        let seen = look();
        self.since = Instant::now();
        (seen, self.left.is_zero())
    }
}

fn all(img: &Rgb) -> Area {
    [0, 0, img.width as i32, img.height as i32]
}

/// The smallest rectangle with all pixels of `area` that are not as wanted.
fn differs(img: &Rgb, [l, t, r, b]: Area, want: impl Fn(i32, i32) -> [u8; 3]) -> Option<Area> {
    let wrong = (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).filter(|&(x, y)| at(img, x, y) != want(x, y));
    wrong.fold(None, |a: Option<Area>, (x, y)| {
        let a = a.unwrap_or([x, y, x, y]);
        Some([a[0].min(x), a[1].min(y), a[2].max(x + 1), a[3].max(y + 1)])
    })
}

fn at(img: &Rgb, x: i32, y: i32) -> [u8; 3] {
    let inside = |v: i32, max: u32| (0..max as i32).contains(&v);
    if inside(x, img.width) && inside(y, img.height) { img.pixel(x as u32, y as u32) } else { [0; 3] }
}

fn grown([l, t, r, b]: Area, by: i32) -> Area {
    [l - by, t - by, r + by, b + by]
}

/// The program's picture of a colour.
fn pattern(color: u32, x: i32, y: i32) -> [u8; 3] {
    let (x, y) = (x as u32, y as u32);
    let v = color ^ ((x & 15) << 16 | (y & 15) << 8 | ((x >> 4) ^ (y >> 4)) & 15);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// A window inside another; None: it does not present.
type Layer = (Option<u32>, Area);

/// `blue:left,top,right,bottom` and the like in a line, the lowest first.
fn layers(line: &str) -> Result<Vec<Layer>, String> {
    let one = |word: &str| -> Option<Layer> {
        let (name, place) = word.split_once(':')?;
        let color = match name {
            "blue" => Some(BLUE),
            "green" => Some(GREEN),
            "red" => Some(RED),
            "gdi" => None,
            _ => return None,
        };
        Some((color, area(&format!("client={place}")).ok()?))
    };
    let all: Vec<Layer> = line.split_whitespace().filter_map(one).collect();
    if all.is_empty() { Err(format!("no windows in {line:?}")) } else { Ok(all) }
}

/// What is to be seen at a point of the client area.
fn seen(layers: &[Layer], x: i32, y: i32) -> [u8; 3] {
    let top = layers.iter().rfind(|(_, [l, t, r, b])| (*l..*r).contains(&x) && (*t..*b).contains(&y));
    match top {
        Some((Some(color), [l, t, ..])) => pattern(*color, x - l, y - t),
        _ => GDI,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This part alone, on the image `cargo xtask iso` made:
    /// `cargo test -p xtask game::tests::alone -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts QEMU"]
    fn alone() {
        let (q, dir) = (qemu::locate().unwrap(), crate::out_dir());
        match run(&Run { q: &q, iso: &dir.join("opos.iso"), dir: &dir }) {
            Ok(p) => println!("{}", p.report),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_long_look_is_not_the_last() {
        let ms = Duration::from_millis;
        let mut p = Patience::new(ms(20));
        assert!(!p.look(|| sleep(ms(40))).1);
        assert!(!p.look(|| ()).1);
        sleep(ms(30));
        assert!(p.look(|| ()).1);
    }

    #[test]
    fn layers_are_read_and_seen() {
        let all = layers("[ 12.3] gpugame: moved: client=1,2,30,40 gdi:0,0,29,38 blue:2,3,20,20 gdi:5,5,8,8").unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!((seen(&all, 0, 0), seen(&all, 6, 6)), (GDI, GDI));
        assert_eq!((seen(&all, 2, 3), seen(&all, 19, 19)), (pattern(BLUE, 0, 0), pattern(BLUE, 17, 16)));
        assert!(layers("gpugame: moved").is_err());
    }

    #[test]
    fn a_wrong_pixel_is_found() {
        let mut img = Rgb::new(64, 40);
        (0..40).for_each(|y| (0..64).for_each(|x| img.set(x, y, pattern(RED, x as i32, y as i32))));
        let look = |img: &Rgb| differs(img, [0, 0, 64, 40], |x, y| pattern(RED, x, y));
        assert_eq!(look(&img), None);
        // Two of the pictures beside each other, and one moved by a pixel.
        img.set(33, 7, pattern(BLUE, 33, 7));
        img.set(12, 9, pattern(RED, 13, 9));
        assert_eq!(look(&img), Some([12, 7, 34, 10]));
    }
}
