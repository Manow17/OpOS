//! The programs of `win/tests/d3d`: what their first lines say
//! (`helpers/judge.h`), how they are built, and what they do with
//! Microsoft's DLLs, kept in `build/d3d/<program>` until a source changes.

use super::compare::Answer;
use crate::winresults::Keys;
use crate::{ctests, par};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How many programs are built, or run, at the same time.
pub const LANES: usize = 4;

pub struct Program {
    /// Its place below `win/tests/d3d`, with `-` between folders.
    pub name: String,
    source: PathBuf,
    /// The pieces of Phase 9 it waits for.
    pub waits: Vec<u8>,
    /// The joined check of `gpu/waits.rs` it is.
    pub check: Option<String>,
    /// It runs with Microsoft's DLLs alone.
    pub windows_only: bool,
    /// Entry point and profile of what `<program>.hlsl` holds.
    shaders: Vec<(String, String)>,
}

/// Every program whose name starts with one of `only`; all without one.
pub fn all(only: &[String]) -> Result<Vec<Program>, String> {
    let root = crate::root().join("win/tests/d3d");
    let mut found = Vec::new();
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).map_err(|e| format!("reading {}: {e}", folder.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "cpp") {
                found.push(program(&root, path)?);
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    if !only.is_empty() {
        found.retain(|p| only.iter().any(|o| p.name.starts_with(o.as_str())));
        if found.is_empty() {
            return Err(format!("no program of win/tests/d3d starts with {}", only.join(" or ")));
        }
    }
    Ok(found)
}

fn program(root: &Path, source: PathBuf) -> Result<Program, String> {
    let text = String::from_utf8_lossy(&crate::read(&source)?).into_owned();
    let place = source.strip_prefix(root).unwrap_or(&source).with_extension("");
    let name = place.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("-");
    parse(name, source, &text)
}

fn parse(name: String, source: PathBuf, text: &str) -> Result<Program, String> {
    let mut p = Program { name, source, waits: Vec::new(), check: None, windows_only: false, shaders: Vec::new() };
    for (word, rest) in text.lines().take_while(|l| l.starts_with("//")).filter_map(|l| l[2..].trim().split_once(": ")) {
        match word {
            "waits" => p.waits = rest.split(',').map(|n| n.trim().parse()).collect::<Result<_, _>>().map_err(|_| format!("{}: which pieces are {rest:?}?", p.name))?,
            "check" => p.check = Some(rest.trim().into()),
            "windows only" => p.windows_only = true,
            "shader" => match rest.split_whitespace().collect::<Vec<_>>()[..] {
                [entry, profile] => p.shaders.push((entry.into(), profile.into())),
                _ => return Err(format!("{}: a shader is NAME PROFILE, not {rest:?}", p.name)),
            },
            _ => {}
        }
    }
    Ok(p)
}

impl Program {
    pub fn folder(&self) -> PathBuf {
        super::folder().join(&self.name)
    }

    pub fn exe(&self) -> String {
        format!("{}.exe", self.name)
    }

    fn sources(&self) -> Vec<PathBuf> {
        let hlsl = self.source.with_extension("hlsl");
        [vec![self.source.clone()], if self.shaders.is_empty() { vec![] } else { vec![hlsl] }].concat()
    }

    /// Builds it and runs it with Microsoft's DLLs, if a source, the compiler
    /// or Windows has changed since; what it did there.
    fn prepare(&self, keys: &Keys, compiler: &str) -> Result<Answer, String> {
        let (folder, key) = (self.folder(), keys.key(&self.sources(), compiler, "")?);
        let kept = folder.join("key");
        if fs::read_to_string(&kept).is_ok_and(|k| k == key) {
            return Answer::read(&folder.join("microsoft"), &self.name);
        }
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).map_err(|e| format!("creating {}: {e}", folder.display()))?;
        self.build(&folder)?;
        let answer = self.run_on_windows("microsoft", &[])?;
        answer.is_microsofts().map_err(|e| format!("{} with Microsoft's DLLs: {e}", self.name))?;
        crate::write(&kept, key.as_bytes())?;
        Ok(answer)
    }

    fn build(&self, folder: &Path) -> Result<(), String> {
        let mut shaders = String::new();
        for (entry, profile) in &self.shaders {
            let out = folder.join(format!("{entry}.h"));
            // The old compiler up to 5.1, the new one from 6.0.
            let new = profile.split('_').nth(1).and_then(|m| m.parse::<u8>().ok()).ok_or(format!("{}: no profile is called {profile}", self.name))? >= 6;
            let mut cmd = sdk(if new { "dxc.exe" } else { "fxc.exe" })?;
            cmd.args(["-nologo", "-T", profile, "-E", entry, "-Vn", entry, "-Fh"]).arg(&out).arg(self.source.with_extension("hlsl"));
            ran(&mut cmd, &format!("{entry} of {}", self.name))?;
            shaders.push_str(&String::from_utf8_lossy(&crate::read(&out)?));
        }
        crate::write(&folder.join("shaders.h"), shaders.as_bytes())?;
        let mut cl = sdk("cl.exe")?;
        cl.current_dir(folder).args(["/nologo", "/O2", "/MT", "/EHsc", "/std:c++17", "/W3", "/WX", "/I."]);
        cl.arg(&self.source).arg(format!("/Fe:{}", self.exe())).arg(format!("/Fo:{}.obj", self.name));
        ran(&mut cl, &self.name)
    }

    /// Runs it on Windows with `dlls` beside it, in a folder `place` of its own.
    pub fn run_on_windows(&self, place: &str, dlls: &[PathBuf]) -> Result<Answer, String> {
        let folder = self.folder().join(place);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).map_err(|e| format!("creating {}: {e}", folder.display()))?;
        let exe = self.folder().join(self.exe());
        for file in dlls.iter().chain([&exe, &crate::runner()]) {
            fs::copy(file, folder.join(file.file_name().unwrap_or_default())).map_err(|e| format!("copying {}: {e}", file.display()))?;
        }
        crate::write(&folder.join("tests.txt"), format!("{}\n", self.exe()).as_bytes())?;
        let mut runner = Command::new(folder.join("runtests.exe"));
        runner.current_dir(&folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut runner, CREATE_NO_WINDOW);
        }
        let mut runner = runner.spawn().map_err(|e| format!("starting the runner for {}: {e}", self.name))?;
        crate::job::ends_with_us(&runner);
        runner.wait().map_err(|e| format!("running {}: {e}", self.name))?;
        Answer::read(&folder, &self.name)
    }
}

/// Builds what has changed, side by side, and what each program does with
/// Microsoft's DLLs.
pub fn prepare(programs: &[Program]) -> Result<Vec<Answer>, String> {
    let keys = Keys::new(&[])?;
    let compiler = ctests::msvc_version()?;
    collect(par::map(programs, LANES, |p| p.prepare(&keys, &compiler)))
}

/// All of them, or every error.
pub fn collect<T>(done: Vec<Result<T, String>>) -> Result<Vec<T>, String> {
    let (good, bad): (Vec<_>, Vec<_>) = done.into_iter().partition(Result::is_ok);
    if bad.is_empty() { Ok(good.into_iter().flatten().collect()) } else { Err(bad.into_iter().filter_map(Result::err).collect::<Vec<_>>().join("\n")) }
}

/// A tool of the SDK or of the compiler.
fn sdk(name: &str) -> Result<Command, String> {
    ctests::msvc_command(name)?.ok_or("the programs of win/tests/d3d need Microsoft's C++ Build Tools".into())
}

fn ran(cmd: &mut Command, what: &str) -> Result<(), String> {
    super::output(cmd).map(drop).map_err(|e| format!("building {what}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_lines_say_what_a_program_needs() {
        let text = "// A triangle.\n// waits: 114, 115\n// shader: corners vs_5_0\n// check: 113-proxy-dxgi\n#include <x>\n// waits: 9\n";
        let p = parse("a".into(), "a.cpp".into(), text).unwrap();
        assert_eq!((p.waits, p.check.as_deref(), p.windows_only), (vec![114, 115], Some("113-proxy-dxgi"), false));
        assert_eq!(p.shaders, [("corners".to_string(), "vs_5_0".to_string())]);
        assert!(parse("a".into(), "a.cpp".into(), "// waits: soon\n").is_err());
        assert!(parse("a".into(), "a.cpp".into(), "// shader: corners\n").is_err());
    }

    /// A check a program names must be one of the table's, in this step.
    #[test]
    fn programs_name_checks_that_exist() {
        use crate::gpu::waits::{CHECKS, Place};
        for p in all(&[]).unwrap() {
            if let Some(check) = &p.check {
                assert!(CHECKS.iter().any(|c| c.name == check && c.place == Place::Step("d3d")), "{}: {check}", p.name);
            }
        }
    }
}
