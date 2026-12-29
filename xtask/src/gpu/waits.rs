//! Checks that need a piece of Phase 8 or 9 not merged yet. Phase 9's pieces
//! count from 101: its piece 8 is 108.
//!
//! Merging a piece adds its number to [`MERGED`]. From then on its checks
//! run, and one that is still refused fails the run. Until then every run
//! lists them: `OPOS-WAITS <check>: <pieces missing>`.
//!
//! * [`CHECKS`] has the joined checks of ROADMAP's Phases 8 and 9. One made in a
//!   step answers in the serial log (or the harness does, with [`checked`]):
//!   `OPOS-CHECKED <check>` when it passed, `OPOS-UNSUPPORTED <check>` when it
//!   met `Unsupported`. A ready one that says neither fails too. One made by
//!   a crate's host tests is named in that crate's sources.
//! * Host tests carry `#[ignore = "waits: 10"]` or `"waits: 4, 10"`. They run
//!   once all these pieces are merged. Those of one crate that wait for
//!   different pieces need different names.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The pieces that are merged.
pub const MERGED: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 101, 102, 103, 104, 105, 106, 107, 108, 109, 112, 113, 114, 115, 121, 122];

pub struct Check {
    pub name: &'static str,
    /// The piece that writes it.
    pub piece: u8,
    /// What it needs besides.
    pub needs: &'static [u8],
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The host tests of this crate.
    Host(&'static str),
    /// This step in QEMU.
    Step(&'static str),
}
use Place::{Host, Step};

const fn check(name: &'static str, piece: u8, needs: &'static [u8], place: Place) -> Check {
    Check { name, piece, needs, place }
}

pub const CHECKS: &[Check] = &[
    check("4-layer-in-opos", 4, &[2], Step("gpu")),
    check("6-saved-on-the-compositors-shaders", 6, &[13], Host("opos-shader-passes")),
    check("10-scenes-against-warp", 10, &[4, 7, 8, 11], Host("opos-gpuscenes")),
    check("10-scenes-without-avx2", 10, &[2, 4, 7, 8, 11], Step("gpu")),
    check("11-scenes-in-opos", 11, &[2, 4, 10], Step("gpu")),
    check("13-pictures-on-the-software-adapter", 13, &[4, 10, 14], Step("gpu")),
    check("13-device-lost-in-an-animation", 13, &[4, 10, 14], Step("gpu")),
    check("13-renderer-chosen", 13, &[4, 10, 14], Step("gpu")),
    check("14-presents-late-or-never", 14, &[2], Step("gpu-kernel")),
    check("14-owner-killed-after-a-present", 14, &[2], Step("gpu-kernel")),
    check("15-pictures-never-change-while-read", 15, &[2, 4], Step("gpu")),
    check("15-ready-never-comes", 15, &[2, 4], Step("gpu")),
    check("15-sized-while-presenting", 15, &[2, 4], Step("gpu")),
    check("17-scenes-shaders-in-the-simulator", 17, &[16, 24], Host("opos-xe-compiler")),
    check("17-random-shaders-in-the-simulator", 17, &[16, 24], Host("opos-xe-compiler")),
    check("18-batches-replayed", 18, &[4, 10, 11, 16, 17, 19, 24], Host("opos-xe-user")),
    check("20-writes-allowed-and-awake", 20, &[2, 19], Host("opos-xe")),
    check("20-a-thousand-resets", 20, &[2, 19], Host("opos-xe")),
    check("20-kernel-tests-on-the-model", 20, &[2, 19], Step("gpu-kernel")),
    check("21-screen-on-the-model", 21, &[14, 19, 20], Step("gpu-kernel")),
    check("23-sized-fifty-times", 23, &[14], Step("gpu")),
    check("24-over-decode", 24, &[16, 19], Host("opos-xe-eu")),
    check("25-three-programs-sized-hung-killed", 25, &[2, 4, 11, 14, 15], Step("gpu")),
    check("25-two-programs-beside-an-animating-desktop", 25, &[2, 4, 11, 14, 15], Step("gpu")),
    check("25-task-managers-figures", 25, &[2, 4], Step("gpu")),
    // Phase 9.
    check("102-programs-that-were-refused", 102, &[108, 110, 111], Host("opos-dxbc")),
    check("103-programs-that-were-refused", 103, &[108, 110, 111], Host("opos-dxil")),
    check("110-geometry-with-compiled-code", 110, &[108], Host("opos-raster")),
    check("111-scenes-with-patches", 111, &[108, 110], Host("opos-gpuscenes")),
    check("113-chains-with-real-devices", 113, &[115, 119, 123], Step("d3d")),
    check("113-proxy-dxgi", 113, &[106], Step("d3d")),
    check("115-shaders-of-every-stage", 115, &[108, 110, 111], Step("d3d")),
    check("117-fixed-functions-full-screen", 117, &[104, 110, 113], Step("d3d")),
    check("119-shaders-of-every-stage", 119, &[103, 108, 110, 111], Step("d3d")),
    check("122-our-shaders-on-warp", 122, &[102, 121], Host("opos-d3d-compiler")),
];

impl Check {
    /// The pieces it still waits for.
    fn missing(&self, merged: &[u8]) -> Vec<u8> {
        missing(&[&[self.piece][..], self.needs].concat(), merged)
    }
}

fn missing(needs: &[u8], merged: &[u8]) -> Vec<u8> {
    let mut m: Vec<u8> = needs.iter().copied().filter(|n| !merged.contains(n)).collect();
    m.sort_unstable();
    m
}

fn waits_line(check: &str, pieces: &[u8]) -> String {
    format!("OPOS-WAITS {check}: {}\n", pieces.iter().map(u8::to_string).collect::<Vec<_>>().join(", "))
}

/// Whether [`CHECKS`]' `name` is to run.
pub fn ready(name: &str) -> bool {
    CHECKS.iter().any(|c| c.name == name && c.missing(MERGED).is_empty())
}

/// What still waits, for the report.
pub fn waiting() -> String {
    CHECKS.iter().filter(|c| !c.missing(MERGED).is_empty()).map(|c| waits_line(c.name, &c.missing(MERGED))).collect()
}

/// The line that says `name` passed.
pub fn checked(name: &str) -> String {
    format!("OPOS-CHECKED {name}")
}

/// Whether the ready checks of `step` have all passed, by what its machines
/// wrote.
pub fn verdict(step: &str, lines: &[String]) -> Result<(), String> {
    judge(CHECKS, MERGED, step, lines)
}

fn judge(checks: &[Check], merged: &[u8], step: &str, lines: &[String]) -> Result<(), String> {
    let said = |word: &str| -> Vec<&str> { lines.iter().filter_map(|l| l.split_once(word)?.1.split_whitespace().next()).collect() };
    let (passed, refused) = (said("OPOS-CHECKED "), said("OPOS-UNSUPPORTED "));
    let mut wrong: Vec<String> = passed.iter().chain(&refused).filter(|n| !checks.iter().any(|c| c.name == **n)).map(|n| format!("{n} is not in the table of checks (xtask/src/gpu/waits.rs)")).collect();
    for c in checks.iter().filter(|c| matches!(c.place, Step(s) if s == step) && c.missing(merged).is_empty()) {
        if refused.contains(&c.name) {
            wrong.push(format!("{} has all it needs, but met Unsupported", c.name));
        } else if !passed.contains(&c.name) {
            wrong.push(format!("{} has all it needs, but did not run", c.name));
        }
    }
    if wrong.is_empty() { Ok(()) } else { Err(format!("the step {step}: {}", wrong.join("; "))) }
}

/// Runs the host tests of `packages` that have what they waited for; the
/// report's lines, with everything that waits.
pub fn host_tests(packages: &[&str]) -> Result<String, String> {
    let folders = folders(&crate::root())?;
    let (mut report, mut passed, mut wrong) = (waiting(), 0, Vec::new());
    for package in packages {
        let folder = folders.get(*package).ok_or(format!("no crate is called {package}"))?;
        let mut sources = Vec::new();
        rust_files(folder, &mut sources)?;
        for c in CHECKS.iter().filter(|c| matches!(c.place, Host(p) if p == *package) && c.missing(MERGED).is_empty()) {
            if !sources.iter().any(|s| tests(s, c.name)) {
                wrong.push(format!("{} has all it needs, but no test of {package} names it", c.name));
            }
        }
        let mut now = Vec::new();
        for source in &sources {
            for (test, needs) in waiting_tests(source).map_err(|e| format!("{package}: {e}"))? {
                match missing(&needs, MERGED) {
                    m if m.is_empty() => now.push(test),
                    m => report.push_str(&waits_line(&format!("{package} {test}"), &m)),
                }
            }
        }
        if !now.is_empty() {
            match run_ignored(package, &now) {
                Ok(n) => passed += n,
                Err(e) => wrong.push(e),
            }
        }
    }
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    if passed > 0 {
        report.push_str(&format!("host tests that waited for another piece: {passed} passed, 0 failed\n"));
    }
    Ok(report)
}

/// Whether a source names a check in a comment above a test.
fn tests(source: &str, check: &str) -> bool {
    let mut named = false;
    source.lines().map(str::trim).any(|l| {
        named |= l.starts_with("//") && l.contains(check);
        named && l == "#[test]"
    })
}

/// Runs the ignored tests of `package` that are called `tests`.
fn run_ignored(package: &str, tests: &[String]) -> Result<u64, String> {
    let cargo = |rest: &[&str]| -> Result<(bool, String), String> {
        let o = crate::cargo().args(["test", "--quiet", "--release"]).args(crate::host_packages([package])).args(["--", "--ignored"]).args(rest).output();
        let o = o.map_err(|e| format!("running cargo: {e}"))?;
        Ok((o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))))
    };
    let (_, list) = cargo(&["--list"])?;
    let paths = chosen(&list, tests)?;
    let (ok, out) = cargo(&[&["--exact"][..], paths.as_slice()].concat())?;
    if !ok {
        println!("{out}");
        return Err(format!("{package}: tests that waited for another piece failed"));
    }
    println!("    {} passed that waited for another piece: {package}", paths.len());
    Ok(paths.len() as u64)
}

/// The full names, out of the test programs' `list`, of the functions `tests`.
fn chosen<'a>(list: &'a str, tests: &[String]) -> Result<Vec<&'a str>, String> {
    let all: Vec<&str> = list.lines().filter_map(|l| l.strip_suffix(": test")).collect();
    let mut paths = Vec::new();
    for t in tests {
        let found = all.iter().filter(|p| p.rsplit("::").next() == Some(t.as_str()));
        let before = paths.len();
        paths.extend(found);
        if paths.len() == before {
            return Err(format!("the test {t} waited for another piece and is not among the ignored ones"));
        }
    }
    Ok(paths)
}

/// The tests in `source` with `#[ignore = "waits: ..."]`, and their pieces.
fn waiting_tests(source: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    const MARK: &str = "#[ignore = \"waits: ";
    let mut out = Vec::new();
    let mut lines = source.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some(rest) = line.strip_prefix(MARK) else { continue };
        let pieces = rest.split('"').next().unwrap_or("");
        let needs = pieces.split(',').map(|n| n.trim().parse()).collect::<Result<Vec<u8>, _>>().map_err(|_| format!("bad pieces in {line:?}"))?;
        let name = lines.by_ref().find_map(|l| l.strip_prefix("fn ")?.split('(').next()).ok_or(format!("no test follows {line:?}"))?;
        out.push((name.to_string(), needs));
    }
    Ok(out)
}

/// The folder of each crate of the workspace.
fn folders(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let text = |p: &Path| fs::read_to_string(p).map_err(|e| format!("reading {}: {e}", p.display()));
    let workspace = text(&root.join("Cargo.toml"))?;
    let members = workspace.split_once("\nmembers = [").and_then(|(_, r)| r.split_once(']')).ok_or("Cargo.toml has no members")?.0;
    let mut out = BTreeMap::new();
    for member in members.split('"').skip(1).step_by(2) {
        let folder = root.join(member);
        let manifest = text(&folder.join("Cargo.toml"))?;
        let name = manifest.lines().find_map(|l| l.strip_prefix("name = \"")?.strip_suffix('"')).ok_or(format!("{member} has no name"))?;
        out.insert(name.to_string(), folder);
    }
    Ok(out)
}

/// The text of the Rust files of the crate in `folder`; crates inside it are
/// not its own.
pub fn rust_files(folder: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = fs::read_dir(folder).map_err(|e| format!("reading {}: {e}", folder.display()))?.filter_map(|e| Some(e.ok()?.path())).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if !path.join("Cargo.toml").exists() {
                rust_files(&path, out)?;
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(l: &[&str]) -> Vec<String> {
        l.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn a_ready_check_must_pass() {
        let checks = [check("1-a", 1, &[2], Step("gpu")), check("3-b", 3, &[2], Step("gpu")), check("2-c", 2, &[], Step("gpu-kernel"))];
        let judge = |merged: &[u8], l: &[&str]| super::judge(&checks, merged, "gpu", &lines(l));
        // Nothing is there: refusing is waiting.
        assert!(judge(&[1], &["[a:3] OPOS-UNSUPPORTED 1-a"]).is_ok());
        assert!(judge(&[1], &[]).is_ok());
        // Ready: it must have run, and passed.
        assert!(judge(&[1, 2], &["[a:3] OPOS-CHECKED 1-a", "OPOS-UNSUPPORTED 3-b"]).is_ok());
        assert!(judge(&[1, 2], &["OPOS-UNSUPPORTED 1-a"]).unwrap_err().contains("met Unsupported"));
        assert!(judge(&[1, 2], &["OPOS-CHECKED 1-a", "OPOS-UNSUPPORTED 1-a"]).is_err());
        assert!(judge(&[1, 2], &[]).unwrap_err().contains("1-a has all it needs, but did not run"));
        assert!(judge(&[1, 2], &["OPOS-CHECKED 1-ab"]).unwrap_err().contains("1-ab is not in the table"));
        assert_eq!(checks[1].missing(&[1]), [2, 3]);
        assert_eq!(waits_line("3-b", &[2, 3]), "OPOS-WAITS 3-b: 2, 3\n");
    }

    #[test]
    fn a_name_without_a_test_is_no_check() {
        assert!(tests("//! `3-b`.\n\n    #[test]\n    fn a() {}", "3-b"));
        assert!(!tests("//! `3-b`.\n\nfn a() {}", "3-b") && !tests("#[test]\nfn a() {}\n// 3-b", "3-b"));
        assert!(!tests("const A: &str = \"3-b\";\n#[test]\nfn a() {}", "3-b"));
    }

    /// Every piece of Phase 8 that others waited for is merged.
    #[test]
    fn nothing_of_phase_8_waits() {
        assert!(CHECKS.iter().filter(|c| c.piece < 100).all(|c| c.missing(MERGED).is_empty()));
    }

    #[test]
    fn the_table_is_in_order() {
        for (i, c) in CHECKS.iter().enumerate() {
            assert!(c.name.starts_with(&format!("{}-", c.piece)) && !c.needs.contains(&c.piece), "{}", c.name);
            assert!(CHECKS[..i].iter().all(|d| d.name != c.name), "{} twice", c.name);
            assert!(c.needs.iter().chain([&c.piece]).all(|p| (1..=26).contains(p) || (101..=127).contains(p)), "{}", c.name);
            match c.place {
                Host(package) => assert!(crate::HOST_TESTS.iter().any(|(_, p)| p.contains(&package)), "{package}"),
                Step(step) => assert!(crate::SIDE_BY_SIDE.contains(&step), "{step}"),
            }
        }
        assert!(MERGED.is_sorted() && ready("4-layer-in-opos") == [2, 4].iter().all(|p| MERGED.contains(p)));
    }

    #[test]
    fn waiting_tests_are_found_and_chosen() {
        // Put together here, so that this file has none itself.
        let mark = |p: &str| format!("    #[test]\n    #[ignore = \"waits: {p}\"]\n");
        let source = format!("{}    fn first() {{}}\n{}    #[should_panic]\n    fn second() -> R {{}}\n#[ignore = \"slow\"]\nfn third() {{}}", mark("10"), mark("4, 10"));
        let found = waiting_tests(&source).unwrap();
        assert_eq!(found, [("first".to_string(), vec![10]), ("second".to_string(), vec![4, 10])]);
        assert!(waiting_tests(&mark("ten")).is_err() && waiting_tests(&mark("10")).is_err());
        let list = "tests::first: test\nother::first: test\ntests::first_of_all: test\n\n3 tests, 0 benchmarks\n";
        assert_eq!(chosen(list, &lines(&["first"])).unwrap(), ["tests::first", "other::first"]);
        assert!(chosen(list, &lines(&["second"])).is_err());
    }

    #[test]
    fn every_host_test_package_has_a_folder() {
        let folders = folders(&crate::root()).unwrap();
        for package in crate::HOST_TESTS.iter().flat_map(|(_, p)| *p) {
            assert!(folders.contains_key(*package), "{package}");
        }
    }
}
