//! The C test programs as built, and what they did on Windows, kept between
//! runs.
//!
//! A program that has not changed prints the same on Windows as last time,
//! so its run there is not repeated. An outcome is kept only after OpOS
//! matched it, so a run disturbed on the Windows side (a busy PC, someone
//! at the keyboard) is never kept; an outcome OpOS stops matching is
//! forgotten, so the next run asks Windows again.
//!
//! They are in [`crate::par::shared_dir`]'s `windows`, for all worktrees:
//! the outcome in `<program>-<toolchain>-<key>`, the program itself in the
//! same with `.exe`. The key is a digest of everything the run depends on
//! ([`Keys`]). `OPOS_CTEST_FRESH=1` builds every program and runs it on
//! Windows again.

use crate::ctests::Outcome;
use opos_crypto::sha512::sha512_parts;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// Raised when the harness changes how programs are built or run.
const VERSION: &str = "opos windows results 1";
/// Hex digits of the digest in a file's name.
const KEY_LEN: usize = 32;
/// What no run has used for this long is removed.
const KEEP: Duration = Duration::from_secs(60 * 24 * 3600);

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect::<String>()[..KEY_LEN].to_string()
}

fn digest(parts: &[&[u8]]) -> String {
    // Each part's length goes in front of it: parts cannot run together.
    let lens: Vec<[u8; 8]> = parts.iter().map(|p| (p.len() as u64).to_le_bytes()).collect();
    let all: Vec<&[u8]> = lens.iter().zip(parts).flat_map(|(l, p)| [&l[..], p]).collect();
    hex(&sha512_parts(&all))
}

/// Digests of what a program's outcome depends on.
pub struct Keys {
    /// What every program's outcome depends on: Windows's version, the
    /// runner, and the files put beside all programs.
    common: String,
}

impl Keys {
    /// `shared` are the files every program finds beside it.
    pub fn new(shared: &[PathBuf]) -> Result<Keys, String> {
        let windows = Command::new("cmd").args(["/c", "ver"]).output().map_err(|e| format!("asking for Windows's version: {e}"))?.stdout;
        let mut parts = vec![VERSION.as_bytes().to_vec(), windows];
        for f in shared {
            parts.push(f.file_name().unwrap_or_default().to_string_lossy().into_owned().into_bytes());
            parts.push(crate::read(f)?);
        }
        Ok(Keys { common: digest(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>()) })
    }

    /// The key of a program built from `sources` (with every file they
    /// include) by `toolchain` and run with `arguments`.
    pub fn key(&self, sources: &[PathBuf], toolchain: &str, arguments: &str) -> Result<String, String> {
        let mut files = BTreeSet::new();
        for s in sources {
            add_with_includes(s, &mut files)?;
        }
        let mut parts = vec![self.common.clone().into_bytes(), toolchain.as_bytes().to_vec(), arguments.as_bytes().to_vec()];
        for f in &files {
            parts.push(f.file_name().unwrap_or_default().to_string_lossy().into_owned().into_bytes());
            parts.push(crate::read(f)?);
        }
        Ok(digest(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>()))
    }
}

/// Adds `file` and every file it names between quotes on an `#include`
/// line, and what those include.
fn add_with_includes(file: &Path, files: &mut BTreeSet<PathBuf>) -> Result<(), String> {
    let file = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
    if !files.insert(file.clone()) {
        return Ok(());
    }
    let text = crate::read(&file)?;
    for line in String::from_utf8_lossy(&text).lines() {
        let Some(name) = line.trim().strip_prefix('#').and_then(|l| l.trim_start().strip_prefix("include")).and_then(|l| l.trim().strip_prefix('"')).and_then(|l| l.split('"').next()) else {
            continue;
        };
        add_with_includes(&file.parent().unwrap_or(Path::new(".")).join(name), files)?;
    }
    Ok(())
}

/// The kept programs and outcomes.
pub struct Store {
    dir: PathBuf,
    fresh: bool,
}

impl Store {
    pub fn open() -> Result<Store, String> {
        let dir = crate::par::shared_dir()?.join("windows");
        Store::at(dir, std::env::var("OPOS_CTEST_FRESH").is_ok_and(|v| v == "1"))
    }

    fn at(dir: PathBuf, fresh: bool) -> Result<Store, String> {
        fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        Ok(Store { dir, fresh })
    }

    fn path(&self, stem: &str, key: &str) -> PathBuf {
        self.dir.join(format!("{stem}-{key}"))
    }

    /// The outcome kept for `stem` with `key`, if there is one that is whole.
    pub fn get(&self, stem: &str, key: &str) -> Option<Outcome> {
        decode(&self.read(&self.path(stem, key))?)
    }

    /// Keeps an outcome that OpOS matched. A failure only costs the next run
    /// time.
    pub fn put(&self, stem: &str, key: &str, outcome: &Outcome) {
        self.write(&self.path(stem, key), &encode(outcome));
    }

    /// The program kept for `stem` with `key`.
    pub fn program(&self, stem: &str, key: &str) -> Option<Vec<u8>> {
        self.read(&self.path(stem, key).with_extension("exe"))
    }

    /// Keeps a program just built.
    pub fn put_program(&self, stem: &str, key: &str, exe: &[u8]) {
        self.write(&self.path(stem, key).with_extension("exe"), exe);
    }

    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        if self.fresh {
            return None;
        }
        let data = fs::read(path).ok()?;
        // Its time says when it was last used.
        if let Ok(f) = fs::File::options().write(true).open(path) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(data)
    }

    fn write(&self, path: &Path, data: &[u8]) {
        // Written beside and renamed: another run never reads half a file.
        let part = path.with_extension(format!("part{}", std::process::id()));
        if fs::write(&part, data).is_err() || fs::rename(&part, path).is_err() {
            let _ = fs::remove_file(&part);
        }
    }

    /// Removes what no run has used for a long time.
    pub fn clean(&self) {
        for e in fs::read_dir(&self.dir).into_iter().flatten().filter_map(Result::ok) {
            if e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > KEEP) {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    /// Forgets an outcome that OpOS did not match.
    pub fn forget(&self, stem: &str, key: &str) {
        let _ = fs::remove_file(self.path(stem, key));
    }
}

/// `exit`, `stdout` and `stderr`, each after its length.
fn encode(o: &Outcome) -> Vec<u8> {
    let mut out = Vec::new();
    for part in [o.exit.as_bytes(), &o.stdout, &o.stderr] {
        out.extend_from_slice(&(part.len() as u64).to_le_bytes());
        out.extend_from_slice(part);
    }
    out
}

fn decode(mut data: &[u8]) -> Option<Outcome> {
    let mut next = || {
        let (len, rest) = data.split_first_chunk::<8>()?;
        let len = usize::try_from(u64::from_le_bytes(*len)).ok()?;
        let part = rest.get(..len)?.to_vec();
        data = &rest[len..];
        Some(part)
    };
    let (exit, stdout, stderr) = (String::from_utf8(next()?).ok()?, next()?, next()?);
    data.is_empty().then_some(Outcome { exit, stdout, stderr })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("opos-winresults-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn outcome() -> Outcome {
        Outcome { exit: "exit=0x00000007".into(), stdout: b"a\r\nb\0".to_vec(), stderr: Vec::new() }
    }

    #[test]
    fn an_outcome_comes_back_whole_or_not_at_all() {
        let o = outcome();
        let data = encode(&o);
        assert!(decode(&data).is_some_and(|d| d == o));
        for cut in 0..data.len() {
            assert!(decode(&data[..cut]).is_none(), "cut at {cut}");
        }
        assert!(decode(&[data.as_slice(), b"x"].concat()).is_none());
        assert!(decode(&[0xFF; 40]).is_none());
    }

    #[test]
    fn the_store_keeps_forgets_and_can_be_asked_afresh() {
        let dir = temp("store");
        let s = Store::at(dir.clone(), false).unwrap();
        let (a, b) = ("0".repeat(KEY_LEN), "1".repeat(KEY_LEN));
        assert!(s.get("hello-md", &a).is_none());
        s.put("hello-md", &a, &outcome());
        assert!(s.get("hello-md", &a).is_some_and(|o| o == outcome()));
        assert!(s.get("hello-md", &b).is_none() && s.get("hello-md3", &a).is_none());
        s.put_program("hello-md", &a, b"MZ");
        assert_eq!(s.program("hello-md", &a).as_deref(), Some(&b"MZ"[..]));
        assert!(s.program("hello-md", &b).is_none() && s.get("hello-md", &a).is_some());
        let fresh = Store::at(dir.clone(), true).unwrap();
        assert!(fresh.get("hello-md", &a).is_none() && fresh.program("hello-md", &a).is_none());
        // Nothing is old enough to be cleaned out, until it is.
        s.clean();
        assert!(s.program("hello-md", &a).is_some());
        let exe = s.path("hello-md", &a).with_extension("exe");
        fs::File::options().write(true).open(&exe).unwrap().set_modified(SystemTime::now() - KEEP - Duration::from_secs(60)).unwrap();
        s.clean();
        assert!(!exe.exists() && s.get("hello-md", &a).is_some());
        s.forget("hello-md", &a);
        assert!(s.get("hello-md", &a).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_key_changes_with_everything_the_run_depends_on() {
        let dir = temp("keys");
        let (src, inner, outer, beside) = (dir.join("p.c"), dir.join("inner.h"), dir.join("outer.h"), dir.join("beside.txt"));
        fs::write(&src, "#include <stdio.h>\n#  include \"outer.h\"\n").unwrap();
        fs::write(&outer, "#include \"inner.h\"\n").unwrap();
        fs::write(&inner, "#include \"outer.h\"\nint x;\n").unwrap();
        fs::write(&beside, "1").unwrap();
        let key = |tool: &str, args: &str| Keys::new(&[beside.clone()]).unwrap().key(&[src.clone()], tool, args).unwrap();
        let mut seen = BTreeSet::from([key("mt", "a")]);
        assert!(!seen.insert(key("mt", "a")), "the same inputs give the same key");
        assert!(seen.insert(key("md", "a")) && seen.insert(key("mt", "b")) && seen.insert(key("mta", "")));
        fs::write(&inner, "#include \"outer.h\"\nint y;\n").unwrap();
        assert!(seen.insert(key("mt", "a")), "a header included by a header");
        fs::write(&beside, "2").unwrap();
        assert!(seen.insert(key("mt", "a")), "a file beside every program");
        fs::remove_dir_all(dir).unwrap();
    }
}
