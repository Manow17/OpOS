//! Shaders in files, and what Windows's compiler was measured to say of them.
#![allow(dead_code)] // each test file uses its part

use opos_hlsl::{Input, Unit, read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// `win/tests/d3d/hlsl`.
pub fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/d3d/hlsl")
}

/// The folder of `world.hlsl`, which the shaders of a recording include.
fn world() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../gpu/d3d/dxbc/windows")
}

/// One of `tests/data`; or, if `variable` is set, the file it names, not packed.
pub fn read_or(name: &str, variable: &str) -> Vec<u8> {
    match std::env::var_os(variable) {
        Some(file) => std::fs::read(file).expect("the file the variable names"),
        None => read_packed(name),
    }
}

pub fn read_packed(name: &str) -> Vec<u8> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(format!("{name}.z"));
    let packed = std::fs::read(file).expect("the packed file");
    let (size, packed) = packed.split_at(4);
    let mut all = vec![0; u32::from_le_bytes(size.try_into().unwrap()) as usize];
    assert_eq!(opos_inflate::inflate::zlib(packed, &mut all), Ok(all.len()));
    all
}

/// A file and what it is compiled for, as its first lines and the judges have it.
pub struct Asked {
    pub file: PathBuf,
    source: Vec<u8>,
    entry: String,
    profile: String,
    flags: u32,
}

impl Asked {
    pub fn of(file: &Path, profile: &str) -> Asked {
        let source = std::fs::read(file).expect("a shader");
        let text = String::from_utf8_lossy(&source).into_owned();
        let head = |word: &str| text.lines().map_while(|l| l.strip_prefix("// ")).find_map(|l| l.strip_prefix(word)?.strip_prefix(' ')).map(str::trim);
        let entry = head("entry").unwrap_or("main").into();
        let flags = head("flags").map_or(0, |f| u32::from_str_radix(f, 16).unwrap());
        Asked { file: file.into(), source, entry, profile: profile.into(), flags }
    }

    pub fn name(&self) -> &str {
        self.file.file_name().unwrap().to_str().unwrap()
    }

    pub fn read(&self) -> Result<(Unit, String), String> {
        let (major, minor) = (self.profile.get(3..4).unwrap_or(""), self.profile.get(5..).unwrap_or(""));
        let mut defines = vec![("__SHADER_TARGET_MAJOR", major), ("__SHADER_TARGET_MINOR", minor)];
        if (major, minor) == ("4", "0") {
            defines.push(("sample", "")); // no word of Direct3D 10
        }
        let folders = [world(), self.file.parent().unwrap().into()];
        let mut include = |name: &str, _| folders.iter().find_map(|f| std::fs::read(f.join(name)).ok());
        read(&mut Input { source: &self.source, name: self.name(), defines: &defines, include: &mut include, entry: &self.entry, profile: &self.profile, flags: self.flags })
    }
}

impl std::fmt::Display for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.name(), self.profile)
    }
}

/// Runs `f` for every one on eight threads and gives what it found wrong.
pub fn all<T: Sync>(of: &[T], f: impl Fn(&T) -> Option<String> + Sync) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let mut wrong: Vec<String> = std::thread::scope(|s| {
        let work = || std::iter::from_fn(|| of.get(next.fetch_add(1, Ordering::Relaxed))).filter_map(&f).collect::<Vec<_>>();
        let threads: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    wrong.sort();
    wrong
}
