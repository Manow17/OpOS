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
//! with every toolchain, `// libs-msvc: xinput` and `// libs-mingw:
//! xinput1_4` only with Microsoft's or MinGW's linker, where their names
//! differ; `// subsystem: windows` makes it a GUI program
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
//! The programs start when both links have their leases, as Windows runs
//! them on a host that is long on its network: what `dnsgai` prints
//! depends on the computer having an address.
//! The Winsock programs the drivers start (`// app:`) are in
//! `net/tests/apps`. A program's standard output
//! lines that start with `OPOS-METRIC ` are measurements: they are taken
//! out before the comparison and reported for both sides.
//!
//! Programs run on Windows make no sound ([`crate::sound::silent`]): one
//! whose source would is refused, unless it has a line `// opos only: why`.
//! It then runs in OpOS alone, where it must end with exit code 0.
//!
//! Both runs use the same runner (`runtests.exe`, win/runner), which starts
//! each program with `CreateProcessW` and its output redirected to files.
//! For OpOS the programs, the runner and its list go on an OpFS disk image;
//! OpOS boots with it, the shell starts the runner, and the image is read
//! back here with the same file-system code the kernel uses.
//!
//! To take minutes instead of half an hour, the programs are compiled side
//! by side, dealt out to four machines running OpOS at once, and run on
//! Windows only when Windows's outcome is not known from an earlier run
//! ([`crate::winresults`]). On Windows the programs that use the desktop
//! or the console run one after another; the others run beside them in
//! three lanes. A program's builds always run on one machine and in one
//! lane. `cargo xtask test --one-by-one` (or `OPOS_CTEST_MACHINES=1`) runs
//! everything one after another on one machine.

use crate::image_check::FileDisk;
use crate::sound::silent;
use crate::winresults::{Keys, Store};
use crate::{netpeer, netsvc, par, qemu};
use opos_storage::opfs::{FormatOptions, Ino, Kind, Opfs};
use opos_storage::{Part, gpt};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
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
    let vcvars = vcvars();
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
/// line (without `.lib`) and on the one for `linker` alone (`msvc` or
/// `mingw`: `// libs-msvc: xinput`).
fn libs(src: &Path, p: &str, linker: &str) -> Result<Vec<String>, String> {
    let path = source(src, p);
    let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    Ok(libs_in(&text, linker))
}

fn libs_in(text: &str, linker: &str) -> Vec<String> {
    let own = format!("// libs-{linker}:");
    let lines = text.lines().map(str::trim).filter_map(|l| l.strip_prefix("// libs:").or_else(|| l.strip_prefix(&own)));
    lines.flat_map(|l| l.split_whitespace().map(String::from)).collect()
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
/// the GUI programs, then the Winsock programs of `net/tests/apps` and the
/// programs that play of `audio/tests/apps`.
fn app_dirs() -> [PathBuf; 3] {
    [apps_dir(), crate::root().join("net/tests/apps"), crate::root().join(AUDIO_APPS)]
}

const AUDIO_APPS: &str = "audio/tests/apps";

/// The programs among `progs` that run in OpOS only, and why
/// ([`silent::opos_only`]). An error if one that runs on Windows, or a
/// program of `audio/tests/apps` it starts, would be heard there.
fn opos_only(src: &Path, progs: &[String]) -> Result<BTreeMap<String, String>, String> {
    let read = |path: PathBuf| fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("reading {}: {e}", path.display()));
    let audio = crate::root().join(AUDIO_APPS);
    let mut out = BTreeMap::new();
    for p in progs {
        let text = read(source(src, p))?;
        if let Some(why) = silent::opos_only(&text) {
            out.insert(p.clone(), why.to_string());
            continue;
        }
        silent::check(p, &text)?;
        for a in apps(src, p)?.iter().filter(|a| source(&audio, a).is_file()) {
            let text = read(source(&audio, a))?;
            silent::check(a, &text)?;
            if silent::opos_only(&text).is_some() {
                return Err(format!("{p} starts {a}, which runs in OpOS only: {p} must say `// opos only: why` too"));
            }
        }
    }
    Ok(out)
}

/// The MSVC tools, found through the environment `vcvars64.bat` sets up.
struct Msvc {
    env: Vec<(String, String)>,
    cl: PathBuf,
    rc: PathBuf,
}

impl Msvc {
    fn find(&self, name: &str) -> Result<PathBuf, String> {
        let path = self.env.iter().find(|(k, _)| k.eq_ignore_ascii_case("PATH")).map_or("", |(_, v)| v);
        std::env::split_paths(path).map(|d| d.join(name)).find(|p| p.is_file()).ok_or(format!("vcvars64.bat sets up no {name}"))
    }
}

fn vcvars() -> PathBuf {
    std::env::var_os("OPOS_VCVARS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(VCVARS))
}

/// A program of Microsoft's compiler or SDK (`cl.exe`, `fxc.exe`) with the
/// environment `vcvars64.bat` sets up; None on a host without them.
pub fn msvc_command(name: &str) -> Result<Option<Command>, String> {
    let vcvars = vcvars();
    if !vcvars.is_file() {
        return Ok(None);
    }
    let tools = msvc(&vcvars)?;
    let mut c = Command::new(tools.find(name)?);
    c.env_clear().envs(tools.env.iter().map(|(k, v)| (k, v)));
    Ok(Some(c))
}

/// What tells one version of the compiler and SDK from another.
pub fn msvc_version() -> Result<String, String> {
    version(&Toolchain { name: "mt", kind: Recipe::Msvc(vcvars(), "/MT") })
}

/// Runs `vcvars64.bat` once and keeps the environment it sets: it takes
/// longer than compiling a program.
fn msvc(vcvars: &Path) -> Result<&'static Msvc, String> {
    static FOUND: OnceLock<Result<Msvc, String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            // A batch file: `cmd /c` and quotes around a path do not mix.
            let bat = std::env::temp_dir().join(format!("opos-vcvars-{}.bat", std::process::id()));
            fs::write(&bat, format!("@echo off\r\ncall \"{}\" >nul\r\nset\r\n", vcvars.display())).map_err(|e| format!("writing {}: {e}", bat.display()))?;
            let o = Command::new("cmd").arg("/c").arg(&bat).output().map_err(|e| format!("running cmd: {e}"));
            let _ = fs::remove_file(&bat);
            let env: Vec<(String, String)> =
                String::from_utf8_lossy(&o?.stdout).lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| !k.is_empty()).map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let mut found = Msvc { env, cl: PathBuf::new(), rc: PathBuf::new() };
            (found.cl, found.rc) = (found.find("cl.exe")?, found.find("rc.exe")?);
            Ok(found)
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// What tells one version of toolchain `t` from another.
fn version(t: &Toolchain) -> Result<String, String> {
    Ok(match &t.kind {
        Recipe::Msvc(vcvars, flag) => {
            let vars = &msvc(vcvars)?.env;
            let var = |name: &str| vars.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("?", |(_, v)| v.as_str());
            format!("{} msvc {} sdk {} {flag}", t.name, var("VCToolsVersion"), var("WindowsSDKVersion"))
        }
        Recipe::Mingw(bin) => {
            let gcc = bin.join("gcc.exe");
            let o = Command::new(&gcc).arg("--version").output().map_err(|e| format!("running {}: {e}", gcc.display()))?;
            format!("{} {}", t.name, String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("?"))
        }
    })
}

/// Builds `progs` (from `src`) into `out` with toolchain `t`.
fn compile(t: &Toolchain, progs: &[String], src: &Path, out: &Path) -> Result<(), String> {
    compile_all(&progs.iter().map(|p| (t, p.as_str(), src)).collect::<Vec<_>>(), out)
}

/// Builds every (toolchain, program, its folder) into `out`, side by side.
fn compile_all(jobs: &[(&Toolchain, &str, &Path)], out: &Path) -> Result<(), String> {
    let obj = out.join("obj");
    fs::create_dir_all(&obj).map_err(|e| format!("creating {}: {e}", obj.display()))?;
    par::map(jobs, par::workers(), |(t, p, src)| compile_one(t, p, src, out, &obj)).into_iter().collect()
}

/// Runs one tool of a build; its output is the error when it fails.
fn tool(cmd: &mut Command, what: &str) -> Result<(), String> {
    let o = cmd.output().map_err(|e| format!("{what}: {e}"))?;
    if o.status.success() {
        return Ok(());
    }
    Err(format!("{what} failed ({}):\n{}{}", o.status, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// Builds program `p` as `<p>-<toolchain>.exe`.
fn compile_one(t: &Toolchain, p: &str, src: &Path, out: &Path, obj: &Path) -> Result<(), String> {
    let exe = out.join(format!("{p}-{}.exe", t.name));
    let file = source(src, p);
    let libs = libs(src, p, if matches!(t.kind, Recipe::Msvc(..)) { "msvc" } else { "mingw" })?;
    let gui = gui_subsystem(src, p)?;
    let what = |step: &str| format!("{} {step} of {}", t.name, file.display());
    // Run from the sources' folder: files a resource script names (icons,
    // bitmaps) are found there.
    match &t.kind {
        Recipe::Msvc(vcvars, flag) => {
            let vc = msvc(vcvars)?;
            let run = |exe: &Path| {
                let mut c = Command::new(exe);
                c.env_clear().envs(vc.env.iter().map(|(k, v)| (k, v))).current_dir(src);
                c
            };
            let mut cl = run(&vc.cl);
            cl.args(["/nologo", "/O2"]).args(flag.split(' '));
            if is_cpp(src, p) {
                cl.arg("/EHsc");
            }
            cl.arg(&file);
            // A resource script is compiled by rc into a .res that the
            // linker takes with the program.
            if let Some(rc) = resource_script(src, p) {
                let res = obj.join(format!("{p}-{}.res", t.name));
                tool(run(&vc.rc).args(["/nologo", "/fo"]).arg(&res).arg(&rc), &what("resources"))?;
                cl.arg(&res);
            }
            cl.args(libs.iter().map(|l| format!("{l}.lib")));
            cl.arg(format!("/Fe:{}", exe.display())).arg(format!("/Fo:{}", obj.join(format!("{p}-{}.obj", t.name)).display()));
            if gui {
                cl.args(["/link", "/SUBSYSTEM:WINDOWS"]);
            }
            tool(&mut cl, &what("build"))
        }
        Recipe::Mingw(bin) => {
            let path = format!("{};{}", bin.display(), std::env::var("PATH").unwrap_or_default());
            // C++: the C++ runtime (libstdc++, libgcc's unwinder) linked in.
            let (driver, extra): (&str, &[&str]) = if is_cpp(src, p) { ("g++.exe", &["-static"]) } else { ("gcc.exe", &[]) };
            let mut gcc = Command::new(bin.join(driver));
            gcc.arg("-O2").args(extra).arg("-o").arg(&exe).arg(&file).env("PATH", &path);
            // A resource script becomes a COFF object (windres) linked with
            // the program.
            if let Some(rc) = resource_script(src, p) {
                let res = obj.join(format!("{p}-{}.res.o", t.name));
                let mut windres = Command::new(bin.join("windres.exe"));
                windres.args(["-O", "coff", "-o"]).arg(&res).arg(&rc).arg("-I").arg(src).current_dir(src).env("PATH", &path);
                tool(&mut windres, &what("resources"))?;
                gcc.arg(&res);
            }
            gcc.args(libs.iter().map(|l| format!("-l{l}")));
            if gui {
                gcc.arg("-mwindows");
            }
            tool(&mut gcc, &what("build"))
        }
    }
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
pub struct Outcome {
    pub exit: String,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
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

/// Everything in `\ctests\<folder>` (`\ctests` for "") on (a copy of) the image, folders
/// within it too: paths below it (backslashes between names), with a
/// file's contents or None for a folder.
pub fn read_tree(image: &Path, folder: &str) -> Result<BTreeMap<String, Option<Vec<u8>>>, String> {
    with_disk(image, |f, dir| {
        let e = |e| format!("OpFS: {e:?}");
        let start = match f.lookup(dir, folder) {
            _ if folder.is_empty() => dir,
            Ok(Some((ino, Kind::Dir))) => ino,
            Ok(_) => return Err(format!("no folder \\ctests\\{folder} on the test disk")),
            Err(why) => return Err(e(why)),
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

/// One build of one program.
struct Build<'a> {
    /// `<program>-<toolchain>`.
    stem: String,
    program: &'a str,
    arguments: Option<&'a str>,
    /// Whether it needs the desktop or the console to itself on Windows
    /// ([`needs_desktop`]).
    desktop: bool,
    /// The files it alone needs beside it: itself, its input and the
    /// programs it starts.
    files: Vec<(String, Vec<u8>)>,
    /// What its outcome on Windows depends on ([`Keys::key`]).
    key: String,
}

/// Whether program `p` shares something of the Windows desktop with other
/// programs: windows (the foreground, the clipboard, the pointer) or the
/// console (whose Ctrl+C reaches every program on it). Those run one after
/// another; the rest run beside them.
fn needs_desktop(src: &Path, p: &str) -> Result<bool, String> {
    let path = source(src, p);
    let text = fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let windows = libs(src, p, "msvc")?.iter().any(|l| ["user32", "gdi32", "comdlg32", "win32u"].contains(&l.as_str()));
    let drives = apps(src, p)?.iter().any(|a| apps_dir().join(format!("{a}.c")).is_file());
    Ok(windows || drives || gui_subsystem(src, p)? || text.contains("Console") || text.contains("CONOUT$") || text.contains("CONIN$"))
}

/// The files of a run of `builds`: its list, the files every program finds
/// (`common`), the host's services and each build's own.
fn run_files(builds: &[&Build], common: &[(String, Vec<u8>)], services: String) -> Vec<(String, Vec<u8>)> {
    let mut list = String::from("# Generated by cargo xtask test.\n");
    for b in builds {
        match b.arguments {
            Some(a) => list.push_str(&format!("{}.exe {a}\n", b.stem)),
            None => list.push_str(&format!("{}.exe\n", b.stem)),
        }
    }
    let mut files: BTreeMap<String, Vec<u8>> = common.iter().cloned().collect();
    files.insert("tests.txt".into(), list.into_bytes());
    files.insert("netsvc.txt".into(), services.into_bytes());
    for b in builds {
        files.extend(b.files.iter().cloned());
    }
    files.into_iter().collect()
}

/// The host's services for the socket programs of one run.
struct Services {
    echo: netsvc::UdpEcho,
    tcp: netsvc::TcpService,
    site: netsvc::HttpSite,
}

impl Services {
    fn start() -> Result<Services, String> {
        Ok(Services { echo: netsvc::UdpEcho::start()?, tcp: netsvc::TcpService::start()?, site: netsvc::HttpSite::start()? })
    }

    /// `netsvc.txt` for programs that reach them at `address`, and the web
    /// site by `name`.
    fn describe(&self, address: &str, name: &str) -> String {
        format!("{address} {} {} {} {name}\n", self.tcp.port, self.echo.port, self.site.port)
    }

    /// Datagrams echoed, connections served, web requests answered.
    fn counts(&self) -> [u64; 3] {
        [&self.echo.echoed, &self.tcp.served, &self.site.served].map(|n| u64::from(n.load(std::sync::atomic::Ordering::Relaxed)))
    }
}

/// Runs `builds` on Windows in folder `host`, one after another. In the
/// background (`console` false) they get a console of their own, unseen.
fn run_on_windows(builds: &[&Build], common: &[(String, Vec<u8>)], host: &Path, console: bool) -> Result<(BTreeMap<String, Outcome>, [u64; 3]), String> {
    let services = Services::start()?;
    fs::create_dir_all(host).map_err(|e| format!("creating {}: {e}", host.display()))?;
    for (name, data) in run_files(builds, common, services.describe("127.0.0.1", "localhost")) {
        crate::write(&host.join(name), &data)?;
    }
    let _desktop = if console && builds.iter().any(|b| b.desktop) { Some(par::desktop_lock()?) } else { None };
    let mut runner = Command::new(host.join("runtests.exe"));
    runner.current_dir(host).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    if !console {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut runner, CREATE_NO_WINDOW);
    }
    let runner = runner.spawn().map_err(|e| format!("starting the runner on the host: {e}"))?;
    crate::job::ends_with_us(&runner);
    let o = runner.wait_with_output().map_err(|e| format!("running the runner on the host: {e}"))?;
    if !o.status.success() {
        return Err(format!("the runner failed on the host: {}", String::from_utf8_lossy(&o.stdout)));
    }
    let stems: Vec<String> = builds.iter().map(|b| b.stem.clone()).collect();
    Ok((outcomes(&stems, &mut |n| fs::read(host.join(n)).ok())?, services.counts()))
}

/// What one machine running OpOS produced.
struct OposRun {
    outcomes: BTreeMap<String, Outcome>,
    run_ms: u128,
    image: PathBuf,
    /// The files put on its disk and the outputs read back.
    known: Vec<String>,
    counts: [u64; 3],
    /// What its network peer says it did.
    peer: Option<String>,
}

/// Where and how the programs run in OpOS.
struct Machines<'a> {
    q: &'a qemu::Qemu,
    iso: &'a Path,
    dir: &'a Path,
    memory_mb: u32,
    cpus: u32,
}

/// The network adapters a machine has: slirp's and the peer's.
const LINKS: usize = 2;

/// Whether a serial line says that an adapter has a new lease (its address
/// is checked and in use by then): "Network: Ethernet: 10.0.2.15/24 from
/// 10.0.2.2 for 86400 s, gateway 10.0.2.2".
fn is_lease(line: &str) -> bool {
    line.contains("Network: ") && line.contains(" from ") && line.contains(" for ")
}

/// Runs `builds` one after another in OpOS, on machine number `n`.
fn run_on_opos(m: &Machines, n: usize, builds: &[&Build], common: &[(String, Vec<u8>)]) -> Result<OposRun, String> {
    let tag = if n == 0 { String::new() } else { format!("-{}", n + 1) };
    let services = Services::start()?;
    let files = run_files(builds, common, services.describe("10.0.2.2", "http.peer.test"));
    let image = m.dir.join(format!("ctest{tag}-nvme.img"));
    make_disk(&image, &files)?;
    let mut cmd = m.q.command(&qemu::Machine {
        iso: Some(m.iso.to_path_buf()),
        disks: vec![qemu::Disk { path: image.clone(), bus: qemu::Bus::Nvme }],
        memory_mb: m.memory_mb,
        cpus: m.cpus,
        headless: true,
        scratch_disks: true,
        // Programs may inject controllers (kernel/src/pads.rs).
        cmdline: Some("opos.fakes".into()),
        debug_exit: false,
        monitor_port: None,
        qmp_port: None,
        vars: m.dir.join(format!("ctest{tag}-vars.fd")),
        ..Default::default()
    })?;
    cmd.args(netpeer::slirp_args(netpeer::Model::VirtioNet));
    // The frame-level peer on a second link, an e1000e: it leases an
    // address and is the DNS server that names the host's web site.
    let peer = netpeer::Peer::listen_for(0, netpeer::Model::E1000e)?;
    cmd.args(peer.qemu_args());
    let peer = peer.serve_names();
    let mut s = qemu::Session::start(cmd, None, false)?;
    let secs = Duration::from_secs;
    let log = m.dir.join(format!("ctest{tag}-serial.log"));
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
    while s.lines.iter().filter(|l| is_lease(l)).count() < LINKS {
        if s.wait_for(is_lease, secs(60)).is_none() {
            return Err(fail("the network adapters got no addresses".into(), s));
        }
    }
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
    let stems: Vec<String> = builds.iter().map(|b| b.stem.clone()).collect();
    let mut names: Vec<String> = vec!["results.txt".into()];
    for st in &stems {
        names.push(format!("{st}.out"));
        names.push(format!("{st}.err"));
    }
    let mut back = read_disk(&image, &names)?;
    let outcomes = outcomes(&stems, &mut |n| back.remove(n))?;
    names.extend(files.into_iter().map(|(n, _)| n));
    let peer = if peer.is_finished() { peer.join().ok() } else { None };
    Ok(OposRun { outcomes, run_ms, image, known: names, counts: services.counts(), peer })
}

/// Deals `builds` out to `hands`, a program's builds together (they use the
/// same names for files, events and registry keys): the same programs
/// always meet on the same machine.
fn deal<'a>(builds: &[&'a Build<'a>], hands: usize) -> Vec<Vec<&'a Build<'a>>> {
    let mut out: Vec<Vec<&Build>> = (0..hands.max(1)).map(|_| Vec::new()).collect();
    let (mut n, mut last) = (0, None);
    for b in builds {
        if last.is_some_and(|l| l != b.program) {
            n += 1;
        }
        last = Some(b.program);
        out[n % hands.max(1)].push(b);
    }
    out.retain(|h| !h.is_empty());
    out
}

/// How one program's runs on Windows and in OpOS compare.
enum Verdict {
    Same,
    /// Windows says its run cannot be compared, and why: the window tests
    /// when Windows keeps the foreground for the person using the desktop.
    NotCompared(String),
    /// What differs.
    Differs(String),
}

/// Why a run on Windows cannot be compared, if it says so.
fn why_not_compared(windows: &Outcome) -> Option<String> {
    String::from_utf8_lossy(&windows.stderr).lines().find_map(|l| l.strip_prefix(NOT_COMPARED)).map(|why| why.trim().to_string())
}

/// What a program wrote, of its output the last lines: such programs say
/// there what went wrong.
fn said(o: &Outcome) -> String {
    let out = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut said = lines[lines.len().saturating_sub(10)..].join("; ");
    let err = String::from_utf8_lossy(&o.stderr);
    if !err.trim().is_empty() {
        said = format!("{said} | {}", err.trim());
    }
    said
}

/// Windows's run that counts, and how OpOS's compares with it. `again` is
/// Windows's second run, made because the first one differed: it counts if
/// it can be compared. If it cannot, the difference stands.
fn judge<'a>(first: &'a Outcome, again: Option<&'a Outcome>, opos: &Outcome) -> (&'a Outcome, Verdict) {
    let Some(second) = again else { return (first, compare(first, opos)) };
    let Some(why) = why_not_compared(second) else { return (second, compare(second, opos)) };
    let verdict = match compare(first, opos) {
        Verdict::Differs(what) => Verdict::Differs(format!("{what} (and Windows, asked again, could not be compared: {why})")),
        verdict => verdict,
    };
    (first, verdict)
}

/// Whether a program ran to its end: it was started and ended in time.
fn ended(o: &Outcome) -> bool {
    o.exit.starts_with("exit=")
}

fn compare(windows: &Outcome, opos: &Outcome) -> Verdict {
    if let Some(why) = why_not_compared(windows) {
        // Its output then says nothing, but it must have run to its end in
        // OpOS, and not into an exception (0xC...).
        return match ended(opos) && !opos.exit.starts_with("exit=0xc") {
            true => Verdict::NotCompared(why),
            false => Verdict::Differs(format!("OpOS: {}, and Windows could not be compared: {why}", opos.exit)),
        };
    }
    let mut why = Vec::new();
    // Two that hang are not the same: what they would have done is unknown.
    if windows.exit != opos.exit || !ended(windows) {
        why.push(format!("exit: Windows {}, OpOS {}", windows.exit, opos.exit));
    }
    let (want, have) = (take_metrics(&windows.stdout).1, take_metrics(&opos.stdout).1);
    if want != have {
        why.push(format!("stdout differs at {}", first_difference(&want, &have)));
    }
    if windows.stderr != opos.stderr {
        why.push(format!("stderr differs at {}", first_difference(&windows.stderr, &opos.stderr)));
    }
    if why.is_empty() { Verdict::Same } else { Verdict::Differs(why.join("; ")) }
}

/// How many machines the programs are dealt out to (`OPOS_CTEST_MACHINES`).
/// With 1, everything runs one after another, on Windows too.
const MACHINES: usize = 4;
/// How many programs run at once on Windows beside those that need the
/// desktop.
const BACKGROUND_LANES: usize = 3;
/// How often Windows is asked again about a program that differs, while its
/// answer cannot be compared (someone uses the PC).
const ASK_AGAIN: usize = 2;
/// When more programs than this differ from Windows, OpOS is at fault and
/// running them again would only take time.
const RUN_AGAIN_AT_MOST: usize = 40;

/// Runs the whole comparison; returns the report lines.
pub fn run(q: &qemu::Qemu, iso: &Path, dir: &Path, runner: &Path, memory_mb: u32, cpus: u32, one_by_one: bool) -> Result<String, String> {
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
    let machines = std::env::var("OPOS_CTEST_MACHINES").ok().and_then(|v| v.parse().ok()).unwrap_or(if one_by_one { 1 } else { MACHINES }).max(1);
    let args = arguments(&src)?;
    let limits = limits(&src, &progs)?;
    let opos_only = opos_only(&src, &progs)?;
    let builds_with = |p: &str, t: &Toolchain| match limits.get(p) {
        Some(names) => names.iter().any(|n| n == t.name),
        // `md3` is for the programs that ask for it.
        None => t.name != "md3",
    };
    let work = dir.join("ctests");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| format!("creating {}: {e}", work.display()))?;

    // Build. Each program is run once per toolchain it is built with, as
    // `<program>-<toolchain>`. The programs the drivers among them start
    // (`// app:`) are built with the driver's toolchain.
    let t0 = std::time::Instant::now();
    let app_srcs = app_dirs();
    let app_source = |a: &str| app_srcs.iter().find(|d| source(d, a).is_file()).ok_or(format!("no program {a}.c or .cpp among the apps for `// app: {a}`"));
    let mut wanted: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for p in &progs {
        wanted.insert(p, apps(&src, p)?);
    }
    let fonts = ["OpSans-Regular.ttf", "OpSans-Bold.ttf", "OpMono-Regular.ttf"].map(|f| root.join("desktop/fonts").join(f));
    let keys = Keys::new(&key_files(&src, &fonts)?)?;
    let versions = par::map(&tools, tools.len(), version).into_iter().collect::<Result<Vec<_>, String>>()?;
    let store = Store::open()?;
    store.clean();
    // A program's sources: with those of the programs it starts, and the
    // input the runner gives it (`<program>.in`, a file, or
    // `<program>.pipe`, written into a pipe).
    let sources = |p: &str| -> Result<Vec<PathBuf>, String> {
        let mut v = vec![source(&src, p)];
        for a in &wanted[p] {
            v.extend(files_named(app_source(a)?, a)?);
        }
        v.extend(["in", "pipe"].iter().map(|e| src.join(format!("{p}.{e}"))).filter(|f| f.is_file()));
        Ok(v)
    };
    // Every (toolchain, program, its folder) and its key; those built by an
    // earlier run from the same sources are not built again.
    let mut jobs: Vec<((&Toolchain, &str, &Path), String)> = Vec::new();
    for (t, version) in tools.iter().zip(&versions) {
        let mine: Vec<&String> = progs.iter().filter(|p| builds_with(p, t)).collect();
        for p in &mine {
            jobs.push(((t, p.as_str(), src.as_path()), keys.key(&sources(p)?, version, args.get(*p).map_or("", String::as_str))?));
        }
        for a in mine.iter().flat_map(|p| &wanted[p.as_str()]).collect::<BTreeSet<_>>() {
            let dir = app_source(a)?;
            jobs.push(((t, a, dir), keys.key(&files_named(dir, a)?, version, "")?));
        }
    }
    let mut to_build = Vec::new();
    for (job @ (t, p, _), key) in &jobs {
        let stem = format!("{p}-{}", t.name);
        match store.program(&stem, key) {
            Some(exe) => crate::write(&work.join(format!("{stem}.exe")), &exe)?,
            None => to_build.push((*job, stem, key)),
        }
    }
    compile_all(&to_build.iter().map(|(job, ..)| *job).collect::<Vec<_>>(), &work)?;
    for (_, stem, key) in &to_build {
        store.put_program(stem, key, &crate::read(&work.join(format!("{stem}.exe")))?);
    }
    let helpers = build_helpers(&tools, &src.join("helpers"), &work.join("helpers"))?;
    if !helpers.is_empty() {
        println!("    built {} helpers ({})", helpers.len(), helpers.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "));
    }
    // What every program finds beside it: the helpers and OpOS's fonts,
    // which the text tests load privately on both sides.
    let mut common: Vec<(String, Vec<u8>)> = vec![("runtests.exe".into(), crate::read(runner)?)];
    common.extend(helpers);
    for f in &fonts {
        common.push((f.file_name().unwrap_or_default().to_string_lossy().into_owned(), crate::read(f)?));
    }
    let mut builds: Vec<Build> = Vec::new();
    for p in &progs {
        let desktop = needs_desktop(&src, p)?;
        for ((t, _, _), key) in jobs.iter().filter(|((_, name, dir), _)| name == p && *dir == src) {
            let stem = format!("{p}-{}", t.name);
            let mut files = vec![(format!("{stem}.exe"), crate::read(&work.join(format!("{stem}.exe")))?)];
            for a in &wanted[p.as_str()] {
                let name = format!("{a}-{}.exe", t.name);
                files.push((name.clone(), crate::read(&work.join(name))?));
            }
            for ext in ["in", "pipe"] {
                let path = src.join(format!("{p}.{ext}"));
                if path.is_file() {
                    files.push((format!("{stem}.{ext}"), crate::read(&path)?));
                }
            }
            let arguments = args.get(p).map(String::as_str);
            builds.push(Build { stem, program: p, arguments, desktop, files, key: key.clone() });
        }
    }
    println!(
        "    {} programs with {} toolchains ({}): {} builds ready in {:.1} s, {} of them kept from earlier runs",
        progs.len(),
        tools.len(),
        tools.iter().map(|t| t.name).collect::<Vec<_>>().join(", "),
        builds.len(),
        t0.elapsed().as_secs_f64(),
        builds.iter().filter(|b| !to_build.iter().any(|(_, stem, _)| *stem == b.stem)).count()
    );

    // Windows's outcomes that are known already, and the programs to run
    // there: those that need the desktop one after another, the others in a
    // few lanes beside them.
    let mut expected: BTreeMap<String, Outcome> = BTreeMap::new();
    for b in &builds {
        if let Some(o) = store.get(&b.stem, &b.key).filter(|_| !opos_only.contains_key(b.program)) {
            expected.insert(b.stem.clone(), o);
        }
    }
    let kept: BTreeSet<String> = expected.keys().cloned().collect();
    let to_run: Vec<&Build> = builds.iter().filter(|b| !kept.contains(&b.stem) && !opos_only.contains_key(b.program)).collect();
    let mut lanes: Vec<(Vec<&Build>, bool)> = Vec::new();
    if machines == 1 {
        lanes.push((to_run, true));
    } else {
        let (desktop, background): (Vec<&Build>, Vec<&Build>) = to_run.into_iter().partition(|b| b.desktop);
        lanes.push((desktop, true));
        lanes.extend(deal(&background, BACKGROUND_LANES).into_iter().map(|l| (l, false)));
    }
    lanes.retain(|(l, _)| !l.is_empty());

    // OpOS. The `/MD` programs that use the C++ standard library need
    // msvcp140.dll, which programs ship themselves (it is not an OS DLL): the
    // host's copy goes on the test disk, next to the programs, and nowhere
    // else (not in the OS image; Windows runs the programs with its own).
    let mut opos_common = common.clone();
    if tools.iter().any(|t| t.name.starts_with("md")) {
        if let Some(dll) = host_msvcp140() {
            opos_common.push(("msvcp140.dll".into(), dll));
        }
    }
    let shards = deal(&builds.iter().collect::<Vec<_>>(), machines);
    let place = Machines { q, iso, dir, memory_mb, cpus };
    let t0 = std::time::Instant::now();
    let (windows, opos) = std::thread::scope(|s| {
        let windows: Vec<_> = lanes
            .iter()
            .enumerate()
            .map(|(n, (l, console))| {
                let host = work.join(if n == 0 { "host".to_string() } else { format!("host-{}", n + 1) });
                let common = &common;
                s.spawn(move || run_on_windows(l, common, &host, *console))
            })
            .collect();
        // One machine alone waits for Windows: nothing runs beside anything.
        let windows = if machines == 1 { Err(windows.into_iter().map(|h| h.join().expect("a Windows lane")).collect::<Vec<_>>()) } else { Ok(windows) };
        let opos: Vec<_> = shards
            .iter()
            .enumerate()
            .map(|(n, l)| {
                let (place, common) = (&place, &opos_common);
                s.spawn(move || run_on_opos(place, n, l, common))
            })
            .collect();
        let opos: Vec<_> = opos.into_iter().map(|h| h.join().expect("a machine")).collect();
        let windows = windows.map_or_else(|done| done, |w| w.into_iter().map(|h| h.join().expect("a Windows lane")).collect());
        (windows, opos)
    });
    let mut counts = [0u64; 3];
    let mut add = |c: [u64; 3]| counts.iter_mut().zip(c).for_each(|(a, b)| *a += b);
    for w in windows {
        let (outcomes, c) = w?;
        expected.extend(outcomes);
        add(c);
    }
    let opos = opos.into_iter().collect::<Result<Vec<_>, String>>()?;
    opos.iter().for_each(|o| add(o.counts));
    println!("    ran on Windows ({} builds, {} outcomes kept from earlier runs) and on {} machines with OpOS in {:.1} s", builds.len() - kept.len(), kept.len(), opos.len(), t0.elapsed().as_secs_f64());

    let mut have: BTreeMap<&str, (usize, &Outcome)> = BTreeMap::new();
    for (n, o) in opos.iter().enumerate() {
        have.extend(o.outcomes.iter().map(|(st, o)| (st.as_str(), (n, o))));
    }
    // What differs is run on Windows once more, alone, now that nothing
    // else runs: a busy PC, or its user, changes what some programs see
    // there (Windows merges key repeats that a program is slow to take).
    // OpOS's run stands: it must print what Windows does.
    let mut differs: Vec<&Build> = builds.iter().filter(|b| !opos_only.contains_key(b.program) && matches!(compare(&expected[&b.stem], have[b.stem.as_str()].1), Verdict::Differs(_))).collect();
    let mut again: BTreeMap<String, Outcome> = BTreeMap::new();
    for n in 1..=ASK_AGAIN {
        if differs.is_empty() || differs.len() > RUN_AGAIN_AT_MOST {
            break;
        }
        println!("    running {} on Windows again, alone", differs.iter().map(|b| b.stem.as_str()).collect::<Vec<_>>().join(", "));
        again.extend(run_on_windows(&differs, &common, &work.join(format!("host-again-{n}")), true)?.0);
        differs.retain(|b| why_not_compared(&again[&b.stem]).is_some());
    }

    let diff = work.join("diff");
    let mut bad = Vec::new();
    let mut bad_machines = BTreeSet::new();
    let mut not_compared = Vec::new();
    let mut second = Vec::new();
    let mut metrics = Vec::new();
    for b in &builds {
        let st = &b.stem;
        let (machine, have) = have[st.as_str()];
        if opos_only.contains_key(b.program) {
            metrics.extend(take_metrics(&have.stdout).0.iter().map(|m| format!("{st} OpOS: {m}")));
            if have.exit != "exit=0x00000000" {
                bad.push(format!("{st} (in OpOS only): {}: {}", have.exit, said(have)));
                bad_machines.insert(machine);
            }
            continue;
        }
        let (want, verdict) = judge(&expected[st], again.get(st), have);
        for m in take_metrics(&want.stdout).0 {
            metrics.push(format!("{st} Windows{}: {m}", if kept.contains(st) { " (an earlier run)" } else { "" }));
        }
        for m in take_metrics(&have.stdout).0 {
            metrics.push(format!("{st} OpOS: {m}"));
        }
        match verdict {
            Verdict::Same => {
                if again.contains_key(st) {
                    second.push(st.as_str());
                }
                if again.contains_key(st) || !kept.contains(st) {
                    store.put(st, &b.key, want);
                }
            }
            Verdict::NotCompared(why) => {
                not_compared.push(format!("{st}: {why}"));
                // OpOS's outputs are kept, to be looked at.
                let dir = work.join("not-compared");
                let _ = fs::create_dir_all(&dir);
                let _ = fs::write(dir.join(format!("{st}.opos.out")), &have.stdout);
                let _ = fs::write(dir.join(format!("{st}.opos.err")), &have.stderr);
            }
            Verdict::Differs(why) => {
                let _ = fs::create_dir_all(&diff);
                let _ = fs::write(diff.join(format!("{st}.windows.out")), &want.stdout);
                let _ = fs::write(diff.join(format!("{st}.opos.out")), &have.stdout);
                let _ = fs::write(diff.join(format!("{st}.windows.err")), &want.stderr);
                let _ = fs::write(diff.join(format!("{st}.opos.err")), &have.stderr);
                // What Windows did in an earlier run stays known if it could
                // not be asked again: OpOS did the same then.
                if again.get(st).is_none_or(|o| why_not_compared(o).is_none()) {
                    store.forget(st, &b.key);
                }
                bad.push(format!("{st}: {why}"));
                bad_machines.insert(machine);
            }
        }
    }
    if !bad.is_empty() {
        // What the programs left on the disk, to be looked at beside
        // what they left on Windows (in `host`).
        for n in bad_machines {
            if let Ok(left) = left_files(&opos[n].image, &opos[n].known) {
                let dir = diff.join("opos-files");
                let _ = fs::create_dir_all(&dir);
                for (n, data) in left {
                    let _ = fs::write(dir.join(n), data);
                }
            }
        }
        return Err(format!(
            "{} of {} Windows C programs differ from Windows (outputs in {}):\n  {}",
            bad.len(),
            builds.len(),
            diff.display(),
            bad.join("\n  ")
        ));
    }
    let mut summary = format!(
        "Windows C programs: {} builds ({} programs, {} toolchains) match Windows byte for byte (stdout, stderr, exit code); OpOS ran them in {} ms on {} machines; {} outcomes of Windows kept from earlier runs",
        builds.iter().filter(|b| !opos_only.contains_key(b.program)).count() - not_compared.len(),
        progs.len() - opos_only.len(),
        tools.len(),
        opos.iter().map(|o| o.run_ms).max().unwrap_or(0),
        opos.len(),
        kept.len()
    );
    if !opos_only.is_empty() {
        summary.push_str(&format!("; run in OpOS only ({}): {}", opos_only.len(), opos_only.iter().map(|(p, why)| format!("{p} ({why})")).collect::<Vec<_>>().join(", ")));
    }
    if !second.is_empty() {
        summary.push_str(&format!("; matched Windows only when it ran them again, alone ({}): {}", second.len(), second.join(", ")));
    }
    if !not_compared.is_empty() {
        summary.push_str(&format!("; NOT COMPARED ({}): {}", not_compared.len(), not_compared.join("; ")));
    }
    summary.push_str(&format!("; host services: {} datagrams echoed, {} TCP connections served, {} web requests answered", counts[0], counts[1], counts[2]));
    for p in opos.iter().filter_map(|o| o.peer.as_ref()) {
        summary.push_str(&format!("; {p}"));
    }
    for m in &metrics {
        summary.push_str(&format!("\n    OPOS-METRIC {m}"));
    }
    println!("    {summary}");
    Ok(summary + "\n")
}

/// The files in `dir` named `name.*` (a program's source, resources and
/// icon).
fn files_named(dir: &Path, name: &str) -> Result<Vec<PathBuf>, String> {
    Ok(files_in(dir)?.into_iter().filter(|f| f.file_stem().is_some_and(|s| s == name)).collect())
}

/// The files in `dir`, sorted.
fn files_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()).collect();
    v.sort();
    Ok(v)
}

/// The files that every program's outcome is taken to depend on: the
/// runner, the host's services, the helpers built into DLLs and programs,
/// the pictures and resource scripts, and the fonts. (A program's own
/// sources, headers, input and arguments are in its own key.)
fn key_files(src: &Path, fonts: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let root = crate::root();
    let mut v = vec![root.join("win/runner/src/main.rs"), root.join("xtask/src/netsvc.rs")];
    v.extend(files_in(&src.join("helpers"))?.into_iter().filter(|f| f.extension().is_none_or(|e| e != "h")));
    v.extend(files_in(src)?.into_iter().filter(|f| f.extension().is_some_and(|e| ["rc", "ico", "bmp"].iter().any(|x| e == *x))));
    v.extend(fonts.iter().cloned());
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leases_are_told_from_other_network_lines() {
        assert!(is_lease("[  ok  ] Network: Ethernet 2: 10.77.0.50/24 from 10.77.0.1 for 3600 s, gateway 10.77.0.1"));
        for other in ["Network: Ethernet: fe80::1 ready", "Network: Ethernet: DHCP", "Network: Ethernet: address 10.0.2.15 gone", "OPOS-SHELL-READY"] {
            assert!(!is_lease(other), "{other}");
        }
    }

    #[test]
    fn outcomes_are_compared_without_their_measurements() {
        let o = |exit: &str, out: &str, err: &str| Outcome { exit: exit.into(), stdout: out.into(), stderr: err.into() };
        let windows = o("exit=0", "a\nOPOS-METRIC x=1\nb\n", "");
        assert!(matches!(compare(&windows, &o("exit=0", "a\nb\nOPOS-METRIC x=9\n", "")), Verdict::Same));
        for other in [o("exit=1", "a\nb\n", ""), o("exit=0", "a\nc\n", ""), o("exit=0", "a\nb\n", "e")] {
            assert!(matches!(compare(&windows, &other), Verdict::Differs(_)));
        }
        let busy = o("exit=0", "", "OPOS-CTEST-NOT-COMPARED: someone is typing\n");
        assert!(matches!(compare(&busy, &windows), Verdict::NotCompared(why) if why == "someone is typing"));
        // Only Windows can say so: OpOS always has the desktop to itself.
        assert!(matches!(compare(&windows, &busy), Verdict::Differs(_)));
        // What hung or crashed is a failure, whatever Windows did.
        assert!(matches!(compare(&busy, &o("exit=0x00000001", "x", "")), Verdict::NotCompared(_)));
        for bad in ["timeout", "cannot-start error=126", "exit=0xc0000005"] {
            assert!(matches!(compare(&busy, &o(bad, "", "")), Verdict::Differs(why) if why.contains(bad)), "{bad}");
        }
        assert!(matches!(compare(&o("timeout", "a", ""), &o("timeout", "a", "")), Verdict::Differs(_)));
        // An exception that Windows has too is what some programs are for.
        assert!(matches!(compare(&o("exit=0xc0000005", "a", ""), &o("exit=0xc0000005", "a", "")), Verdict::Same));
    }

    #[test]
    fn a_difference_stands_until_windows_takes_it_back() {
        let o = |out: &str, err: &str| Outcome { exit: "exit=0".into(), stdout: out.into(), stderr: err.into() };
        let (first, opos, busy) = (o("a", ""), o("b", ""), o("", "OPOS-CTEST-NOT-COMPARED: someone is typing\n"));
        assert!(matches!(judge(&first, None, &opos).1, Verdict::Differs(_)));
        let (counts, verdict) = judge(&first, Some(&opos), &opos);
        assert!(counts.stdout == b"b" && matches!(verdict, Verdict::Same));
        let (counts, verdict) = judge(&first, Some(&busy), &opos);
        assert!(counts.stdout == b"a" && matches!(verdict, Verdict::Differs(why) if why.contains("someone is typing")));
        assert!(matches!(judge(&busy, None, &opos).1, Verdict::NotCompared(_)));
    }

    #[test]
    fn each_linker_gets_its_libraries() {
        let text = "// libs: ole32\n// libs-msvc: xinput uuid\n// libs-mingw: xinput1_4\nint x; // libs: no\n";
        assert_eq!(libs_in(text, "msvc"), ["ole32", "xinput", "uuid"]);
        assert_eq!(libs_in(text, "mingw"), ["ole32", "xinput1_4"]);
    }

    #[test]
    fn a_programs_builds_stay_together() {
        let builds: Vec<Build> = ["a", "a", "b", "b", "b", "c", "d", "e"]
            .iter()
            .enumerate()
            .map(|(n, p)| Build { stem: format!("{p}-{n}"), program: p, arguments: None, desktop: false, files: Vec::new(), key: String::new() })
            .collect();
        let all: Vec<&Build> = builds.iter().collect();
        for hands in 1..=9 {
            let dealt = deal(&all, hands);
            assert_eq!(dealt.len(), hands.min(5));
            assert_eq!(dealt.iter().map(Vec::len).sum::<usize>(), builds.len());
            for p in ["a", "b", "c", "d", "e"] {
                assert_eq!(dealt.iter().filter(|h| h.iter().any(|b| b.program == p)).count(), 1, "{p} dealt to {hands}");
            }
        }
        assert!(deal(&[], 4).is_empty());
    }
}
