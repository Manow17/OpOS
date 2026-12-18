//! oppkg.exe: the App Store from the command line.
//!
//! ```text
//! oppkg list                 the repository's apps, and which are installed
//! oppkg search WORDS         the apps whose name or description holds the words
//! oppkg installed            the apps the store installed
//! oppkg install NAME         downloads, checks and installs an app
//! oppkg install FILE.zip     installs a package file (FILE.zip.sig beside it)
//! oppkg update [NAME]        updates an app, or every app with an update
//! oppkg remove NAME          removes an app (Windows's UninstallString)
//! oppkg recover              finishes what an interrupted operation left
//! oppkg keys                 the keys this system trusts
//! ```
//!
//! `/repo URL` (or `--repo URL`) before the command takes another
//! repository than the registry's (`HKLM\SOFTWARE\OpOS\Store`,
//! `Repository`). `/force` (or `--force`) anywhere lets `install` put an
//! older version in place of a newer one. Exit codes: 0 done, 1 failed
//! (the reason on the standard error), 2 the command line was wrong.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_pkg::store::{self, Status};
use opos_pkgsys::{Store, Win};
use opos_winapp::say;
use opos_winapp::sys;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// its unwind data; never called (panic=abort).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
}

fn write_to(which: u32, s: &str) {
    let s = s.replace('\n', "\r\n");
    let mut n = 0u32;
    // SAFETY: a standard handle and the bytes.
    unsafe { WriteFile(GetStdHandle(which), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn out(s: &str) {
    write_to(-11i32 as u32, s);
}

fn err(s: &str) {
    write_to(-12i32 as u32, s);
}

const USAGE: &str = "Usage: oppkg [/repo URL] [/force] list | search WORDS | installed | install NAME|FILE.zip | update [NAME] | remove NAME | recover | keys\n";

/// The command line's words, quotes taken off ("a b" is one word).
fn words(line: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' | '\t' if !quoted => {
                if any {
                    v.push(core::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        v.push(cur);
    }
    v
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    sys::exit(run())
}

fn run() -> u32 {
    let mut args = words(&sys::arguments());
    let n = args.len();
    args.retain(|a| !(a.eq_ignore_ascii_case("/force") || a == "--force"));
    let force = args.len() != n;
    let mut repo = None;
    if args.first().is_some_and(|a| a.eq_ignore_ascii_case("/repo") || a == "--repo") {
        if args.len() < 2 {
            err(USAGE);
            return 2;
        }
        repo = Some(args.remove(1));
        args.remove(0);
    }
    let Some(cmd) = args.first().map(|c| c.to_ascii_lowercase()) else {
        err(USAGE);
        return 2;
    };
    let rest = &args[1..];
    let mut s = Store::new(repo.as_deref());
    s.allow_downgrade = force;
    for line in s.recover() {
        out(&format!("recovered: {line}\n"));
    }
    let r = match (cmd.as_str(), rest.len()) {
        ("list", 0) => list(&mut s, None),
        ("search", n) if n > 0 => list(&mut s, Some(&rest.join(" "))),
        ("installed", 0) => {
            for i in s.installed() {
                out(&format!("{}  {}  {}\n", i.name, i.version, i.display));
            }
            Ok(())
        }
        ("install", 1) => install(&mut s, &rest[0]),
        ("update", 0 | 1) => update(&mut s, rest.first().map(String::as_str)),
        ("remove", 1) => s.remove(&rest[0]).map(|()| {
            say!("oppkg: removed {}", rest[0]);
            out(&format!("Removed {}.\n", rest[0]));
        }),
        ("recover", 0) => Ok(()),
        ("keys", 0) => {
            for k in &s.trusted {
                let hex: String = k.public.iter().map(|b| format!("{b:02x}")).collect();
                out(&format!("{hex}  {}\n", k.name));
            }
            Ok(())
        }
        _ => {
            err(USAGE);
            return 2;
        }
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            say!("oppkg: {e}");
            err(&format!("{e}\n"));
            1
        }
    }
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::NotInstalled => "",
        Status::Installed => "installed",
        Status::UpdateAvailable => "update available",
    }
}

fn list(s: &mut Store, query: Option<&str>) -> Result<(), String> {
    let installed = s.installed();
    let c = s.load()?.clone();
    let apps = match query {
        Some(q) => store::search(&c, q),
        None => c.apps.iter().collect(),
    };
    for a in apps {
        out(&format!("{}  {}  {}  {}\n", a.name, a.version, a.display, status_word(store::status(a, &installed))));
    }
    Ok(())
}

/// Prints progress as a percentage on one line.
fn progress() -> impl FnMut(u8, u64, u64) {
    let mut last = (u8::MAX, u64::MAX);
    move |stage, n, total| {
        let pct = if total == 0 { 100 } else { n.min(total) * 100 / total };
        if (stage, pct / 10) != last {
            last = (stage, pct / 10);
            out(&format!("\r{} {pct}%   ", if stage == 0 { "Downloading" } else { "Installing" }));
        }
    }
}

fn install(s: &mut Store, what: &str) -> Result<(), String> {
    if what.to_ascii_lowercase().ends_with(".zip") {
        let mut win = Win::default();
        use opos_pkg::install::System;
        let bytes = win.read(what, opos_pkg::manifest::MAX_PACKAGE)?;
        let sig = win.read(&format!("{what}.sig"), store::MAX_SIGNATURE)?;
        let p = store::open_file(&bytes, &sig, &s.trusted)?;
        s.install_package(&p, "", &mut progress())?;
        out(&format!("\nInstalled {} {}.\n", p.manifest.display, p.manifest.version));
        say!("oppkg: installed {} {} from {what}", p.manifest.name, p.manifest.version);
        return Ok(());
    }
    let c = s.load()?.clone();
    let app = c.find(what).ok_or(format!("The repository has no app called {what}."))?.clone();
    // An older version than the installed one is refused by the
    // installer, unless /force.
    if s.installed().iter().any(|i| i.name.eq_ignore_ascii_case(&app.name) && i.version == app.version) {
        out(&format!("{} {} is installed already.\n", app.display, app.version));
        return Ok(());
    }
    s.install(&app, &mut progress())?;
    out(&format!("\nInstalled {} {}.\n", app.display, app.version));
    say!("oppkg: installed {} {}", app.name, app.version);
    Ok(())
}

fn update(s: &mut Store, name: Option<&str>) -> Result<(), String> {
    let installed = s.installed();
    let c = s.load()?.clone();
    let mut n = 0;
    for a in &c.apps {
        if name.is_some_and(|w| !a.name.eq_ignore_ascii_case(w)) || store::status(a, &installed) != Status::UpdateAvailable {
            continue;
        }
        s.install(a, &mut progress())?;
        out(&format!("\nUpdated {} to {}.\n", a.display, a.version));
        say!("oppkg: updated {} to {}", a.name, a.version);
        n += 1;
    }
    if n == 0 {
        out("Nothing to update.\n");
    }
    Ok(())
}
