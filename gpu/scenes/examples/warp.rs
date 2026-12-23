//! The two halves of `cargo xtask warp` around `windows/warp.cpp`:
//!
//! * `record <dir>`: writes every scene there as text, once as it is and,
//!   in `changed`, once for each change that a comparison must notice;
//! * `judge <dir> <warp>`: looks at the pictures drawn from them, and
//!   compares with (or, with `store` behind it, writes) the references.
//!
//! The pictures are `.first`, `.second` and `.dirty`, which must be the
//! same, and those of the changes.

use opos_gpuscenes::change::{changes, file};
use opos_gpuscenes::compare::compare;
use opos_gpuscenes::record::{Shaders, record};
use opos_gpuscenes::{Case, cases};
use std::path::Path;
use std::{env, fs};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["record", dir] => write(Path::new(dir)),
        ["judge", dir, warp] => judge(Path::new(dir), Path::new(warp), false),
        ["judge", dir, warp, "store"] => judge(Path::new(dir), Path::new(warp), true),
        _ => Err("record <dir>, or judge <dir> <warp> [store]".into()),
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn write(dir: &Path) -> Result<(), String> {
    let shaders = Shaders::default();
    let changed = dir.join("changed");
    fs::create_dir_all(&changed).map_err(|e| e.to_string())?;
    for old in [dir, &changed] {
        // What an earlier run left would be drawn and judged once more.
        for file in fs::read_dir(old).map_err(|e| e.to_string())?.flatten().map(|f| f.path()) {
            if file.extension().is_some_and(|e| ["scene", "first", "second", "dirty"].iter().any(|x| e == *x)) {
                fs::remove_file(&file).map_err(|e| e.to_string())?;
            }
        }
    }
    let mut wrong = Vec::new();
    let mut count = 0;
    for case in cases() {
        let recording = match record(&case) {
            Ok(r) => r,
            Err(e) => {
                wrong.push(format!("{}: {e:?}", case.name));
                continue;
            }
        };
        let put = |dir: &Path, name: &str, change| fs::write(dir.join(format!("{name}.scene")), recording.text(&shaders, change)).map_err(|e| e.to_string());
        put(dir, case.name, None)?;
        for (change, _) in changes(&recording.commands) {
            put(&changed, &file(case.name, change), Some(change))?;
            count += 1;
        }
    }
    println!("{} scenes, {count} changes", cases().len());
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("\n")) }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn judge(dir: &Path, warp: &Path, store: bool) -> Result<(), String> {
    let mut wrong = Vec::new();
    let mut caught = 0;
    for case in cases() {
        match one(&case, dir, warp, store) {
            Ok(n) => caught += n,
            Err(e) => wrong.push(format!("{}: {e}", case.name)),
        }
    }
    let states = opos_gpuscenes::cover::text()?;
    let list = warp.join("STATES.md");
    if store {
        fs::write(&list, &states).map_err(|e| e.to_string())?;
    } else if read(&list)? != states.as_bytes() {
        wrong.push(format!("{} is out of date", list.display()));
    }
    println!("{} scenes the same three times, {caught} changes caught", cases().len() - wrong.len());
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("\n")) }
}

/// How many changes of this scene were caught.
fn one(case: &Case, dir: &Path, warp: &Path, store: bool) -> Result<usize, String> {
    let picture = |end: &str| read(&dir.join(format!("{}.{end}", case.name)));
    let first = picture("first")?;
    for (end, what) in [("second", "a second time"), ("dirty", "with junk in new textures")] {
        if picture(end)? != first {
            return Err(format!("another picture {what}"));
        }
    }
    let kept = warp.join(format!("{}.raw", case.name));
    if store {
        fs::write(&kept, &first).map_err(|e| e.to_string())?;
    } else if read(&kept)? != first {
        return Err(format!("not the picture in {}", kept.display()));
    }
    let recording = record(case).map_err(|e| format!("{e:?}"))?;
    let all = changes(&recording.commands);
    let mut missed = Vec::new();
    for (change, name) in &all {
        let got = read(&dir.join("changed").join(format!("{}.first", file(case.name, *change))))?;
        if compare(case, &got, &first).is_ok() {
            missed.push(format!("{change} ({name})"));
        }
    }
    if missed.is_empty() { Ok(all.len()) } else { Err(format!("nobody would notice {}", missed.join(", "))) }
}
