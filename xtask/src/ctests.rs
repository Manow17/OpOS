//! The Windows C test programs (`win/tests/c`): built with every toolchain
//! found on the host (MSVC `/MT` and `/MD`, MinGW-w64 with the MSVCRT and
//! UCRT runtimes), run on Windows to record the expected output, then run
//! in OpOS and compared byte for byte. A program with a
//! `// toolchains: mt md` line is built only with those (MinGW's C compiler
//! has no `__try`, for example).
//!
//! A program may also be C++ (`x.cpp`): MSVC builds it with `/EHsc`, MinGW
//! with `g++ -static`, so that the C++ runtime is inside the executable
//! (it uses only the system's exception functions); MSVC `/MD` builds
//! (`md`, and `md3`, which asks the compiler for the older layout of the
//! exception tables) use the system's vcruntime140.dll and
//! vcruntime140_1.dll, and the standard library DLL msvcp140.dll that goes
//! on the OpOS test disk only (see `host_msvcp140`). C++ programs use
//! `printf`, not iostreams. `OPOS_CTEST_ONLY=a,b cargo xtask ctest` runs
//! only the programs named.
//!
//! A program `x.c` with an `x.rc` beside it gets those resources (MSVC:
//! `rc` makes a `.res` linked with it; MinGW: `windres -O coff` makes an
//! object). A `// libs: version user32` line links those import libraries
//! with every toolchain; `// subsystem: windows` makes it a GUI program
//! (`/SUBSYSTEM:WINDOWS`, `-mwindows`).
//!
//! A program with an `// app: orbits` line drives one of the real GUI
//! programs of `desktop/tests/apps` (helpers/appdrive.h): the program is
//! built with the same toolchain, as `orbits-mt.exe` and so on, and goes
//! beside it. When programs differ from Windows, the files they left on
//! the OpOS disk (frames a program saved, say) are copied to
//! `build/ctests/diff/opos-files`, beside the run on Windows's in
//! `build/ctests/host`.
//!
//! A program that cannot be compared in a given run on Windows says so with
//! an `OPOS-CTEST-NOT-COMPARED: why` line on its standard error (wndshow.c,
//! when Windows keeps the foreground for the person using the desktop);
//! the summary lists such builds and why, and they are not counted as
//! matching (OpOS's outputs for them go to `build/ctests/not-compared`).
//!
//! The socket programs (`sock*.c`, Phase 6 piece 5) reach services on
//! the host ([`crate::netsvc`]: a UDP echo, the TCP service and a web
//! site, on 127.0.0.1) through `netsvc.txt` ("address tcp-port udp-port
//! http-port http-name"): 127.0.0.1 and `localhost` on Windows, 10.0.2.2
//! and `http.peer.test` in OpOS, whose QEMU has a virtio-net device on
//! QEMU's user-mode network (slirp) and an e1000e on the harness's
//! frame-level peer, which leases it an address and is the DNS server
//! that answers `http.peer.test` with 10.0.2.2 (Phase 6 piece 13).
//! The Winsock programs the drivers start (`// app:`) are in
//! `net/tests/apps`. A program's standard output
//! lines that start with `OPOS-METRIC ` are measurements: they are taken
//! out before the comparison and reported for both sides.
//!
//! Both runs use the same runner (`runtests.exe`, win/runner), which starts
//! each program with `CreateProcessW` and its output redirected to files.
//! For OpOS the programs, the runner and its list go on an OpFS disk image;
//! OpOS boots with it, the shell starts the runner, and the image is read
//! back here with the same file-system code the kernel uses.

use crate::image_check::FileDisk;
use crate::{netpeer, netsvc, qemu};
use opos_storage::opfs::{FormatOptions, Ino, Kind, Opfs};
use opos_storage::{Part, gpt};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// One way of building the programs.
struct Toolchain {
    /// Suffix of the executables (`hello-<name>.exe`).
    name: &'static str,
    kind: Recipe,
}

enum Recipe {
    /// `vcvars64.bat` and the runtime flag (`/MT` or `/MD`).
    Msvc(PathBuf, &'static str),
    /// The `bin` directory holding `gcc.exe`.
    Mingw(PathBuf),
}

const VCVARS: &str = r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat";

fn winlibs(flavour: &str) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        Path::new(&base)
            .join(r"Microsoft\WinGet\Packages")
            .join(format!("BrechtSanders.WinLibs.POSIX.{flavour}_Microsoft.Winget.Source_8wekyb3d8bbwe"))
            .join(r"mingw64\bin"),
    )
}

/// The toolchains present on this machine (overridable with OPOS_VCVARS,
/// OPOS_MINGW_MSVCRT and OPOS_MINGW_UCRT, the last two naming `bin`
/// directories).
fn toolchains() -> Vec<Toolchain> {
    let mut out = Vec::new();
    let vcvars = std::env::var_os("OPOS_VCVARS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(VCVARS));
    if vcvars.is_file() {
        out.push(Toolchain { name: "mt", kind: Recipe::Msvc(vcvars.clone(), "/MT") });
        out.push(Toolchain { name: "md", kind: Recipe::Msvc(vcvars.clone(), "/MD") });
        // The same with the older layout of the C++ exception tables
        // (`__CxxFrameHandler3`); only programs that name it are built.
        out.push(Toolchain { name: "md3", kind: Recipe::Msvc(vcvars, "/MD /d2FH4-") });
    }
    for (name, var, flavour) in [("mingw-msvcrt", "OPOS_MINGW_MSVCRT", "MSVCRT"), ("mingw-ucrt", "OPOS_MINGW_UCRT", "UCRT")] {
        let bin = std::env::var_os(var).map(PathBuf::from).or_else(|| winlibs(flavour));
        if let Some(bin) = bin.filter(|b| b.join("gcc.exe").is_file()) {
            out.push(Toolchain { name, kind: Recipe::Mingw(bin) });
        }
    }
    out
}

/// The test programs' names (`hello` for hello.c, `throw` for throw.cpp),
/// sorted.
fn programs(src: &Path) -> Result<Vec<String>, String> {
    let mut v: Vec<String> = fs::read_dir(src)
        .map_err(|e| format!("reading {}: {e}", src.display()))?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".c").or_else(|| n.strip_suffix(".cpp"))).map(String::from))
        .collect();
    v.sort();
    v.dedup();
    Ok(v)
}

/// Whether program `p` is C++ (`p.cpp`) rather than C (`p.c`).
fn is_cpp(src: &Path, p: &str) -> bool {
    src.join(format!("{p}.cpp")).is_file()
}

/// Program `p`'s source file.
fn source(src: &Path, p: &str) -> PathBuf {
    src.join(if is_cpp(src, p) { format!("{p}.cpp") } else { format!("{p}.c") })
}

/// The toolchains each program is built with: those named on its
/// `// toolchains: mt md` line (for code only some compilers take, such as
/// MSVC's `__try`), else all. Returns the names of the programs limited
/// that way, with their toolchains.
fn limits(src: &Path, progs: &[String]) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut out = BTreeMap::new();
    for p in progs {
        let path = source(src, p);
        let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        if let Some(names) = text.lines().find_map(|l| l.trim().strip_prefix("// toolchains:")) {
            out.insert(p.clone(), names.split_whitespace().map(String::from).collect());
        }
    }
    Ok(out)
}

/// `program: arguments` lines of tests.txt.
fn arguments(src: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = src.join("tests.txt");
    let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    Ok(text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once(": "))
        .map(|(p, a)| (p.trim().to_string(), a.to_string()))
        .collect())
}

/// The import libraries program `p` names on its `// libs: version user32`
/// line (without `.lib`), for both kinds of toolchain.
fn libs(src: &Path, p: &str) -> Result<Vec<String>, String> {
    let path = source(src, p);
    let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    Ok(text.lines().filter_map(|l| l.trim().strip_prefix("// libs:")).flat_map(|l| l.split_whitespace().map(String::from)).collect())
}

/// Program `p`'s resource script (`p.rc` beside its source), if it has one.
fn resource_script(src: &Path, p: &str) -> Option<PathBuf> {
    Some(src.join(format!("{p}.rc"))).filter(|r| r.is_file())
}

/// Whether program `p` says `// subsystem: windows`: a GUI program, linked
/// for the Windows subsystem (MinGW's `-mwindows`, MSVC's
/// `/SUBSYSTEM:WINDOWS`), as its developer would build it.
fn gui_subsystem(src: &Path, p: &str) -> Result<bool, String> {
    let path = source(src, p);
    let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    Ok(text.lines().any(|l| l.trim().strip_prefix("// subsystem:").is_some_and(|s| s.trim() == "windows")))
}

/// The real programs of `desktop/tests/apps` that program `p` drives, from
/// its `// app: name` lines: each is built with the same toolchain as `p`
/// and put beside it (`name-<toolchain>.exe`).
fn apps(src: &Path, p: &str) -> Result<Vec<String>, String> {
    let path = source(src, p);
    let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    Ok(text.lines().filter_map(|l| l.trim().strip_prefix("// app:")).flat_map(|l| l.split_whitespace().map(String::from)).collect())
}

/// The folder of the real GUI programs (desktop/tests/apps).
pub fn apps_dir() -> PathBuf {
    crate::root().join("desktop/tests/apps")
}

/// The folders of the ordinary programs the drivers start (`// app:`):
/// the GUI programs, then the Winsock programs of `net/tests/apps`.
fn app_dirs() -> [PathBuf; 2] {
    [apps_dir(), crate::root().join("net/tests/apps")]
}

fn compile(t: &Toolchain, progs: &[String], src: &Path, out: &Path) -> Result<(), String> {
    let obj = out.join("obj");
    fs::create_dir_all(&obj).map_err(|e| format!("creating {}: {e}", obj.display()))?;
    match &t.kind {
        Recipe::Msvc(vcvars, flag) => {
            // From the sources' folder: files a resource script names
            // (icons, bitmaps) are found there.
            let mut script = format!("@echo off\r\ncall \"{}\" >nul\r\ncd /d \"{}\"\r\n", vcvars.display(), src.display());
            for p in progs {
                let cpp = if is_cpp(src, p) { "/EHsc " } else { "" };
                // A resource script is compiled by rc into a .res that the
                // linker takes with the program.
                let mut extra = String::new();
                if let Some(rc) = resource_script(src, p) {
                    let res = obj.join(format!("{p}-{}.res", t.name));
                    script.push_str(&format!(
                        "rc /nologo /fo \"{}\" \"{}\" >\"{}\" || exit /b 1\r\n",
                        res.display(),
                        rc.display(),
                        obj.join(format!("{p}-{}.rc.log", t.name)).display()
                    ));
                    extra.push_str(&format!(" \"{}\"", res.display()));
                }
                for l in libs(src, p)? {
                    extra.push_str(&format!(" {l}.lib"));
                }
                let link = if gui_subsystem(src, p)? { " /link /SUBSYSTEM:WINDOWS" } else { "" };
                script.push_str(&format!(
                    "cl /nologo /O2 {flag} {cpp}\"{}\"{extra} /Fe:\"{}\" /Fo:\"{}\"{link} >\"{}\" || exit /b 1\r\n",
                    source(src, p).display(),
                    out.join(format!("{p}-{}.exe", t.name)).display(),
                    obj.join(format!("{p}-{}.obj", t.name)).display(),
                    obj.join(format!("{p}-{}.log", t.name)).display(),
                ));
            }
            let bat = obj.join(format!("build-{}.bat", t.name));
            fs::write(&bat, script).map_err(|e| format!("writing {}: {e}", bat.display()))?;
            let o = Command::new("cmd").arg("/c").arg(&bat).output().map_err(|e| format!("running cmd: {e}"))?;
            if !o.status.success() {
                return Err(format!("MSVC {flag} build failed (logs in {})", obj.display()));
            }
        }
        Recipe::Mingw(bin) => {
            let path = format!("{};{}", bin.display(), std::env::var("PATH").unwrap_or_default());
            for p in progs {
                let exe = out.join(format!("{p}-{}.exe", t.name));
                // C++: the C++ runtime (libstdc++, libgcc's unwinder) linked in.
                let (driver, extra): (&str, &[&str]) = if is_cpp(src, p) { ("g++.exe", &["-static"]) } else { ("gcc.exe", &[]) };
                let file = source(src, p);
                // A resource script becomes a COFF object (windres) linked
                // with the program.
                let mut objects = Vec::new();
                if let Some(rc) = resource_script(src, p) {
                    let res = obj.join(format!("{p}-{}.res.o", t.name));
                    let o = Command::new(bin.join("windres.exe"))
                        .args(["-O", "coff", "-o"])
                        .arg(&res)
                        .arg(&rc)
                        .arg("-I")
                        .arg(src)
                        .current_dir(src)
                        .env("PATH", &path)
                        .output()
                        .map_err(|e| format!("running windres: {e}"))?;
                    if !o.status.success() {
                        return Err(format!("{} resources of {} failed:\n{}", t.name, rc.display(), String::from_utf8_lossy(&o.stderr)));
                    }
                    objects.push(res);
                }
                let o = Command::new(bin.join(driver))
                    .arg("-O2")
                    .args(extra)
                    .arg("-o")
                    .arg(&exe)
                    .arg(&file)
                    .args(&objects)
                    .args(libs(src, p)?.iter().map(|l| format!("-l{l}")))
                    .args(if gui_subsystem(src, p)? { &["-mwindows"][..] } else { &[][..] })
                    .env("PATH", &path)
                    .output()
                    .map_err(|e| format!("running {driver}: {e}"))?;
                if !o.status.success() {
                    return Err(format!("{} build of {} failed:\n{}", t.name, file.display(), String::from_utf8_lossy(&o.stderr)));
                }
            }
        }
    }
    Ok(())
}

/// Builds the helpers in `src` (win/tests/c/helpers) into `out` with MSVC,
/// once for all builds of the programs, which load them at run time:
/// `x.def` becomes the import library `x.lib` (for a DLL that does not
/// exist, or lacks an export); `x.dll.c` becomes `x.dll` (and `x.lib`);
/// `x.exe.c` becomes `x.exe`; an `x.dll.rc` beside `x.dll.c` gives the
/// helper its resources. A source's `// link: ...` lines are added to
/// its link command (a `y.lib` there that is another helper's builds that
/// one first); `// ship-as: name` puts the result on the disk under
/// another name. Returns the files to put next to the programs; none
/// without MSVC (the programs then see no helpers, on Windows as in OpOS).
fn build_helpers(tools: &[Toolchain], src: &Path, out: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let Some(vcvars) = tools.iter().find_map(|t| match &t.kind {
        Recipe::Msvc(v, _) => Some(v.clone()),
        Recipe::Mingw(_) => None,
    }) else {
        return Ok(Vec::new());
    };
    if !src.is_dir() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    struct Helper {
        source: PathBuf,
        /// `x.dll` or `x.exe`.
        output: String,
        link: Vec<String>,
        ship_as: Option<String>,
    }
    let mut defs = Vec::new();
    let mut pending = Vec::new();
    let mut names: Vec<PathBuf> = fs::read_dir(src).map_err(|e| format!("reading {}: {e}", src.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    names.sort();
    for path in names {
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if file.ends_with(".def") {
            defs.push(path);
            continue;
        }
        let Some(output) = file.strip_suffix(".c").filter(|o| o.ends_with(".dll") || o.ends_with(".exe")).map(String::from) else { continue };
        let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        let mut link = Vec::new();
        let mut ship_as = None;
        for l in text.lines() {
            if let Some(opts) = l.strip_prefix("// link:") {
                link.extend(opts.split_whitespace().map(String::from));
            } else if let Some(n) = l.strip_prefix("// ship-as:") {
                ship_as = Some(n.trim().to_string());
            }
        }
        pending.push(Helper { source: path, output, link, ship_as });
    }
    // Order: a helper after every helper DLL whose import library it links.
    let mut order: Vec<Helper> = Vec::new();
    while !pending.is_empty() {
        let ready = pending.iter().position(|h| {
            h.link.iter().filter_map(|l| l.strip_suffix(".lib")).all(|lib| {
                let dll = format!("{lib}.dll");
                !pending.iter().any(|p| p.output == dll) || h.output == dll
            })
        });
        let Some(i) = ready else { return Err("helpers link each other's import libraries in a cycle".into()) };
        order.push(pending.remove(i));
    }
    let mut script = format!("@echo off\r\ncall \"{}\" >nul\r\ncd /d \"{}\"\r\n", vcvars.display(), out.display());
    for d in &defs {
        let stem = d.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        script.push_str(&format!("lib /nologo /machine:x64 /def:\"{}\" /out:\"{stem}.lib\" >\"{stem}.def.log\" || exit /b 1\r\n", d.display()));
    }
    for h in &order {
        let dll = if h.output.ends_with(".dll") { "/LD " } else { "" };
        // `x.dll.rc` beside `x.dll.c`: its resources go into the helper.
        let rc = h.source.with_extension("rc");
        let mut res = String::new();
        if rc.is_file() {
            script.push_str(&format!("rc /nologo /fo \"{}.res\" \"{}\" >\"{}.rc.log\" || exit /b 1\r\n", h.output, rc.display(), h.output));
            res = format!(" \"{}.res\"", h.output);
        }
        script.push_str(&format!(
            "cl /nologo /O2 /GS- /MT {dll}\"{}\"{res} /Fe:\"{}\" /link /LIBPATH:\"{}\" {} >\"{}.log\" || exit /b 1\r\n",
            h.source.display(),
            h.output,
            out.display(),
            h.link.join(" "),
            h.output
        ));
    }
    let bat = out.join("build-helpers.bat");
    fs::write(&bat, script).map_err(|e| format!("writing {}: {e}", bat.display()))?;
    let o = Command::new("cmd").arg("/c").arg(&bat).output().map_err(|e| format!("running cmd: {e}"))?;
    if !o.status.success() {
        return Err(format!("building the C test helpers failed (logs in {})", out.display()));
    }
    let mut files = Vec::new();
    for h in &order {
        let name = h.ship_as.clone().unwrap_or_else(|| h.output.clone());
        files.push((name, crate::read(&out.join(&h.output))?));
    }
    Ok(files)
}

/// The host's msvcp140.dll (the C++ standard library of `/MD` programs).
fn host_msvcp140() -> Option<Vec<u8>> {
    let root = std::env::var_os("SystemRoot")?;
    fs::read(Path::new(&root).join(r"System32\msvcp140.dll")).ok()
}

/// The start of a line a program writes to its standard error on Windows
/// when its run there cannot be compared, followed by the reason.
const NOT_COMPARED: &str = "OPOS-CTEST-NOT-COMPARED: ";

/// What one run produced for one program.
#[derive(PartialEq)]
struct Outcome {
    exit: String,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Reads a run's results: `results.txt` and the output files, through
/// `read(name)`.
fn outcomes(stems: &[String], read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Result<BTreeMap<String, Outcome>, String> {
    let results = read("results.txt").ok_or("results.txt is missing")?;
    let results = String::from_utf8_lossy(&results).into_owned();
    let mut out = BTreeMap::new();
    for stem in stems {
        let exit = results
            .lines()
            .find_map(|l| l.strip_prefix(stem.as_str()).and_then(|r| r.strip_prefix(' ')))
            .ok_or(format!("{stem} is not in results.txt"))?
            .to_string();
        let stdout = read(&format!("{stem}.out")).unwrap_or_default();
        let stderr = read(&format!("{stem}.err")).unwrap_or_default();
        out.insert(stem.clone(), Outcome { exit, stdout, stderr });
    }
    Ok(out)
}

/// Builds the program `name` (`name.c` in `src`) into `out` with the first
/// toolchain present (MSVC `/MT` before MinGW): the executable's file name
/// and contents, or None without a toolchain. For the desktop test's
/// programs.
pub fn build_program(src: &Path, name: &str, out: &Path) -> Result<Option<(String, Vec<u8>)>, String> {
    build_program_with(src, name, out, "")
}

/// [`build_program`] with toolchain `prefer` (`mt`, `md`, `mingw-msvcrt`,
/// `mingw-ucrt`) when it is present, else the first.
pub fn build_program_with(src: &Path, name: &str, out: &Path, prefer: &str) -> Result<Option<(String, Vec<u8>)>, String> {
    let tools = toolchains();
    let Some(t) = tools.iter().find(|t| t.name == prefer).or(tools.first()) else { return Ok(None) };
    compile(t, &[name.to_string()], src, out)?;
    let file = format!("{name}-{}.exe", t.name);
    let data = crate::read(&out.join(&file))?;
    Ok(Some((file, data)))
}

/// Builds a GPT disk image with one OpFS partition holding `files` in
/// `\ctests` (a name with backslashes goes in folders made for it).
pub fn make_disk(path: &Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let data: u64 = files.iter().map(|(_, d)| d.len() as u64).sum();
    let size = ((data * 2 + (64 << 20)) >> 20 << 20).max(128 << 20);
    let f = fs::File::create(path).map_err(|e| format!("creating {}: {e}", path.display()))?;
    f.set_len(size).map_err(|e| format!("sizing {}: {e}", path.display()))?;
    drop(f);
    let mut disk = FileDisk::open(path).map_err(|e| format!("opening {}: {e}", path.display()))?;
    let mut seed = 0xC7E5_7000;
    let parts = [gpt::NewPartition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::random(&mut seed), sectors: 0, name: "ctests" }];
    let laid = gpt::write(&mut disk, gpt::Guid::random(&mut seed), &parts).map_err(|e| format!("GPT: {e:?}"))?;
    let part = Part { disk, start: laid[0].first_lba, len: laid[0].sectors() };
    let opts = FormatOptions { label: "OPOS-CTEST", uuid: [0x42; 16], journal_blocks: 0, inodes: 0 };
    let e = |e| format!("OpFS: {e:?}");
    let mut fs = Opfs::format(part, &opts, clock).map_err(e)?;
    let root = fs.resolve("/").map_err(e)?;
    let dir = fs.create(root, "ctests", Kind::Dir).map_err(e)?;
    for (name, data) in files {
        let mut parts: Vec<&str> = name.split('\\').collect();
        let file = parts.pop().unwrap_or_default();
        let mut at = dir;
        for p in parts {
            at = match fs.lookup(at, p).map_err(e)? {
                Some((ino, Kind::Dir)) => ino,
                _ => fs.create(at, p, Kind::Dir).map_err(e)?,
            };
        }
        let ino = fs.create(at, file, Kind::File).map_err(e)?;
        fs.write(ino, 0, data).map_err(e)?;
    }
    fs.commit().map_err(e)?;
    fs.unmount().map_err(e)?;
    Ok(())
}

fn clock() -> u64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    opos_storage::time::UNIX_EPOCH + secs * 10_000_000
}

/// Mounts (a copy of) the image's OpFS volume, checks it with fsck, and
/// gives `f` the volume and `\ctests`.
fn with_disk<T>(image: &Path, f: impl FnOnce(&mut Opfs<Part<FileDisk>>, Ino) -> Result<T, String>) -> Result<T, String> {
    with_disk_at(image, "/ctests", f)
}

/// The same with folder `at` (from the root, `/` between names).
fn with_disk_at<T>(image: &Path, at: &str, f: impl FnOnce(&mut Opfs<Part<FileDisk>>, Ino) -> Result<T, String>) -> Result<T, String> {
    let copy = image.with_extension("read.img");
    fs::copy(image, &copy).map_err(|e| format!("copying {}: {e}", image.display()))?;
    let result = (|| {
        let mut disk = FileDisk::open(&copy).map_err(|e| format!("opening {}: {e}", copy.display()))?;
        let table = gpt::read(&mut disk).map_err(|e| format!("GPT: {e:?}"))?.ok_or("no GPT on the image")?;
        let p = table.partitions.iter().find(|p| p.type_guid == gpt::OPFS).ok_or("no OpFS partition")?;
        let part = Part { disk, start: p.first_lba, len: p.sectors() };
        let e = |e| format!("OpFS: {e:?}");
        let mut v = Opfs::mount(part, clock).map_err(e)?;
        let errors = v.fsck().map_err(e)?;
        if !errors.is_empty() {
            return Err(format!("fsck of the test disk found: {}", errors.join("; ")));
        }
        let dir = v.resolve(at).map_err(e)?;
        f(&mut v, dir)
    })();
    let _ = fs::remove_file(&copy);
    result
}

/// Reads `\ctests\<name>` from (a copy of) the image.
fn read_disk(image: &Path, names: &[String]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    with_disk(image, |f, dir| {
        let e = |e| format!("OpFS: {e:?}");
        let mut out = BTreeMap::new();
        for name in names {
            if let Some((ino, Kind::File)) = f.lookup(dir, name).map_err(e)? {
                let size = f.stat(ino).map_err(e)?.size;
                let mut buf = vec![0u8; size as usize];
                f.read(ino, 0, &mut buf).map_err(e)?;
                out.insert(name.clone(), buf);
            }
        }
        Ok(out)
    })
}

/// The files in `\ctests` on (a copy of) the image that are not in
/// `known`: what the programs wrote there (frames saved by the GDI
/// program, for one), kept when a comparison fails.
fn left_files(image: &Path, known: &[String]) -> Result<Vec<(String, Vec<u8>)>, String> {
    with_disk(image, |f, dir| {
        let e = |e| format!("OpFS: {e:?}");
        let mut out = Vec::new();
        let mut cookie = 0;
        while let Some((entry, next)) = f.readdir(dir, cookie).map_err(e)? {
            cookie = next;
            if entry.kind != Kind::File || known.iter().any(|k| k.eq_ignore_ascii_case(&entry.name)) {
                continue;
            }
            let size = f.stat(entry.ino).map_err(e)?.size;
            let mut buf = vec![0u8; size as usize];
            f.read(entry.ino, 0, &mut buf).map_err(e)?;
            out.push((entry.name, buf));
        }
        Ok(out)
    })
}

/// Everything in `\ctests\<folder>` on (a copy of) the image, folders
/// within it too: paths below it (backslashes between names), with a
/// file's contents or None for a folder.
pub fn read_tree(image: &Path, folder: &str) -> Result<BTreeMap<String, Option<Vec<u8>>>, String> {
    with_disk(image, |f, dir| {
        let e = |e| format!("OpFS: {e:?}");
        let start = match f.lookup(dir, folder).map_err(e)? {
            Some((ino, Kind::Dir)) => ino,
            _ => return Err(format!("no folder \\ctests\\{folder} on the test disk")),
        };
        let mut out = BTreeMap::new();
        let mut todo = vec![(String::new(), start)];
        while let Some((prefix, at)) = todo.pop() {
            let mut cookie = 0;
            while let Some((entry, next)) = f.readdir(at, cookie).map_err(e)? {
                cookie = next;
                if entry.name == "." || entry.name == ".." {
                    continue;
                }
                let path = if prefix.is_empty() { entry.name.clone() } else { format!("{prefix}\\{}", entry.name) };
                if entry.kind == Kind::Dir {
                    todo.push((path.clone(), entry.ino));
                    out.insert(path, None);
                } else {
                    let size = f.stat(entry.ino).map_err(e)?.size;
                    let mut buf = vec![0u8; size as usize];
                    f.read(entry.ino, 0, &mut buf).map_err(e)?;
                    out.insert(path, Some(buf));
                }
            }
        }
        Ok(out)
    })
}

/// Everything under folder `folder` at the root of the image's volume
/// (as [`read_tree`]); an error if the folder is missing.
pub fn read_root_tree(image: &Path, folder: &str) -> Result<BTreeMap<String, Option<Vec<u8>>>, String> {
    with_disk_at(image, "/", |f, root| {
        let e = |e| format!("OpFS: {e:?}");
        let start = match f.lookup(root, folder).map_err(e)? {
            Some((ino, Kind::Dir)) => ino,
            _ => return Err(format!("no folder \\{folder} on the test disk")),
        };
        let mut out = BTreeMap::new();
        let mut todo = vec![(String::new(), start)];
        while let Some((prefix, at)) = todo.pop() {
            let mut cookie = 0;
            while let Some((entry, next)) = f.readdir(at, cookie).map_err(e)? {
                cookie = next;
                if entry.name == "." || entry.name == ".." {
                    continue;
                }
                let path = if prefix.is_empty() { entry.name.clone() } else { format!("{prefix}\\{}", entry.name) };
                if entry.kind == Kind::Dir {
                    todo.push((path.clone(), entry.ino));
                    out.insert(path, None);
                } else {
                    out.insert(path, Some(Vec::new()));
                }
            }
        }
        Ok(out)
    })
}

/// A program's `OPOS-METRIC ` lines (without the prefix) and the rest of
/// its standard output.
fn take_metrics(out: &[u8]) -> (Vec<String>, Vec<u8>) {
    let mut metrics = Vec::new();
    let mut rest = Vec::new();
    for line in out.split_inclusive(|&b| b == b'\n') {
        match line.strip_prefix(b"OPOS-METRIC ") {
            Some(m) => metrics.push(String::from_utf8_lossy(m).trim_end().to_string()),
            None => rest.extend_from_slice(line),
        }
    }
    (metrics, rest)
}

/// The first line where two outputs differ, for the report.
fn first_difference(a: &[u8], b: &[u8]) -> String {
    let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
    let (mut la, mut lb) = (a.split('\n'), b.split('\n'));
    for n in 1.. {
        match (la.next(), lb.next()) {
            (None, None) => return "identical lines (line endings differ?)".into(),
            (x, y) if x != y => return format!("line {n}: Windows {:?}, OpOS {:?}", x.unwrap_or("(end)"), y.unwrap_or("(end)")),
            _ => {}
        }
    }
    unreachable!()
}

/// Runs the whole comparison; returns the report lines.
pub fn run(q: &qemu::Qemu, iso: &Path, dir: &Path, runner: &Path, memory_mb: u32, cpus: u32) -> Result<String, String> {
    let root = crate::root();
    let src = root.join("win/tests/c");
    let tools = toolchains();
    if tools.is_empty() {
        return Ok("Windows C programs: skipped (no MSVC or MinGW toolchain found)\n".into());
    }
    let mut progs = programs(&src)?;
    // OPOS_CTEST_ONLY=a,b runs just those programs (for working on one).
    if let Some(only) = std::env::var_os("OPOS_CTEST_ONLY") {
        let only: Vec<String> = only.to_string_lossy().split(',').map(|s| s.trim().to_string()).collect();
        progs.retain(|p| only.contains(p));
        if progs.is_empty() {
            return Err("OPOS_CTEST_ONLY names no test program".into());
        }
    }
    let args = arguments(&src)?;
    let limits = limits(&src, &progs)?;
    let builds = |p: &str, t: &Toolchain| match limits.get(p) {
        Some(names) => names.iter().any(|n| n == t.name),
        // `md3` is for the programs that ask for it.
        None => t.name != "md3",
    };
    let work = dir.join("ctests");
    let _ = fs::remove_dir_all(&work);
    let host = work.join("host");
    fs::create_dir_all(&host).map_err(|e| format!("creating {}: {e}", host.display()))?;

    // Build. Each program is run once per toolchain it is built with, as
    // `<program>-<toolchain>`.
    // The real GUI programs the drivers among them start (`// app:`), each
    // built with the driver's toolchain.
    let app_srcs = app_dirs();
    let mut app_files: Vec<String> = Vec::new();
    for t in &tools {
        let mine: Vec<String> = progs.iter().filter(|p| builds(p, t)).cloned().collect();
        compile(t, &mine, &src, &work)?;
        let mut wanted: Vec<String> = Vec::new();
        for p in &mine {
            wanted.extend(apps(&src, p)?);
        }
        wanted.sort();
        wanted.dedup();
        if let Some(a) = wanted.iter().find(|a| !app_srcs.iter().any(|d| d.join(format!("{a}.c")).is_file())) {
            return Err(format!("no program {a}.c among the apps for `// app: {a}`"));
        }
        for dir in &app_srcs {
            let here: Vec<String> = wanted.iter().filter(|a| dir.join(format!("{a}.c")).is_file()).cloned().collect();
            if !here.is_empty() {
                compile(t, &here, dir, &work)?;
            }
        }
        app_files.extend(wanted.iter().map(|a| format!("{a}-{}.exe", t.name)));
    }
    let mut stems = Vec::new();
    let mut list = String::from("# Generated by cargo xtask test.
");
    for p in &progs {
        for t in tools.iter().filter(|t| builds(p, t)) {
            let stem = format!("{p}-{}", t.name);
            match args.get(p) {
                Some(a) => list.push_str(&format!("{stem}.exe {a}
")),
                None => list.push_str(&format!("{stem}.exe
")),
            }
            stems.push(stem);
        }
    }
    let mut files: Vec<(String, Vec<u8>)> = vec![("tests.txt".into(), list.into_bytes()), ("runtests.exe".into(), crate::read(runner)?)];
    // The host's services, for both runs.
    let echo = netsvc::UdpEcho::start()?;
    let tcp = netsvc::TcpService::start()?;
    let site = netsvc::HttpSite::start()?;
    files.push(("netsvc.txt".into(), format!("127.0.0.1 {} {} {} localhost\n", tcp.port, echo.port, site.port).into_bytes()));
    for s in &stems {
        files.push((format!("{s}.exe"), crate::read(&work.join(format!("{s}.exe")))?));
    }
    for a in &app_files {
        files.push((a.clone(), crate::read(&work.join(a))?));
    }
    let helpers = build_helpers(&tools, &src.join("helpers"), &work.join("helpers"))?;
    if !helpers.is_empty() {
        println!("    built {} helpers ({})", helpers.len(), helpers.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "));
    }
    files.extend(helpers);
    // OpOS's fonts, which the text tests load privately on both sides.
    for f in ["OpSans-Regular.ttf", "OpSans-Bold.ttf", "OpMono-Regular.ttf"] {
        files.push((f.into(), crate::read(&crate::root().join("desktop").join("fonts").join(f))?));
    }
    // Standard input for the runner to give each build: `<program>.in` (a
    // file) or `<program>.pipe` (written into a pipe).
    for p in &progs {
        for ext in ["in", "pipe"] {
            let path = src.join(format!("{p}.{ext}"));
            if path.is_file() {
                let data = crate::read(&path)?;
                for t in tools.iter().filter(|t| builds(p, t)) {
                    files.push((format!("{p}-{}.{ext}", t.name), data.clone()));
                }
            }
        }
    }
    println!(
        "    built {} programs with {} toolchains ({}): {} builds",
        progs.len(),
        tools.len(),
        tools.iter().map(|t| t.name).collect::<Vec<_>>().join(", "),
        stems.len()
    );

    // Windows.
    for (name, data) in &files {
        crate::write(&host.join(name), data)?;
    }
    let status = Command::new(host.join("runtests.exe")).current_dir(&host).output().map_err(|e| format!("running the runner on the host: {e}"))?;
    if !status.status.success() {
        return Err(format!("the runner failed on the host: {}", String::from_utf8_lossy(&status.stdout)));
    }
    let expected = outcomes(&stems, &mut |n| fs::read(host.join(n)).ok())?;

    // OpOS. The `/MD` programs that use the C++ standard library need
    // msvcp140.dll, which programs ship themselves (it is not an OS DLL): the
    // host's copy goes on the test disk, next to the programs, and nowhere
    // else (not in the OS image; Windows runs the programs with its own).
    let mut disk_files = files.clone();
    for (name, data) in disk_files.iter_mut() {
        if name == "netsvc.txt" {
            *data = format!("10.0.2.2 {} {} {} http.peer.test\n", tcp.port, echo.port, site.port).into_bytes();
        }
    }
    if tools.iter().any(|t| t.name.starts_with("md")) {
        if let Some(dll) = host_msvcp140() {
            disk_files.push(("msvcp140.dll".into(), dll));
        }
    }
    let image = dir.join("ctest-nvme.img");
    make_disk(&image, &disk_files)?;
    let mut cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks: vec![qemu::Disk { path: image.clone(), bus: qemu::Bus::Nvme }],
        memory_mb,
        cpus,
        headless: true,
        cmdline: None,
        debug_exit: false,
        monitor_port: None,
        qmp_port: None,
        vars: dir.join("ctest-vars.fd"),
    })?;
    cmd.args(netpeer::slirp_args(netpeer::Model::VirtioNet));
    // The frame-level peer on a second link, an e1000e: it leases an
    // address and is the DNS server that names the host's web site.
    let peer = netpeer::Peer::listen_for(0, netpeer::Model::E1000e)?;
    cmd.args(peer.qemu_args());
    let peer = peer.serve_names();
    let mut s = qemu::Session::start(cmd, None, false)?;
    let secs = Duration::from_secs;
    let log = dir.join("ctest-serial.log");
    let fail = |what: String, s: qemu::Session| -> String {
        let (lines, _) = s.finish();
        let _ = crate::write(&log, lines.join("\n").as_bytes());
        format!("{what} (log: {})", log.display())
    };
    if s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).is_none() {
        return Err(fail("the shell did not start".into(), s));
    }
    let Some(letter) = s.lines.iter().find(|l| l.contains("\"OPOS-CTEST\"")).and_then(|l| l.split_whitespace().next().map(String::from)) else {
        return Err(fail("the test disk was not mounted".into(), s));
    };
    let t0 = std::time::Instant::now();
    s.send_serial(&format!("run {letter}\\ctests\\runtests.exe\n"))?;
    match s.wait_for(|l| l.contains("OPOS-RUN runtests.exe") || l.contains("cannot start") || l.contains("KERNEL PANIC"), secs(1200)) {
        Some(l) if l.contains("KERNEL PANIC") => {
            // The message and backtrace follow.
            s.wait_for(|_| false, secs(3));
            return Err(fail("OpOS panicked".into(), s));
        }
        Some(l) if l.contains("exit=0x00000000") => {}
        Some(l) => return Err(fail(format!("the runner failed in OpOS: {}", l.trim()), s)),
        None => return Err(fail("the runner did not finish in OpOS".into(), s)),
    }
    let run_ms = t0.elapsed().as_millis();
    s.send_serial("reboot\n")?;
    s.wait_exit(secs(30));
    let (lines, _) = s.finish();
    crate::write(&log, lines.join("\n").as_bytes())?;
    let mut names: Vec<String> = vec!["results.txt".into()];
    for st in &stems {
        names.push(format!("{st}.out"));
        names.push(format!("{st}.err"));
    }
    let mut back = read_disk(&image, &names)?;
    let got = outcomes(&stems, &mut |n| back.remove(n))?;

    // Compare. A program whose run on Windows says it cannot be compared
    // (an `OPOS-CTEST-NOT-COMPARED: why` line on its standard error: the
    // window tests when Windows keeps the foreground for the person using
    // the desktop) is listed as such.
    let diff = work.join("diff");
    let mut bad = Vec::new();
    let mut not_compared = Vec::new();
    let mut metrics = Vec::new();
    for st in &stems {
        let (want, have) = (&expected[st], &got[st]);
        let (want_metrics, want_stdout) = take_metrics(&want.stdout);
        let (have_metrics, have_stdout) = take_metrics(&have.stdout);
        for m in &want_metrics {
            metrics.push(format!("{st} Windows: {m}"));
        }
        for m in &have_metrics {
            metrics.push(format!("{st} OpOS: {m}"));
        }
        if let Some(why) = String::from_utf8_lossy(&want.stderr).lines().find_map(|l| l.strip_prefix(NOT_COMPARED)) {
            not_compared.push(format!("{st}: {}", why.trim()));
            // OpOS's outputs are kept, to be looked at.
            let dir = work.join("not-compared");
            let _ = fs::create_dir_all(&dir);
            let _ = fs::write(dir.join(format!("{st}.opos.out")), &have.stdout);
            let _ = fs::write(dir.join(format!("{st}.opos.err")), &have.stderr);
            continue;
        }
        let mut why = Vec::new();
        if want.exit != have.exit {
            why.push(format!("exit: Windows {}, OpOS {}", want.exit, have.exit));
        }
        if want_stdout != have_stdout {
            why.push(format!("stdout differs at {}", first_difference(&want_stdout, &have_stdout)));
        }
        if want.stderr != have.stderr {
            why.push(format!("stderr differs at {}", first_difference(&want.stderr, &have.stderr)));
        }
        if !why.is_empty() {
            let _ = fs::create_dir_all(&diff);
            let _ = fs::write(diff.join(format!("{st}.windows.out")), &want.stdout);
            let _ = fs::write(diff.join(format!("{st}.opos.out")), &have.stdout);
            let _ = fs::write(diff.join(format!("{st}.windows.err")), &want.stderr);
            let _ = fs::write(diff.join(format!("{st}.opos.err")), &have.stderr);
            bad.push(format!("{st}: {}", why.join("; ")));
        }
    }
    if !bad.is_empty() {
        // What the programs left on the disk, to be looked at beside
        // what they left on Windows (in `host`).
        let mut known: Vec<String> = disk_files.iter().map(|(n, _)| n.clone()).collect();
        known.extend(names.iter().cloned());
        if let Ok(left) = left_files(&image, &known) {
            let dir = diff.join("opos-files");
            let _ = fs::create_dir_all(&dir);
            for (n, data) in left {
                let _ = fs::write(dir.join(n), data);
            }
        }
        return Err(format!(
            "{} of {} Windows C programs differ from Windows (outputs in {}):\n  {}",
            bad.len(),
            stems.len(),
            diff.display(),
            bad.join("\n  ")
        ));
    }
    let mut summary = format!(
        "Windows C programs: {} builds ({} programs, {} toolchains) match Windows byte for byte (stdout, stderr, exit code); OpOS ran them in {run_ms} ms",
        stems.len() - not_compared.len(),
        progs.len(),
        tools.len()
    );
    if !not_compared.is_empty() {
        summary.push_str(&format!("; NOT COMPARED ({}): {}", not_compared.len(), not_compared.join("; ")));
    }
    summary.push_str(&format!(
        "; host services: {} datagrams echoed, {} TCP connections served, {} web requests answered",
        echo.echoed.load(std::sync::atomic::Ordering::Relaxed),
        tcp.served.load(std::sync::atomic::Ordering::Relaxed),
        site.served.load(std::sync::atomic::Ordering::Relaxed)
    ));
    if peer.is_finished() {
        if let Ok(p) = peer.join() {
            summary.push_str(&format!("; {p}"));
        }
    }
    for m in &metrics {
        summary.push_str(&format!("\n    OPOS-METRIC {m}"));
    }
    println!("    {summary}");
    Ok(summary + "\n")
}
