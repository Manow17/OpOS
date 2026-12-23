//! `cargo xtask warp`: every scene drawn again with Direct3D 11 on WARP by
//! `gpu/scenes/windows/warp.cpp`, compared with the stored pictures. Piece 11's.
//!
//! It draws each three times (once with junk in every new texture), which
//! must give one picture, and once for each command that can be missing and
//! each draw that can be a pixel off, which the comparison must notice.
//! `cargo xtask warp store` keeps the pictures as the new references, and the
//! list of states with them. No window is opened. It needs `g++` (WinLibs):
//! in `OPOS_MINGW_UCRT`'s or `OPOS_MINGW_MSVCRT`'s folder, or on the path.

use std::path::{Path, PathBuf};
use std::process::Command;

/// How many processes draw the changes, next to one for each of the three
/// pictures. WARP mostly waits for its own threads, so these are cheap.
const CHANGES: usize = 12;

pub fn command(args: &[String]) -> Result<(), String> {
    let store: &[&str] = match args {
        [] => &[],
        [a] if a == "store" => &["store"],
        _ => return Err("cargo xtask warp [store]".into()),
    };
    if !cfg!(windows) {
        return Err("WARP is Windows's".into());
    }
    let (dir, scenes) = (crate::out_dir().join("gpu"), crate::root().join("gpu/scenes"));
    let drawn = dir.join("scenes");
    std::fs::create_dir_all(&drawn).map_err(|e| format!("{}: {e}", drawn.display()))?;

    crate::step("Building warp.exe and the scenes' recorder");
    let warp = dir.join("warp.exe");
    ran(Command::new(compiler()).args(["-std=c++17", "-O1", "-Wall", "-Wextra", "-Werror", "-static"]).arg(scenes.join("windows/warp.cpp")).arg("-o").arg(&warp).args(["-ld3d11", "-ld3dcompiler_47", "-ldxguid"]))?;
    tool(&["record".as_ref(), &drawn], &[])?;

    crate::step("Drawing the scenes with WARP");
    let changed = drawn.join("changed");
    let mut jobs: Vec<(&Path, &str, Vec<String>)> = vec![(&drawn, "first", vec![]), (&drawn, "second", vec![]), (&drawn, "dirty", ["0", "1", "dirty"].map(String::from).to_vec())];
    jobs.extend((0..CHANGES).map(|n| (changed.as_path(), "first", vec![n.to_string(), CHANGES.to_string()])));
    let done = crate::par::map(&jobs, jobs.len(), |(from, end, part)| ran(Command::new(&warp).arg(scenes.join("windows")).arg(from).arg(end).args(part)));
    done.into_iter().collect::<Result<Vec<()>, String>>()?;

    crate::step("Comparing");
    tool(&["judge".as_ref(), &drawn, &scenes.join("warp")], store)
}

/// `gpu/scenes/examples/warp.rs`.
fn tool(paths: &[&Path], more: &[&str]) -> Result<(), String> {
    ran(crate::cargo().args(["run", "--quiet", "--release", "--package", "opos-gpuscenes", "--features", "record", "--example", "warp", "--"]).args(paths).args(more))
}

fn compiler() -> PathBuf {
    let named = ["OPOS_MINGW_UCRT", "OPOS_MINGW_MSVCRT"].into_iter().filter_map(std::env::var_os);
    named.map(|bin| Path::new(&bin).join("g++.exe")).find(|p| p.is_file()).unwrap_or_else(|| "g++".into())
}

fn ran(cmd: &mut Command) -> Result<(), String> {
    let name = Path::new(cmd.get_program()).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let status = cmd.status().map_err(|e| format!("starting {name}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{name} failed")) }
}
