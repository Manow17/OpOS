//! The probe stick (`opos.probe`): `cargo xtask probe stick` makes it,
//! `cargo xtask probe FILE...` turns what it showed into a recording for
//! `opos-xe-model`, and [`run`] is its test in QEMU, where no byte of any
//! disk may change.

mod code;
mod picture;
mod plane;

use crate::qemu::{self, Bus, Disk, Machine, Qemu, Qmp, Session};
use opos_bootinfo::BAD_WORDS;
use opos_probe::registers::GROUPS;
use opos_probe::text::{Fault, Pages, recording};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The kernel's words on the stick.
const CMDLINE: (&str, &[u8]) = ("OPOS/CMDLINE.TXT", b"opos.probe");
/// What the probe says with each page.
const SHOWS: &str = "OPOS-PROBE page ";
/// What the ISO's files have to hold for it to become a stick: an older
/// loader or kernel would start OpOS as usual, and open the PC's disks.
const HOLD: [(&str, &[&str]); 2] = [("EFI/BOOT/BOOTX64.EFI", &[BAD_WORDS]), ("OPOS/KERNEL.ELF", &[BAD_WORDS, SHOWS])];

pub fn command(args: &[String]) -> Result<(), String> {
    match args {
        [] => Err("probe takes `stick`, or the files with what the probe showed".into()),
        [word] if word == "stick" => {
            let dir = crate::out_dir();
            let stick = make_stick(&dir.join("opos.iso"), &dir.join("opos-probe.iso"))?;
            println!("{}", stick.display());
            Ok(())
        }
        [word] if word == "test" => {
            let (q, dir) = (qemu::locate()?, crate::out_dir());
            let iso = dir.join("opos.iso");
            crate::stick::run(&q, &iso, &dir)?;
            run(&q, &iso, &dir).map(|_| ())
        }
        files => read_files(files),
    }
}

/// Writes the probe's image: the ISO with the kernel's words on it.
fn make_stick(iso: &Path, to: &Path) -> Result<PathBuf, String> {
    let image = crate::read(iso).map_err(|e| format!("{e} (`cargo xtask iso` makes it)"))?;
    crate::write(to, &as_stick(image)?)?;
    Ok(to.to_path_buf())
}

fn as_stick(mut image: Vec<u8>) -> Result<Vec<u8>, String> {
    for (path, texts) in HOLD {
        let file = crate::iso::file(&image, path)?;
        if texts.iter().any(|t| !file.windows(t.len()).any(|w| w == t.as_bytes())) {
            return Err(format!("the ISO's {path} is older than the probe and would open the PC's disks: `cargo xtask iso` makes a new one"));
        }
    }
    crate::iso::put_file(&mut image, CMDLINE.0, CMDLINE.1)?;
    Ok(image)
}

// ------------------------------------------------------------- reading ----

/// The pages' text in a file: a picture of a code, or a text.
fn said(data: &[u8]) -> Result<String, String> {
    if data.get(4..8) == Some(b"ftyp") {
        return Err("a HEIC photo: save it as JPEG or PNG first".into());
    }
    if opos_image::format(data).is_none() {
        return Ok(String::from_utf8_lossy(data).into_owned());
    }
    let image = opos_image::decode(data).map_err(|e| format!("{e} (a screenshot of the photo is a PNG)"))?;
    let light = image.pixels.iter().map(|p| ((p >> 16 & 0xFF) * 77 + (p >> 8 & 0xFF) * 150 + (p & 0xFF) * 29 >> 8) as u8).collect();
    let (text, _) = picture::read(&picture::Grey { width: image.width as usize, height: image.height as usize, light })?;
    String::from_utf8(text).map_err(|_| "the code holds no text".into())
}

fn explain(fault: Fault) -> String {
    match fault {
        Fault::Mixed(page) => format!("page {page} belongs to another start of the probe, or differs from the one read before"),
        Fault::Missing(pages) if pages.is_empty() => "there is no page of the probe in it".into(),
        Fault::Missing(pages) => format!("still missing: page {}", pages.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")),
        Fault::Changed => "the pages do not add up to the text that was shown: something in them was changed".into(),
    }
}

fn read_files(files: &[String]) -> Result<(), String> {
    let mut pages = Pages::default();
    for file in files {
        let found = crate::read(Path::new(file)).and_then(|d| said(&d)).and_then(|t| pages.add(&t).map_err(explain));
        match found {
            Ok(n) => println!("{file}: {n} page(s)"),
            // Another photo may have the same page.
            Err(e) => println!("{file}: {e}"),
        }
    }
    let text = pages.text().map_err(explain)?;
    let dir = crate::out_dir().join("probe");
    fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let save = |name: &str, text: &str| -> Result<(), String> {
        let path = dir.join(name);
        crate::write(&path, format!("{text}\n").as_bytes())?;
        println!("{}", path.display());
        Ok(())
    };
    save("text.txt", &text)?;
    match recording(&text) {
        Some(registers) => {
            save("recording.txt", registers)?;
            save("registers.txt", &named(registers))
        }
        None => {
            println!("no recording: the probe read no graphics chip (text.txt says why)");
            Ok(())
        }
    }
}

/// A recording with the registers' names, to read.
fn named(recording: &str) -> String {
    let names: HashMap<u32, &str> = GROUPS.iter().flat_map(|g| g.all()).collect();
    let name = |line: &str| u32::from_str_radix(line.split(' ').next()?, 16).ok().and_then(|r| names.get(&r).copied());
    recording.lines().map(|l| name(l).map_or(l.into(), |n| format!("{l}  {n}"))).collect::<Vec<_>>().join("\n")
}

// ---------------------------------------------------------- the machine ----

/// Called by the step `install`, after [`crate::stick::run`]; its lines of
/// the report.
pub fn run(q: &Qemu, iso: &Path, dir: &Path) -> Result<String, String> {
    crate::step("The probe stick: three disks unchanged, its codes read from screenshots");
    let out = dir.join("probe-test");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let stick = make_stick(iso, &out.join("stick.img"))?;
    let before = disks(iso, dir, &out)?;
    let copies = |name: &str| -> Result<Vec<Disk>, String> {
        before
            .iter()
            .map(|d| {
                let path = out.join(format!("{name}-{}", d.path.file_name().unwrap().to_string_lossy()));
                fs::copy(&d.path, &path).map_err(|e| format!("copying {}: {e}", d.path.display()))?;
                Ok(Disk { path, bus: d.bus })
            })
            .collect()
    };

    let probed = copies("probed")?;
    let shown = probe(q, &stick, &probed, &out)?;
    for (was, is) in before.iter().zip(&probed) {
        if let Some(at) = differs(&was.path, &is.path)? {
            return Err(format!("the probe changed {} at byte {at:#x}", is.path.display()));
        }
    }
    let fresh = make_stick(iso, &out.join("stick-before.img"))?;
    if let Some(at) = differs(&fresh, &stick)? {
        return Err(format!("the probe changed its stick at byte {at:#x}"));
    }

    // The same disks do change when OpOS starts as usual: whoever mounts the
    // first one writes to it, and the comparison sees that.
    let started = copies("started")?;
    std::thread::scope(|threads| {
        let lonely = threads.spawn(|| alone(q, &stick, &out).and_then(|_| unusable(q, iso, &out)));
        let machine = Machine { iso: Some(iso.into()), disks: started.clone(), vars: out.join("started-vars.fd"), ..Default::default() };
        let ready = watch(q, &machine, &out.join("started-serial.log"), "OPOS-SHELL-READY", 1);
        lonely.join().unwrap().and(ready)
    })?;
    if differs(&before[0].path, &started[0].path)?.is_none() {
        return Err("an ordinary start did not change the disk it mounts either: the comparison proves nothing".into());
    }

    let bytes: u64 = before.iter().map(|d| fs::metadata(&d.path).map_or(0, |m| m.len())).sum();
    let report = format!("probe: {} pages read from screenshots equal the serial log's, {} registers; {} MiB on three disks and the stick unchanged, no write sent to any (an ordinary start changes the first disk)\n", shown.pages, shown.registers, bytes >> 20);
    print!("    {report}");
    for d in before.iter().chain(&probed).chain(&started) {
        let _ = fs::remove_file(&d.path);
    }
    Ok(report)
}

/// Starts `machine` and waits until it said `what` so many times.
fn watch(q: &Qemu, machine: &Machine, log: &Path, what: &str, times: usize) -> Result<Vec<String>, String> {
    let mut s = Session::start(q.command(machine)?, None, false)?;
    let said = (0..times).all(|_| s.wait_for(|l| l.contains(what), Duration::from_secs(90)).is_some());
    let (lines, _) = s.finish();
    crate::write(log, lines.join("\n").as_bytes())?;
    if said { Ok(lines) } else { Err(format!("no {what:?} (log: {})", log.display())) }
}

/// The stick as it is, on a PC without Intel's graphics where nobody presses
/// a key: it reads no register and shows its page again by itself.
fn alone(q: &Qemu, stick: &Path, out: &Path) -> Result<Vec<String>, String> {
    let machine = Machine { stick: Some(stick.into()), vars: out.join("alone-vars.fd"), ..Default::default() };
    let lines = watch(q, &machine, &out.join("alone-serial.log"), "OPOS-PROBE page", 2)?;
    let mut pages = Pages::default();
    pages.add(&lines.join("\n")).map_err(explain)?;
    let text = pages.text().map_err(explain)?;
    if !text.ends_with("\nno Intel graphics") || recording(&text).is_some() {
        return Err("the probe read registers of a PC without Intel's graphics".into());
    }
    Ok(lines)
}

/// Sticks whose file of words is there but damaged or not a text: none of
/// them may start OpOS, least of all as usual.
fn unusable(q: &Qemu, iso: &Path, out: &Path) -> Result<(), String> {
    let marked = [b"\xEF\xBB\xBF", CMDLINE.1].concat();
    let wide: Vec<u8> = "\u{FEFF}opos.probe".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let long = [CMDLINE.1, &[b' '; opos_bootinfo::WORDS_MAX]].concat();
    // (A folder of that name can be opened, but not read.)
    let folder = format!("{}/X", CMDLINE.0);
    for (what, path, data) in [("marked", CMDLINE.0, &marked[..]), ("wide", CMDLINE.0, &wide), ("long", CMDLINE.0, &long), ("empty", CMDLINE.0, b""), ("folder", &folder, b"")] {
        let mut image = crate::read(iso)?;
        crate::iso::put_file(&mut image, path, data)?;
        let stick = out.join(format!("{what}.img"));
        crate::write(&stick, &image)?;
        let machine = Machine { stick: Some(stick.clone()), vars: out.join(format!("{what}-vars.fd")), ..Default::default() };
        let mut s = Session::start(q.command(&machine)?, None, false)?;
        let kernel = |l: &str| l.contains("CPU tables:");
        let said = s.wait_for(|l| l.contains(BAD_WORDS) || kernel(l), Duration::from_secs(90));
        let (lines, _) = s.finish();
        crate::write(&out.join(format!("{what}-serial.log")), lines.join("\n").as_bytes())?;
        if said.is_none_or(|l| kernel(&l)) {
            return Err(format!("a stick whose {} is {what} does not say so, or starts OpOS", CMDLINE.0));
        }
        let _ = fs::remove_file(&stick);
    }
    Ok(())
}

/// The functions whose configuration space the kernel wrote, by QEMU's names,
/// before it showed the first page and after; from a trace of the serial
/// port's bytes and those writes.
fn configured(trace: &str) -> [BTreeSet<String>; 2] {
    let (mut said, mut phase, mut out) = (String::new(), 0, [const { BTreeSet::new() }; 2]);
    let until = ["CPU tables:", SHOWS];
    for line in trace.lines() {
        if let Some((_, byte)) = line.split_once("serial_write [0x00] <- 0x") {
            said.extend(u8::from_str_radix(byte.trim(), 16).map(char::from));
            if until.get(phase).is_some_and(|u| said.ends_with(u)) {
                phase += 1;
            }
        } else if let Some((_, l)) = line.split_once("pci_cfg_write ")
            && phase > 0
        {
            out[phase - 1].insert(l.split(' ').next().unwrap_or("").into());
        }
    }
    out
}

/// Three disks as they are found in a PC: an installed OpOS whose power went
/// while it wrote, one with partitions and files, and one that says nothing.
fn disks(iso: &Path, dir: &Path, out: &Path) -> Result<Vec<Disk>, String> {
    let installed = out.join("installed.img");
    let from = dir.join(crate::stick::DISK);
    fs::copy(&from, &installed).map_err(|e| format!("copying {}, which the test of the stick leaves: {e}", from.display()))?;
    let files = out.join("files.img");
    let mut image = crate::read(iso)?;
    image.resize(64 << 20, 0x5A);
    crate::write(&files, &image)?;
    let noise = out.join("noise.img");
    let mut seed = 0x0B5E_55EDu64;
    let words = (0..(32usize << 20) / 8).flat_map(|_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()
    });
    crate::write(&noise, &words.collect::<Vec<u8>>())?;
    Ok(vec![Disk { path: installed, bus: Bus::Sata }, Disk { path: files, bus: Bus::Nvme }, Disk { path: noise, bus: Bus::Virtio }])
}

/// The first byte in which two files differ.
fn differs(a: &Path, b: &Path) -> Result<Option<usize>, String> {
    let (a, b) = (crate::read(a)?, crate::read(b)?);
    if a == b {
        return Ok(None);
    }
    Ok(Some(a.iter().zip(&b).position(|(a, b)| a != b).unwrap_or(a.len().min(b.len()))))
}

struct Shown {
    pages: usize,
    registers: usize,
}

/// Starts the probe with a made-up chip, turns its pages and reads each from
/// a screenshot.
fn probe(q: &Qemu, stick: &Path, disks: &[Disk], out: &Path) -> Result<Shown, String> {
    let port = qemu::free_port()?;
    let mut cmd = q.command(&Machine {
        stick: Some(stick.into()),
        disks: disks.to_vec(),
        // `opos.probe` itself comes from the stick.
        cmdline: Some("opos.fakes".into()),
        qmp_port: Some(port),
        vars: out.join("probe-vars.fd"),
        ..Default::default()
    })?;
    cmd.args(["-device", "usb-kbd,bus=stick-xhci.0"]);
    let trace = out.join("probe-trace.log");
    cmd.args(["-trace", "pci_cfg_write", "-trace", "serial_write", "-D"]).arg(&trace);
    let mut s = Session::start(cmd, None, false)?;
    let outcome = turn_pages(&mut s, port, out);
    let (lines, stderr) = s.finish();
    let log = out.join("probe-serial.log");
    crate::write(&log, lines.join("\n").as_bytes())?;
    let screens = outcome.map_err(|e| format!("{e} (log: {})\n{}", log.display(), stderr.trim()))?;

    // A USB controller is made ready for the keyboard, after the first page.
    let [before, after] = configured(&String::from_utf8_lossy(&crate::read(&trace)?));
    if !before.is_empty() || after.iter().any(|f| f != "qemu-xhci") {
        return Err(format!("the probe wrote to the configuration of {before:?} before its first page and of {after:?} after it"));
    }
    if after.is_empty() {
        return Err(format!("{} says nothing about the USB controller's configuration", trace.display()));
    }

    let mut photographed = Pages::default();
    for screen in &screens {
        let text = said(&crate::read(screen)?).map_err(|e| format!("{}: {e}", screen.display()))?;
        if photographed.add(&text).map_err(explain)? != 1 {
            return Err(format!("{}: its code holds no page", screen.display()));
        }
    }
    let mut logged = Pages::default();
    logged.add(&lines.join("\n")).map_err(explain)?;
    let (photographed, logged) = (photographed.text().map_err(explain)?, logged.text().map_err(explain)?);
    let recorded = recording(&photographed).ok_or("the probe wrote no recording")?;
    if Some(recorded) != recording(&logged) || photographed != logged {
        return Err("the text read from the screenshots is not the serial log's".into());
    }
    for (what, there) in [("its processor", "\ncpu "), ("a SATA controller", " 010601 "), ("an NVMe controller", " 010802 "), ("a USB controller", " 0C0330 ")] {
        if !photographed.contains(there) {
            return Err(format!("the probe did not list {what}"));
        }
    }
    let expected = GROUPS.iter().flat_map(|g| g.all()).count();
    let registers = recorded.lines().skip(1).filter(|l| !l.starts_with('#')).count();
    if registers != expected {
        return Err(format!("{registers} registers in the recording, not {expected}"));
    }
    crate::write(&out.join("recording.txt"), recorded.as_bytes())?;
    Ok(Shown { pages: screens.len(), registers })
}

/// Shows every page, by the serial port's keys and the USB keyboard's, and
/// asks QEMU what was written.
fn turn_pages(s: &mut Session, port: u16, out: &Path) -> Result<Vec<PathBuf>, String> {
    let shows = |s: &mut Session, page: usize| -> Result<usize, String> {
        let want = format!("{SHOWS}{page}/");
        let line = s.wait_for(|l| l.contains(&want), Duration::from_secs(90)).ok_or(format!("the probe did not show page {page}"))?;
        line.trim().rsplit('/').next().and_then(|n| n.parse().ok()).ok_or(format!("{line:?}"))
    };
    let mut qmp = Qmp::connect(port)?;
    let count = shows(s, 1)?;
    s.wait_for(|l| l.contains(", keyboard"), Duration::from_secs(30)).ok_or("the USB keyboard was not found")?;
    let mut screens = Vec::new();
    for page in 1..=count {
        let screen = out.join(format!("page-{page:02}.png"));
        qmp.screendump(&screen, "png")?;
        screens.push(screen);
        if page < count {
            if page % 2 == 1 { qmp.inject("key:spc")? } else { s.send_serial("n")? }
            shows(s, page + 1)?;
        }
    }
    qmp.inject("key:b")?;
    shows(s, count - 1)?;
    s.send_serial(" ")?;
    shows(s, count)?;
    qmp.inject("key:spc")?;
    shows(s, 1)?;

    let stats = qmp.execute("query-blockstats", "{}")?;
    for id in ["\"device\": \"disk0\"", "\"device\": \"disk1\"", "\"device\": \"disk2\"", "\"node-name\": \"stick\""] {
        let (writes, flushes) = written(&stats, id).ok_or(format!("QEMU says nothing about {id}: {stats}"))?;
        if (writes, flushes) != (0, 0) {
            return Err(format!("{id} was sent {writes} write(s) and {flushes} flush(es)"));
        }
    }
    Ok(screens)
}

/// The writes and flushes of the block device `id` in `query-blockstats`'s
/// answer.
pub fn written(stats: &str, id: &str) -> Option<(u64, u64)> {
    // A device is an object of the answer's list.
    let at = stats.find(id)?;
    let (mut depth, mut start) = (0, 0);
    for (i, c) in stats[..at].char_indices().rev() {
        match c {
            '}' => depth += 1,
            '{' if depth == 0 => {
                start = i;
                break;
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    let mut end = stats.len();
    for (i, c) in stats[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => {
                end = start + i;
                break;
            }
            '}' => depth -= 1,
            _ => {}
        }
    }
    // The device's own and those of the file below it, whose are often zero.
    let sum = |key: &str| -> Option<u64> {
        let numbers = stats[start..end].split(key).skip(1).map(|after| {
            let digits = after.trim_start_matches([':', ' ']);
            digits[..digits.find(|c: char| !c.is_ascii_digit())?].parse::<u64>().ok()
        });
        numbers.collect::<Option<Vec<_>>>().filter(|n| !n.is_empty()).map(|n| n.iter().sum())
    };
    Some((sum("\"wr_operations\"")?, sum("\"flush_operations\"")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_statistics_are_told_apart() {
        let stats = r#"{"return": [{"device": "disk0", "parent": {"stats": {"wr_operations": 0, "flush_operations": 0, "x": 0}}, "stats": {"wr_operations": 7, "flush_operations": 1, "x": 1}, "node-name": "a"}, {"device": "", "stats": {"flush_operations": 3, "wr_operations": 2, "x": 1}, "node-name": "stick"}]}"#;
        assert_eq!(written(stats, "\"node-name\": \"stick\""), Some((2, 3)));
        assert_eq!(written(stats, "\"device\": \"disk0\""), Some((7, 1)));
        assert_eq!(written(stats, "\"device\": \"disk1\""), None);
    }

    /// An ISO with these files as loader and kernel.
    fn iso(loader: &[u8], kernel: &[u8]) -> Vec<u8> {
        let files = [crate::fat::File { path: HOLD[0].0, data: loader }, crate::fat::File { path: HOLD[1].0, data: kernel }];
        crate::iso::build(&crate::fat::build_image(&files, "ESP").unwrap(), "OPOS").unwrap()
    }

    #[test]
    fn an_iso_without_the_probe_becomes_no_stick() {
        let (loader, kernel) = (format!("MZ {BAD_WORDS} ."), format!("ELF {BAD_WORDS} . {SHOWS}{{}}"));
        let stick = as_stick(iso(loader.as_bytes(), kernel.as_bytes())).unwrap();
        assert_eq!(crate::iso::file(&stick, CMDLINE.0).unwrap(), CMDLINE.1);
        for (loader, kernel) in [("MZ", &kernel[..]), (&loader, "ELF"), (&loader, BAD_WORDS), (&loader, SHOWS)] {
            assert!(as_stick(iso(loader.as_bytes(), kernel.as_bytes())).unwrap_err().contains("older than the probe"));
        }
    }

    #[test]
    fn words_are_plain_text_or_nothing() {
        use opos_bootinfo::{WORDS_MAX, words};
        assert_eq!(words(CMDLINE.1), Some("opos.probe"));
        assert_eq!(words(b" opos.probe\topos.fakes\r\n"), Some("opos.probe\topos.fakes"));
        assert!(words(&[b'a'; WORDS_MAX]).is_some() && words(&[b'a'; WORDS_MAX + 1]).is_none());
        for bad in [&b""[..], b" \n", b"\xEF\xBB\xBFopos.probe", b"o\0p\0o\0s\0", b"opos.probe\0", b"\xFFopos.probe", "opos.pröbe".as_bytes()] {
            assert_eq!(words(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn writes_are_told_apart_by_when_they_come() {
        let say = |text: &str| text.bytes().map(|b| format!("serial_write [0x00] <- 0x{b:02x}\n")).collect::<String>();
        let write = |name: &str| format!("pci_cfg_write {name} 00:04.0 @0x4 <- 0x407\n");
        let trace = [write("early"), say("[ ok ] CPU tables: "), write("ahci"), "serial_write [0x01] <- 0x05\n".into(), say("OPOS-PROBE page 1/3"), write("qemu-xhci"), write("qemu-xhci")].concat();
        assert_eq!(configured(&trace).map(Vec::from_iter), [vec!["ahci".to_string()], vec!["qemu-xhci".to_string()]]);
    }

    #[test]
    fn names_stand_beside_the_values() {
        assert_eq!(named("xe 4C8A 4\n# pipes\n70180 84000400"), "xe 4C8A 4\n# pipes\n70180 84000400  PLANE_CTL_1");
    }

    #[test]
    fn a_text_is_taken_as_it_is_and_a_phones_format_is_named() {
        assert_eq!(said(b"opos-probe 1/1 1 0\nx").unwrap(), "opos-probe 1/1 1 0\nx");
        assert!(said(b"\0\0\0\x20ftypheic").unwrap_err().contains("HEIC"));
    }

    /// Memory for a model that never uses any.
    struct NoMemory;

    impl opos_xe::Frames for NoMemory {
        fn take(&self) -> Option<u64> {
            None
        }
        fn give(&self, _: u64) {}
        fn read(&self, _: u64) -> u64 {
            0
        }
        fn write(&self, _: u64, _: u64) {}
        fn flush(&self, _: u64, _: u64) {}
        fn now(&self) -> u64 {
            0
        }
    }

    /// Every register of the list is one the model has room for, and those
    /// that make the picture read as they were recorded.
    #[test]
    fn the_model_takes_the_recording() {
        use opos_xe::Mmio;
        let value = |r: u32| r.wrapping_mul(0x9E37_79B9);
        let mut text = String::from("xe 4C8A 4\n# made up\n");
        for (r, _) in GROUPS.iter().flat_map(|g| g.all()) {
            text += &format!("{r:X} {:08X}\n", value(r));
        }
        let model = opos_xe_model::Model::recorded(std::sync::Arc::new(NoMemory), &text).unwrap();
        for r in [0x4_6000, 0x6_0000, 0x6_0014, 0x6_001C, 0x7_0180, 0x7_0188, 0x7_0190, 0x7_119C] {
            assert_eq!(model.read(r), value(r), "{r:X}");
        }
    }
}
