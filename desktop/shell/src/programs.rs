//! The programs the launcher finds and the dock pins.
//!
//! Each is a name (what the launcher shows and matches what is typed
//! against), a command line (what CreateProcess starts) and whether it is
//! pinned to the dock. They come from two places:
//!
//! * the registry: each subkey of `HKLM\SOFTWARE\OpOS\Shell\Programs` is
//!   a program named after the key, with a `Command` value (REG_SZ) and
//!   an optional `Pinned` value (REG_SZ or REG_DWORD; anything but 0 or
//!   empty pins it). Installers and the test harness add programs this
//!   way (the kernel shell's `reg set` writes REG_SZ values);
//! * [`BUILT_IN`]: OpOS's own desktop programs, which are in the initrd
//!   and started by their bare names. A registry entry of the same name
//!   replaces one of these.
//!
//! The list is read when the shell starts and again each time the
//! launcher opens, so a program added while the shell runs shows up the
//! next time.

use crate::sys::{self, Key};
use alloc::string::String;
use alloc::vec::Vec;

/// Where programs are registered.
pub const KEY: &str = "SOFTWARE\\OpOS\\Shell\\Programs";

/// OpOS's own desktop programs: (name, command, pinned, the class of the
/// windows that are the program's, whichever process made them).
const BUILT_IN: &[(&str, &str, bool, &str)] = &[
    ("Terminal", "terminal.exe", true, "OpOS Terminal"),
    ("Task Manager", "taskmgr.exe", true, "OpOS Task Manager"),
    ("Settings", "settings.exe", true, "OpOS Settings"),
    ("Notepad", "notepad.exe", true, "Notepad"),
    ("File Manager", "files.exe", true, "OpOS File Manager"),
    ("Image Viewer", "viewer.exe", true, "OpOS Image Viewer"),
    ("Calculator", "calc.exe", true, "OpOS Calculator"),
    ("App Store", "store.exe", false, "OpOS Store"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub command: String,
    pub pinned: bool,
    /// Windows of this class belong to the program (built-in ones only).
    pub class: Option<String>,
}

impl Program {
    /// Whether the command starts the program file `file` (a name without
    /// a path).
    pub fn runs(&self, file: &str) -> bool {
        let command = self.command.trim();
        let path = match command.strip_prefix('"') {
            Some(q) => q.split('"').next(),
            None => command.split(' ').next(),
        };
        path.and_then(|p| p.rsplit(['\\', '/']).next()).is_some_and(|name| name.eq_ignore_ascii_case(file))
    }
}

/// The programs, built-in ones first, then the registry's in its order
/// (subkeys are enumerated sorted by name).
pub fn load() -> Vec<Program> {
    let mut v: Vec<Program> = BUILT_IN.iter().map(|&(n, c, p, k)| Program { name: n.into(), command: c.into(), pinned: p, class: Some(k.into()) }).collect();
    if let Some(k) = Key::open(sys::HKEY_LOCAL_MACHINE, KEY) {
        let mut i = 0;
        while let Some(name) = k.subkey(i) {
            i += 1;
            let Some(sub) = k.sub(&name) else { continue };
            let Some(command) = sub.text("Command").filter(|c| !c.trim().is_empty()) else { continue };
            let pinned = sub.text("Pinned").is_some_and(|t| !matches!(t.trim(), "" | "0"));
            v.retain(|p| !p.name.eq_ignore_ascii_case(&name));
            v.push(Program { name, command, pinned, class: None });
        }
    }
    v
}

/// The programs that match what was typed, best first: names that start
/// with it, then names with a word that starts with it, then names that
/// contain it (case ignored; each group by name). Nothing typed: all of
/// them, by name.
pub fn matching(programs: &[Program], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let mut scored: Vec<(u8, String, usize)> = Vec::new();
    for (i, p) in programs.iter().enumerate() {
        let n = p.name.to_lowercase();
        let rank = if q.is_empty() || n.starts_with(&q) {
            0
        } else if n.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&q)) {
            1
        } else if n.contains(&q) {
            2
        } else {
            continue;
        };
        scored.push((rank, n, i));
    }
    scored.sort();
    scored.into_iter().map(|(_, _, i)| i).collect()
}
