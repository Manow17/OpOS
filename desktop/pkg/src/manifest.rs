//! The text formats of packages: the manifest each package holds
//! ([`Manifest`], `opos-package.txt` at the archive's root) and the
//! repository's catalogue ([`Catalogue`], `catalog.txt`).
//!
//! Both are UTF-8 lines of `key=value` (CRLF or LF), read as hostile
//! input: a key twice, an unknown key, a value with control characters
//! or a line too long is refused. A catalogue is a first line
//! `opos-catalogue 1`, the repository's name and the catalogue's serial
//! number, then one section per app headed `[name]`.
//!
//! ```text
//! name=Hello                     the package's name: its folder under
//!                                Program Files and its Uninstall key
//! version=1.2.0                  one to four numbers
//! display=Hello World            what the launcher and the store show
//! publisher=OpOS tests
//! command=hello.exe              what the launcher starts, in the package
//! description=A small program.   optional
//! ```
//!
//! ```text
//! opos-catalogue 1
//! repository=OpOS apps           the repository's name, always the same
//! serial=1798761600              higher in every catalogue published (a u64)
//! ```
//!
//! Both lines are required; `replay.rs` says what they are for.
//!
//! A catalogue's sections carry `version`, `display`, `publisher`,
//! `description`, and the package's `file` (a file name in the
//! repository), `size` (bytes) and `sha512` (128 hex digits).

use crate::zip::check_component;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

/// The manifest's name inside a package.
pub const MANIFEST: &str = "opos-package.txt";
/// The catalogue's and its signature's names in a repository.
pub const CATALOGUE: &str = "catalog.txt";
pub const CATALOGUE_SIG: &str = "catalog.sig";
/// The longest catalogue read, and the most apps in it.
pub const MAX_CATALOGUE: u64 = 1 << 20;
pub const MAX_APPS: usize = 1000;
/// The longest manifest.
pub const MAX_MANIFEST: u64 = 16 * 1024;

/// A version: one to four numbers, compared number by number (a missing
/// number is 0, so 1.2 = 1.2.0).
#[derive(Clone, Debug)]
pub struct Version(pub Vec<u32>);

impl PartialEq for Version {
    fn eq(&self, o: &Version) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for Version {}

impl Version {
    pub fn parse(s: &str) -> Result<Version, String> {
        let parts: Vec<&str> = s.split('.').collect();
        if parts.is_empty() || parts.len() > 4 {
            return Err(format!("{s:?} is not a version"));
        }
        let mut v = Vec::new();
        for p in parts {
            if p.is_empty() || p.len() > 9 || !p.bytes().all(|c| c.is_ascii_digit()) {
                return Err(format!("{s:?} is not a version"));
            }
            v.push(p.parse().map_err(|_| format!("{s:?} is not a version"))?);
        }
        Ok(Version(v))
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Version) -> Ordering {
        let n = self.0.len().max(o.0.len());
        for i in 0..n {
            let (a, b) = (self.0.get(i).copied().unwrap_or(0), o.0.get(i).copied().unwrap_or(0));
            if a != b {
                return a.cmp(&b);
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Version) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl core::fmt::Display for Version {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for (i, n) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            write!(f, "{n}")?;
        }
        Ok(())
    }
}

/// Checks a package's name: 1 to 64 characters of letters, digits,
/// space, `.`, `-` and `_`, starting with a letter or digit, and a valid
/// folder name.
pub fn check_package_name(name: &str) -> Result<(), String> {
    if !plain_name(name) || check_component(name).is_err() {
        return Err(format!("{name:?} is not a valid package name"));
    }
    Ok(())
}

/// Checks a repository's name: characters as in a package's name.
pub fn check_repository_name(name: &str) -> Result<(), String> {
    if plain_name(name) { Ok(()) } else { Err(format!("{name:?} is not a valid repository name")) }
}

fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || " .-_".contains(c)) && name.starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// A catalogue's serial: a u64 in decimal, written one way only (digits,
/// no leading zero).
pub fn parse_serial(s: &str) -> Option<u64> {
    if !s.bytes().all(|c| c.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

/// A value: no control characters, at most 256 characters.
fn check_text(key: &str, v: &str) -> Result<(), String> {
    if v.chars().count() > 256 || v.chars().any(char::is_control) {
        return Err(format!("the value of {key} is too long or holds control characters"));
    }
    Ok(())
}

/// The `key=value` lines of a text, in order; sections (`[name]` lines)
/// split them when `sections` is set.
fn lines(text: &[u8]) -> Result<Vec<&str>, String> {
    let t = core::str::from_utf8(text).map_err(|_| "the text is not UTF-8".to_string())?;
    let t = t.strip_prefix('\u{FEFF}').unwrap_or(t);
    let mut v = Vec::new();
    for l in t.split('\n') {
        let l = l.strip_suffix('\r').unwrap_or(l);
        if l.len() > 1024 {
            return Err("a line is too long".into());
        }
        if l.trim().is_empty() || l.starts_with('#') {
            continue;
        }
        v.push(l);
    }
    Ok(v)
}

/// Fields read from `key=value` lines, each at most once, only `known`
/// ones.
struct Fields<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Fields<'a> {
    fn take(&mut self, line: &'a str, known: &[&str]) -> Result<(), String> {
        let (k, v) = line.split_once('=').ok_or(format!("{line:?} is not key=value"))?;
        let (k, v) = (k.trim(), v.trim());
        if !known.contains(&k) {
            return Err(format!("unknown key {k:?}"));
        }
        if self.0.iter().any(|(x, _)| *x == k) {
            return Err(format!("{k} given twice"));
        }
        check_text(k, v)?;
        self.0.push((k, v));
        Ok(())
    }

    fn get(&self, k: &str) -> Option<&'a str> {
        self.0.iter().find(|(x, _)| *x == k).map(|(_, v)| *v)
    }

    fn need(&self, k: &str) -> Result<&'a str, String> {
        self.get(k).filter(|v| !v.is_empty()).ok_or(format!("no {k}"))
    }
}

/// A package's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: Version,
    pub display: String,
    pub publisher: String,
    /// The program the launcher starts, a path in the package (`/`
    /// between folders).
    pub command: String,
    pub description: String,
}

const MANIFEST_KEYS: &[&str] = &["name", "version", "display", "publisher", "command", "description"];

impl Manifest {
    pub fn parse(text: &[u8]) -> Result<Manifest, String> {
        if text.len() as u64 > MAX_MANIFEST {
            return Err("the manifest is too long".into());
        }
        let mut f = Fields(Vec::new());
        for l in lines(text)? {
            f.take(l, MANIFEST_KEYS)?;
        }
        let name = f.need("name")?.to_string();
        check_package_name(&name)?;
        let command = f.need("command")?.to_string();
        crate::zip::check_name(&command).map_err(|why| format!("the command {command:?} {why}"))?;
        if command.ends_with('/') || !command.to_ascii_lowercase().ends_with(".exe") {
            return Err(format!("the command {command:?} is not a program"));
        }
        let display = f.need("display")?.to_string();
        check_component(&display).map_err(|why| format!("the display name {display:?} {why}"))?;
        Ok(Manifest {
            name,
            version: Version::parse(f.need("version")?)?,
            display,
            publisher: f.get("publisher").unwrap_or("").to_string(),
            command,
            description: f.get("description").unwrap_or("").to_string(),
        })
    }

    pub fn write(&self) -> String {
        let mut s = format!("name={}\nversion={}\ndisplay={}\npublisher={}\ncommand={}\n", self.name, self.version, self.display, self.publisher, self.command);
        if !self.description.is_empty() {
            s += &format!("description={}\n", self.description);
        }
        s
    }
}

/// An app in a catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub version: Version,
    pub display: String,
    pub publisher: String,
    pub description: String,
    /// The package's file in the repository.
    pub file: String,
    pub size: u64,
    pub sha512: [u8; 64],
}

/// A repository's catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue {
    /// The repository's name.
    pub repository: String,
    /// Higher in every catalogue the repository publishes.
    pub serial: u64,
    pub apps: Vec<App>,
}

const CATALOGUE_KEYS: &[&str] = &["repository", "serial"];
const APP_KEYS: &[&str] = &["version", "display", "publisher", "description", "file", "size", "sha512"];

/// The largest package a catalogue may list.
pub const MAX_PACKAGE: u64 = 256 << 20;

pub(crate) fn hex64(s: &str) -> Option<[u8; 64]> {
    if s.len() != 128 {
        return None;
    }
    let mut out = [0u8; 64];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

pub(crate) fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s += &format!("{x:02x}");
    }
    s
}

impl Catalogue {
    pub fn parse(text: &[u8]) -> Result<Catalogue, String> {
        if text.len() as u64 > MAX_CATALOGUE {
            return Err("the catalogue is too long".into());
        }
        let ls = lines(text)?;
        if ls.first().map(|l| l.trim()) != Some("opos-catalogue 1") {
            return Err("not an OpOS catalogue (version 1)".into());
        }
        let mut i = 1;
        let mut f = Fields(Vec::new());
        while i < ls.len() && !ls[i].trim_start().starts_with('[') {
            f.take(ls[i], CATALOGUE_KEYS)?;
            i += 1;
        }
        let repository = f.need("repository")?.to_string();
        check_repository_name(&repository)?;
        let serial = f.need("serial")?;
        let serial = parse_serial(serial).ok_or(format!("{serial:?} is not a serial number"))?;
        let mut apps: Vec<App> = Vec::new();
        while i < ls.len() {
            let head = ls[i].trim();
            let name = head.strip_prefix('[').and_then(|h| h.strip_suffix(']')).ok_or(format!("{head:?}: a section was expected"))?;
            check_package_name(name)?;
            if apps.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
                return Err(format!("{name} is listed twice"));
            }
            if apps.len() == MAX_APPS {
                return Err("too many apps".into());
            }
            i += 1;
            let mut f = Fields(Vec::new());
            while i < ls.len() && !ls[i].trim_start().starts_with('[') {
                f.take(ls[i], APP_KEYS).map_err(|e| format!("{name}: {e}"))?;
                i += 1;
            }
            let e = |m: String| format!("{name}: {m}");
            let file = f.need("file").map_err(e)?.to_string();
            let file_ok = file.len() <= 128 && file.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) && file.to_ascii_lowercase().ends_with(".zip");
            if !file_ok || check_component(&file).is_err() {
                return Err(format!("{name}: {file:?} is not a package's file name"));
            }
            let size_s = f.need("size").map_err(e)?;
            let size: u64 = if size_s.len() <= 12 && size_s.bytes().all(|c| c.is_ascii_digit()) { size_s.parse().unwrap_or(u64::MAX) } else { u64::MAX };
            if size == 0 || size > MAX_PACKAGE {
                return Err(format!("{name}: bad size"));
            }
            let sha512 = hex64(&f.need("sha512").map_err(e)?.to_ascii_lowercase()).ok_or(format!("{name}: bad sha512"))?;
            let display = f.need("display").map_err(e)?.to_string();
            check_component(&display).map_err(|why| format!("{name}: the display name {why}"))?;
            apps.push(App {
                name: name.to_string(),
                version: Version::parse(f.need("version").map_err(e)?).map_err(|m| format!("{name}: {m}"))?,
                display,
                publisher: f.get("publisher").unwrap_or("").to_string(),
                description: f.get("description").unwrap_or("").to_string(),
                file,
                size,
                sha512,
            });
        }
        Ok(Catalogue { repository, serial, apps })
    }

    pub fn write(&self) -> String {
        let mut s = format!("opos-catalogue 1\nrepository={}\nserial={}\n", self.repository, self.serial);
        for a in &self.apps {
            s += &format!(
                "\n[{}]\nversion={}\ndisplay={}\npublisher={}\ndescription={}\nfile={}\nsize={}\nsha512={}\n",
                a.name,
                a.version,
                a.display,
                a.publisher,
                a.description,
                a.file,
                a.size,
                hex(&a.sha512)
            );
        }
        s
    }

    pub fn find(&self, name: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.name.eq_ignore_ascii_case(name))
    }
}
