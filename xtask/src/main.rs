//! OpOS build tool. Run `cargo xtask help`.

mod ctests;
mod d3d;
#[cfg(test)]
mod definitions;
mod fat;
mod gpu;
mod gui;
mod hwprobe;
mod image_check;
mod initrd;
mod iso;
mod job;
mod netpeer;
mod netsvc;
mod pads;
mod par;
mod png;
mod qemu;
mod sound;
mod stick;
mod store;
mod usbpeer;
mod win32;
mod winresults;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const USAGE: &str = "\
usage: cargo xtask <command> [options]

commands:
  all              build the ISO and run every test (default)
  build            compile the boot loader and kernel
  iso              build build/opos.iso (bootable from CD/DVD and USB on UEFI PCs)
  test [--one-by-one]  every test: the host tests, then the steps in QEMU side
                   by side. Speed figures (OPOS-METRIC) taken that way are not
                   comparable; --one-by-one runs each step alone, for figures
  ctest            only the Windows C program comparison (built, run on Windows and in OpOS)
  ktest            only the kernel self-tests in QEMU
  nettest          only the network step in QEMU (the network peer and slirp)
  fuzz [SECS] [SEED]  the fuzzing campaign over the packet and message
                   parsers (net/fuzz): SECS a target (default 600), from SEED
                   (hex; default the clock); failing inputs go to build/fuzz
  sound            only the sound step in QEMU: what OpOS plays, recorded to WAV
                   files and checked (OPOS_SOUND_ONLY narrows it)
  pads             only the pads step in QEMU: game controllers the harness or
                   a program plays (OPOS_PADS_ONLY narrows it)
  gputest          only the GPU's steps in QEMU: the kernel's GPU tests, then the
                   scenes, chains and renderers (OPOS_KTEST_ONLY=a,b: only
                   these kernel tests; OPOS_GPU_SCENES=all: every scene)
  warp             draw the GPU's test scenes with Direct3D 11 on WARP (Windows)
                   and compare them with the stored pictures
  xe-check         the Xe-LP instruction encodings against Intel's iga64.dll,
                   where the host has it
  frames           only the desktop's frame-rate tests, on a quiet PC
  d3d [windows] [PROGRAM...]
                   the programs of win/tests/d3d with Microsoft's DLLs and with
                   ours on Windows, and in OpOS, compared
  d3d-check [store]  Direct3D's tables (win/d3d/abi) against the Windows SDK's
                   headers, with Microsoft's compiler
  probe stick      make build/opos-probe.iso from build/opos.iso: a stick that
                   shows what a PC has and starts nothing (README: a real PC)
  probe FILE...    read what it showed, from photos or screenshots of its codes
                   (PNG, JPEG), a phone's text or a serial log, into
                   build/probe: the text and a recording of the GPU's registers
  probe test       only the USB stick's and the probe's part of the install step
                   in QEMU, on build/opos.iso
  installtest      only the install, power cut and recovery step in QEMU
                   (with Settings' static address kept across a reboot)
  guitest          only the desktop's screenshot and frame-time tests in QEMU,
                   on the standard VGA and on virtio-gpu
                   (OPOS_GUI_BLESS=1 writes new reference images)
  run [options]    boot the ISO in a QEMU window (serial log in this terminal)
      --smp N      number of CPUs (default 4)
      --mem MB     memory in MiB (default 512)
      --cmdline S  kernel command line, e.g. \"opos.test\"
      --headless   no window
      --sound      play through the host's speakers (else the sound card is silent)
      --disk F[:bus]  attach disk image F (created at 2 GiB if missing);
                   bus is nvme (default), sata or virtio; repeatable
      --from-disk  boot from the first disk instead of the ISO
  store-key new FILE      make an App Store signing key pair: the private half
                          goes to FILE (outside the repository), the public
                          half is printed (for desktop/pkg/keys/release.pub)
  store-key public FILE   print the public half of a private key file
  store-pack FOLDER OUT   make a package (a ZIP file) of FOLDER, whose
                          opos-package.txt manifest is checked
  store-sign REPO KEY [--name NAME] [--serial N]
                          sign the packages in folder REPO and write its signed
                          catalogue (catalog.txt, catalog.sig): NAME the first
                          time, N higher each time (default: the time)
  help             show this text

environment:
  OPOS_QEMU, OPOS_OVMF_CODE, OPOS_OVMF_VARS   override QEMU / firmware paths
  OPOS_ACCEL                                  QEMU accelerator (default: tcg)
  OPOS_KTEST_ONLY=a,b                         ktest, gputest: run only the self-tests named
  OPOS_GUI_DISPLAY=vga|virtio                 guitest/test: the desktop step on one display only
  OPOS_CTEST_ONLY=a,b                         ctest: only the C programs named
  OPOS_SOUND_ONLY=a,b/c                       sound/test: only these files (or file/scenario) of xtask/src/sound
  OPOS_SOUND_MACHINES=N                       sound/test: machines recorded at once (default 3)
  OPOS_PADS_ONLY, OPOS_PADS_MACHINES          pads/test: the same for xtask/src/pads
  OPOS_GPU_SCENES=all                         gputest/test: every GPU scene in OpOS, not a third
  OPOS_GPU_LONG=S                             gputest/test: two programs draw for S seconds beside
                                              an animating desktop (default 120)
  OPOS_CTEST_FRESH=1                          ctest/test: run every C program on Windows again
                                              (Windows's outcomes are kept in build/shared)
  OPOS_CTEST_MACHINES=N                       ctest/test: deal the C programs out to N machines (default 4)";

const TEST_CPUS: u32 = 4;
const TEST_MEMORY_MB: u32 = 512;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => ("all", &[][..]),
    };
    let result = match cmd {
        "all" => test(&[]),
        "build" => build().map(|_| ()),
        "iso" => make_iso().map(|_| ()),
        "test" => test(rest),
        // One of `test`'s steps, started by it (par::steps).
        "step" => step_alone(rest),
        "ctest" => ctest(),
        "ktest" => ktest(),
        "nettest" => nettest(),
        "guitest" => guitest(),
        "sound" => scenarios("sound"),
        "pads" => scenarios("pads"),
        "gputest" => gputest(),
        "warp" => gpu::warp::command(rest),
        "xe-check" => gpu::xecheck::command(rest),
        "frames" => gpu::frames::command(rest),
        "d3d" => d3d::command(rest),
        "d3d-check" => d3d::check::command(rest),
        "probe" => hwprobe::command(rest),
        "installtest" => installtest(),
        "fuzz" => fuzz(rest),
        "run" => run(rest),
        "store-key" => store::key_command(rest),
        "store-pack" => store::pack_command(rest),
        "store-sign" => store::sign_command(rest),
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\nerror: {e}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn out_dir() -> PathBuf {
    root().join("build")
}

fn step(msg: &str) {
    println!("\n==> {msg}");
}

fn cargo() -> Command {
    let mut c = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.current_dir(root());
    c
}

struct Binaries {
    loader: PathBuf,
    kernel: PathBuf,
    /// (initrd name, path) of each user program.
    programs: Vec<(String, PathBuf)>,
}

/// Boot programs packed into the initrd (freestanding, no imports).
const USER_PROGRAMS: &[&str] = &["hello", "utest", "crash", "spin", "ftest"];
/// Windows programs of OpOS's own, packed into the initrd for the tests.
const WIN_SAMPLES: &[&str] = &["w32hello", "w32conin", "w32thread", "w32msg", "w32own", "w32raw", "w32afd", "w32dns", "w32audio", "w32gpu"];
/// The desktop's programs (Phase 5), packed into the initrd.
const DESKTOP_PROGRAMS: &[&str] = &["opcomp", "opshell", "terminal", "opsh", "taskmgr", "settings", "notepad", "files", "viewer", "calc", "ping", "ipconfig", "netstat", "store", "oppkg", "audiodg"];
/// The GPU's test programs (Phase 8), packed into the initrd: package, programs.
const GPU_PROGRAMS: &[(&str, &[&str])] = &[("opos-gpuscenes-exe", &["gpuscenes"]), ("opos-gpu-chains", &["gpuchain", "gpugame", "gpuload"]), ("opos-gpu-apps", &["cubes", "particles", "gpuresize", "gpudesk"])];
/// The system DLLs, packed into the initrd (the "known DLLs").
const SYSTEM_DLLS: &[(&str, &str)] = &[
    ("opos-ntdll", "ntdll"),
    ("opos-kernel32", "kernel32"),
    ("opos-advapi32", "advapi32"),
    ("opos-msvcrt", "msvcrt"),
    ("opos-ucrtbase", "ucrtbase"),
    ("opos-vcruntime", "vcruntime140"),
    ("opos-vcruntime1", "vcruntime140_1"),
    ("opos-user32", "user32"),
    ("opos-version", "version"),
    ("opos-win32u", "win32u"),
    ("opos-gdi32", "gdi32"),
    ("opos-psapi", "psapi"),
    ("opos-comdlg32", "comdlg32"),
    ("opos-bcrypt", "bcrypt"),
    ("opos-ws2_32", "ws2_32"),
    ("opos-wsock32", "wsock32"),
    ("opos-dnsapi", "dnsapi"),
    ("opos-mswsock", "mswsock"),
    ("opos-iphlpapi", "iphlpapi"),
    ("opos-avrt", "avrt"),
    ("opos-ole32", "ole32"),
    ("opos-winmm", "winmm"),
    ("opos-mmdevapi", "mmdevapi"),
    ("opos-audioses", "audioses"),
    ("opos-dsound", "dsound"),
    ("opos-xaudio2_9", "xaudio2_9"),
    ("opos-xaudio2_8", "xaudio2_8"),
    ("opos-xaudio2_7", "xaudio2_7"),
    ("opos-x3daudio", "x3daudio1_7"),
    ("opos-xinput1_4", "xinput1_4"),
    ("opos-xinput1_3", "xinput1_3"),
    ("opos-xinput9_1_0", "xinput9_1_0"),
    ("opos-dinput8", "dinput8"),
    ("opos-hiddll", "hid"),
    ("opos-shell32", "shell32"),
    ("opos-shlwapi", "shlwapi"),
    ("opos-shcore", "shcore"),
    ("opos-imm32", "imm32"),
    ("opos-dwmapi", "dwmapi"),
    ("opos-oleaut32", "oleaut32"),
    ("opos-setupapi", "setupapi"),
    ("opos-cfgmgr32", "cfgmgr32"),
    ("opos-dbghelp", "dbghelp"),
    ("opos-crypt32", "crypt32"),
    ("opos-wininet", "wininet"),
    ("opos-winhttp", "winhttp"),
    ("opos-opengl32", "opengl32"),
    ("opos-uxtheme", "uxtheme"),
    ("opos-rpcrt4", "rpcrt4"),
    ("opos-userenv", "userenv"),
    ("opos-gamemode", "gamemode"),
    ("opos-gameconfighelper", "gameconfighelper"),
    ("opos-uiautomationcore", "uiautomationcore"),
    ("opos-secur32", "secur32"),
    ("opos-sspicli", "sspicli"),
    ("opos-ncrypt", "ncrypt"),
    ("opos-bcryptprimitives", "bcryptprimitives"),
    ("opos-powrprof", "powrprof"),
    ("opos-wtsapi32", "wtsapi32"),
    ("opos-netapi32", "netapi32"),
    ("opos-mpr", "mpr"),
    ("opos-pdh", "pdh"),
    ("opos-tbs", "tbs"),
    ("opos-avicap32", "avicap32"),
    ("opos-faultrep", "faultrep"),
    ("opos-propsys", "propsys"),
    ("opos-wintrust", "wintrust"),
    ("opos-comctl32", "comctl32"),
    ("opos-msimg32", "msimg32"),
    ("opos-opd3d", "opd3d"),
    ("opos-dxgi", "dxgi"),
    ("opos-d3d11", "d3d11"),
    ("opos-d3d12", "d3d12"),
    ("opos-d3d9", "d3d9"),
    ("opos-d3d10", "d3d10"),
    ("opos-d3d10_1", "d3d10_1"),
    ("opos-d3d10core", "d3d10core"),
    ("opos-d3dcompiler_47", "d3dcompiler_47"),
];
const USER_TARGET: &str = "x86_64-pc-windows-msvc";
/// User-mode code is Windows-format (PE32+), linked with Rust's bundled
/// lld and no Microsoft libraries; each package's build.rs adds its own
/// link settings (entry point, base address).
const USER_RUSTFLAGS: &str = "-C linker=rust-lld -C panic=abort";

fn build() -> Result<Binaries, String> {
    for (what, package, target) in
        [("boot loader", "opos-boot", "x86_64-unknown-uefi"), ("kernel", "opos-kernel", "x86_64-unknown-none")]
    {
        step(&format!("Building the {what} ({target})"));
        let status = cargo()
            .args(["build", "--release", "--package", package, "--target", target])
            .status()
            .map_err(|e| format!("running cargo: {e}"))?;
        if !status.success() {
            return Err(format!("building the {what} failed"));
        }
    }
    step(&format!("Building the user programs and system DLLs ({USER_TARGET}, PE32+)"));
    let mut packages =
        vec!["--package", "opos-user", "--package", "opos-winsamples", "--package", "opos-winrunner", "--package", "opos-compositor", "--package", "opos-shell", "--package", "opos-terminal", "--package", "opos-opsh", "--package", "opos-taskmgr", "--package", "opos-settings", "--package", "opos-notepad", "--package", "opos-files", "--package", "opos-viewer", "--package", "opos-calc", "--package", "opos-nettools", "--package", "opos-store", "--package", "opos-oppkg", "--package", "opos-storeapp", "--package", "opos-audiodg"];
    for package in SYSTEM_DLLS.iter().map(|(p, _)| p).chain(GPU_PROGRAMS.iter().map(|(p, _)| p)) {
        packages.extend(["--package", package]);
    }
    let status = cargo()
        .args(["build", "--release", "--target", USER_TARGET])
        .args(&packages)
        .env("RUSTFLAGS", USER_RUSTFLAGS)
        .status()
        .map_err(|e| format!("running cargo: {e}"))?;
    if !status.success() {
        return Err("building the user programs failed".into());
    }
    let t = root().join("target");
    let out = t.join(USER_TARGET).join("release");
    let mut programs: Vec<(String, PathBuf)> =
        USER_PROGRAMS.iter().chain(WIN_SAMPLES).chain(DESKTOP_PROGRAMS).chain(GPU_PROGRAMS.iter().flat_map(|(_, p)| *p)).map(|p| (format!("{p}.exe"), out.join(format!("{p}.exe")))).collect();
    programs.extend(SYSTEM_DLLS.iter().map(|(_, d)| (format!("{d}.dll"), out.join(format!("{d}.dll")))));
    Ok(Binaries {
        loader: t.join("x86_64-unknown-uefi/release/opos-boot.efi"),
        kernel: t.join("x86_64-unknown-none/release/opos-kernel"),
        programs,
    })
}

/// The test runner for Windows programs (goes on a test disk).
fn runner() -> PathBuf {
    root().join("target").join(USER_TARGET).join("release").join("runtests.exe")
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    fs::read(p).map_err(|e| format!("reading {}: {e}", p.display()))
}

fn write(p: &Path, data: &[u8]) -> Result<(), String> {
    fs::write(p, data).map_err(|e| format!("writing {}: {e}", p.display()))
}

fn make_iso() -> Result<PathBuf, String> {
    make_iso_with(&build()?, "opos")
}

/// [`make_iso`], and, once the checks that need it are ready, a second image
/// `build/opos-xe-model.iso`: the kernel with the model of Xe-LP's engine
/// (its feature `xe-model`), which the shipped one never has.
fn make_test_isos() -> Result<PathBuf, String> {
    if !gpu::kernel::on_the_model() {
        return make_iso();
    }
    step("Building the kernel with the model of the GPU");
    let status = cargo()
        .args(["build", "--release", "--package", "opos-kernel", "--target", "x86_64-unknown-none", "--features", "xe-model"])
        .status()
        .map_err(|e| format!("running cargo: {e}"))?;
    if !status.success() {
        return Err("building the kernel with the model failed".into());
    }
    // The build that follows puts the shipped kernel in its place.
    let built = root().join("target/x86_64-unknown-none/release/opos-kernel");
    let kernel = read(&built)?;
    let mut bins = build()?;
    let iso = make_iso_with(&bins, "opos")?;
    bins.kernel = out_dir().join("kernel-xe-model.elf");
    write(&bins.kernel, &kernel)?;
    make_iso_with(&bins, "opos-xe-model")?;
    Ok(iso)
}

/// Writes `build/<name>.iso`, and the partition in it as `esp.img` for the
/// shipped one.
fn make_iso_with(bins: &Binaries, name: &str) -> Result<PathBuf, String> {
    step(&format!("Writing the EFI system partition and ISO image ({name}.iso)"));
    let loader = read(&bins.loader)?;
    let kernel = read(&bins.kernel)?;
    let programs = bins.programs.iter().map(|(n, p)| Ok((n.clone(), read(p)?))).collect::<Result<Vec<_>, String>>()?;
    let sounds = sound::events::files()?.into_iter().map(|(n, d)| (sound::events::initrd_name(&n), d)).collect::<Vec<_>>();
    let initrd = initrd::build(&programs.iter().chain(&sounds).map(|(n, d)| (n.as_str(), d.as_slice())).collect::<Vec<_>>())?;
    let esp = fat::build_image(
        &[
            fat::File { path: "EFI/BOOT/BOOTX64.EFI", data: &loader },
            fat::File { path: "OPOS/KERNEL.ELF", data: &kernel },
            fat::File { path: "OPOS/INITRD.IMG", data: &initrd },
        ],
        "OPOS-ESP",
    )?;
    let iso = iso::build(&esp, "OPOS")?;
    let dir = out_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    if name == "opos" {
        write(&dir.join("esp.img"), &esp)?;
    }
    let iso_path = dir.join(format!("{name}.iso"));
    write(&iso_path, &iso)?;
    println!(
        "    loader {} KiB, kernel {} KiB, initrd {} KiB ({} programs), ESP {} MiB, ISO {} MiB",
        loader.len() / 1024,
        kernel.len() / 1024,
        initrd.len() / 1024,
        programs.len(),
        esp.len() >> 20,
        iso.len() >> 20
    );
    println!("    {}", iso_path.display());
    Ok(iso_path)
}

fn parse_kv(line: &str, key: &str) -> Option<u64> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

fn ctest() -> Result<(), String> {
    make_iso()?;
    // A few programs need not wait for another worktree's full run.
    let few = env::var_os("OPOS_CTEST_ONLY").is_some();
    let _lock = if few { None } else { Some(par::test_lock()?) };
    run_step("windows", false).map(|_| ())
}

/// `cargo xtask fuzz [SECS] [SEED]`: a long campaign (net/fuzz).
fn fuzz(args: &[String]) -> Result<(), String> {
    let secs = args.first().map_or("600".to_string(), |s| s.clone());
    let seed = args.get(1).cloned().unwrap_or_else(|| format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)));
    step(&format!("Fuzzing campaign: {secs} s a target, seed {seed}"));
    let status = cargo().args(["run", "--quiet", "--release", "--package", "opos-fuzz", "--", "--secs", &secs, "--seed", &seed]).status().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err("the fuzzing campaign found a failure (the input is in build/fuzz)".into()) }
}

/// The host tests: what they cover, and their packages (built optimized:
/// many try random inputs by the million).
const HOST_TESTS: &[(&str, &[&str])] = &[
    ("Storage tests on the host (GPT, FAT, OpFS model and crash-consistency tests)", &["opos-storage"]),
    ("Registry hive tests on the host (regf files written and read, model-based edits, damaged files)", &["opos-hive"]),
    ("Desktop pixel tests on the host (regions, blending in scalar and SSE2, rounded corners, layers and damage)", &["opos-gfx"]),
    ("GDI tests on the host (regions in bands, rasterization rules, pixel formats, raster operations)", &["opos-gdi"]),
    ("Font tests on the host (exact coverage areas of the rasterizer, the committed fonts are the generator's output)", &["opos-font", "opos-fontgen"]),
    ("System sound tests on the host (the committed sounds are the generator's output, quiet and unlike each other; their settings; cutting one off)", &["opos-soundgen", "opos-sounds"]),
    ("Image decoder tests on the host (BMP, PNG with its inflate, baseline JPEG; files Windows encoded; truncated and mutated files)", &["opos-image"]),
    ("Console screen buffer tests on the host (writing, wrapping, scrolling, rectangles, VT sequences, resizing)", &["opos-console"]),
    ("Snap tiling tests on the host (halves and quarters of the work area, drag zones, Win+arrow keys, dragging out)", &["opos-winabi"]),
    ("App logic tests on the host (the Calculator's exact decimals and keys, the File Manager's sorting, names and paths, image shrinking)", &["opos-applib"]),
    ("Crypto tests on the host (ChaCha20 against RFC 8439's vectors, the entropy pool and the generator; SHA-512 against NIST's examples and Windows's digests; Ed25519 against RFC 8032's vectors, altered bits refused)", &["opos-crypto"]),
    ("Network stack tests on the host (every header rule, fragments in every order, DHCP on simulated time, TCP scripted segment by segment, two stacks on a bad link with UDP and TCP, a million mutated packets of each protocol)", &["opos-net"]),
    ("HTTP client tests on the host (every split of each response, chunked and Content-Length bodies, redirects, limits, mutated responses)", &["opos-http"]),
    ("Package tests on the host (inflate, ZIP corner cases and mutated archives, signatures over altered bytes, the installer cut short after every step, tampered repositories)", &["opos-inflate", "opos-pkg"]),
    ("Fuzzing on the host, a short fixed-seed campaign (Ethernet, ARP, IPv4 and fragments, ICMP, UDP, TCP, IPv6 and its extension headers, ICMPv6 and NDP, DHCP, DNS, HTTP, ZIP, inflate: no panic, hang or memory beyond the limits)", &["opos-fuzz"]),
    ("DNS tests on the host (names, compression, every truncation, mutated messages, pointer loops; the resolver against scripted servers on simulated time; the cache, the hosts file, RFC 6724's order)", &["opos-dns"]),
    ("Sound tests on the host (sample conversions, mixing and resampling, the HD Audio codec's graph, the mixer, the client's rings, XAudio2's engine, DirectSound's mixing and 3D, winmm's RIFF files)", &["opos-audio", "opos-hda", "opos-mixer", "opos-audioclient", "opos-xaudio", "opos-dsound", "opos-winmm"]),
    ("COM tests on the host (GUIDs, reference counts, class factories)", &["opos-com"]),
    ("XAudio2 tests on the host (default matrices, formats and buffers against Windows's, X3DAudio, the volume meter, the reverb)", &["opos-xaudio2"]),
    ("Controller tests on the host (HID report descriptors, the Xbox pads' reports, XInput, HidP_*, DirectInput)", &["opos-hid", "opos-xbox", "opos-pads", "opos-xinput", "opos-hidp", "opos-dinput"]),
    ("Shader tests on the host (the form, its checker, text and interpreter; the passes; the x86-64 compiler)", &["opos-gputypes", "opos-shader", "opos-shader-passes", "opos-jit", "opos-scene-shaders"]),
    ("Software GPU tests on the host (texture formats, blocks and sampling, the rasterizer, every command against plain references)", &["opos-texture", "opos-raster", "opos-soft"]),
    ("Graphics layer tests on the host (lists and their rules, lifetimes, the scenes against WARP's pictures, the exit tests' programs, the compositor's GPU renderer, the crew)", &["opos-gpu", "opos-gpuscenes", "opos-gpu-apps", "opos-render-gpu", "opos-crew"]),
    ("Intel Xe-LP tests on the host (encodings, the compiler, state and batches, the driver on the model of the engine, the simulator)", &["opos-xe-isa", "opos-xe-compiler", "opos-xe-user", "opos-xe", "opos-xe-model", "opos-xe-eu"]),
    ("Direct3D shader tests on the host (the container, the bytecode of models 1 to 6 read into the shader form, the tessellator, the HLSL compiler)", &["opos-dxcontainer", "opos-dxbc", "opos-dxil", "opos-sm3", "opos-tess", "opos-hlsl"]),
    ("Direct3D tests on the host (tables and objects as programs call them, what the runtimes share, DXGI, Direct3D 9 to 12 over the layer, the compiler's functions)", &["opos-d3d-abi", "opos-d3d-common", "opos-d3d-dxgi", "opos-d3d-d3d11", "opos-d3d-d3d12", "opos-d3d-d3d9", "opos-d3d-compiler"]),
    ("Screen data tests on the host (EDID)", &["opos-edid"]),
    ("Probe stick tests on the host (the QR code against the standard's tables, pages in any order, the list of registers)", &["opos-probe"]),
    ("Runtime library tests on the host (formatting and scanning, mathematics, the heap, PE files and resources, unwinding, locales, DLL names; the allocator of the DLLs)", &["opos-rtl", "opos-dllmem"]),
];

/// Features only the host's tests want: a package and `package/feature`.
const HOST_FEATURES: &[(&str, &str)] = &[("opos-gpu", "opos-gpu/host")];

/// Cargo's arguments that choose `packages`, with their [`HOST_FEATURES`].
fn host_packages<'a>(packages: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut args = Vec::new();
    for package in packages {
        args.extend(["--package", package]);
        for (_, feature) in HOST_FEATURES.iter().filter(|(p, _)| *p == package) {
            args.extend(["--features", feature]);
        }
    }
    args
}

/// The host tests: all built at once, then run side by side. Returns the
/// report's line.
fn host_tests() -> Result<String, String> {
    step("Building the host tests");
    let mut build = cargo();
    build.args(["test", "--quiet", "--release", "--no-run"]);
    build.args(host_packages(HOST_TESTS.iter().flat_map(|(_, packages)| *packages).copied()));
    if !build.status().map_err(|e| e.to_string())?.success() {
        return Err("building the host tests failed".into());
    }

    step("Host tests, side by side");
    let mut jobs: Vec<(&str, Vec<&str>)> = vec![("Host unit tests (FAT, ISO and initrd writers, PNG reader and writer, the network peer's framing and encoders, the UDP echo service)", vec!["test", "--quiet", "--package", "xtask"])];
    for (what, packages) in HOST_TESTS {
        let mut args = vec!["test", "--quiet", "--release"];
        args.extend(host_packages(packages.iter().copied()));
        jobs.push((what, args));
    }
    jobs.push(("A short fuzzing campaign with a fixed seed (an input that fails is in build/fuzz)", vec!["run", "--quiet", "--release", "--package", "opos-fuzz", "--", "--secs", "2"]));
    // Most of them use several threads of their own.
    let results = par::map(&jobs, (par::workers() / 3).max(1), |(what, args)| {
        let t0 = Instant::now();
        let o = cargo().args(args).output().map_err(|e| format!("running cargo: {e}"))?;
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        let passed: u64 = out.lines().filter_map(|l| l.strip_prefix("test result: ok. ")?.split(' ').next()?.parse::<u64>().ok()).sum();
        if !o.status.success() {
            println!("{out}{}", String::from_utf8_lossy(&o.stderr));
            println!("    FAILED: {what}");
            return Ok(None);
        }
        println!("    {passed} passed in {:.1} s: {what}", t0.elapsed().as_secs_f64());
        Ok(Some(passed))
    });
    let results: Vec<Option<u64>> = results.into_iter().collect::<Result<_, String>>()?;
    let failed: Vec<&str> = jobs.iter().zip(&results).filter(|(_, r)| r.is_none()).map(|((what, _), _)| *what).collect();
    if !failed.is_empty() {
        return Err(format!("host tests failed:\n  {}", failed.join("\n  ")));
    }
    let mut report = format!("host tests: {} passed, 0 failed\n", results.iter().flatten().sum::<u64>());
    // Those that waited for another piece, now that it is there.
    let packages: Vec<&str> = HOST_TESTS.iter().flat_map(|(_, packages)| *packages).copied().collect();
    report.push_str(&gpu::waits::host_tests(&packages)?);
    Ok(report)
}

/// The steps in QEMU that run at the same time: together they take as long
/// as the longest.
const SIDE_BY_SIDE: &[&str] = &["kernel", "gpu-kernel", "gpu", "network-1", "network-2", "desktop-vga", "desktop-virtio", "install", "pads", "d3d"];
/// The steps that then run alone, in this order: the shell's measures how
/// idle the machine is, a busy PC leaves gaps in the sound step's
/// recordings, and the Windows programs' fills the PC by itself.
const ALONE: &[&str] = &["shell", "sound", "windows"];

/// Whether the step `name` is to run (`OPOS_GUI_DISPLAY`).
fn wanted(name: &str) -> bool {
    match name {
        "desktop-vga" => gui_displays().contains(&qemu::Display::Vga),
        "desktop-virtio" => gui_displays().contains(&qemu::Display::VirtioGpu),
        _ => true,
    }
}

fn test(args: &[String]) -> Result<(), String> {
    let one_by_one = match args {
        [] => false,
        [a] if a == "--one-by-one" => true,
        _ => return Err(format!("test takes only --one-by-one, not {args:?}")),
    };
    let t0 = Instant::now();
    let mut report = host_tests()?;
    make_test_isos()?;
    let _lock = par::test_lock()?;
    let side_by_side: Vec<&str> = SIDE_BY_SIDE.iter().copied().filter(|s| wanted(s)).collect();
    if one_by_one {
        for name in side_by_side.iter().chain(ALONE) {
            report.push_str(&run_step(name, true)?);
        }
    } else {
        report.push_str("(speed figures below were taken with other tests running: compare only those of `cargo xtask test --one-by-one`)\n");
        report.push_str(&par::steps(&side_by_side, &out_dir().join("steps"))?);
        for name in ALONE {
            report.push_str(&run_step(name, false)?);
        }
    }
    write(&out_dir().join("test-report.txt"), report.as_bytes())?;
    step(&format!("All tests passed in {:.1} minutes", t0.elapsed().as_secs_f64() / 60.0));
    print!("{report}");
    Ok(())
}

/// `xtask step NAME`: one step of a run, on the ISO it built, with its
/// report left where the run looks for it.
fn step_alone(args: &[String]) -> Result<(), String> {
    let [name] = args else { return Err("step takes the name of one step".into()) };
    let report = run_step(name, false)?;
    write(&par::report_file(&out_dir().join("steps"), name), report.as_bytes())
}

/// Runs the step `name` on `build/opos.iso`; returns its report.
fn run_step(name: &str, one_by_one: bool) -> Result<String, String> {
    let q = qemu::locate()?;
    let dir = out_dir();
    let iso = dir.join("opos.iso");
    let mut report = String::new();
    match name {
        // The in-kernel self-tests on the shipped image, with a blank disk on
        // each kind of controller.
        "kernel" => kernel_tests(&q, &iso, &dir, &mut report)?,
        // The GPU's kernel tests, with a start of their own.
        "gpu-kernel" => report = gpu::kernel::step(&q, &dir)?,
        // The GPU in programs and on the desktop.
        "gpu" => report = gpu::step(&gpu::Run { q: &q, iso: &iso, dir: &dir })?,
        "d3d" => report = d3d::step(&gpu::Run { q: &q, iso: &iso, dir: &dir })?,
        // The network: the stack against the harness's peer and slirp.
        "network-1" => network_run(&q, &iso, &dir, &mut report, 0)?,
        "network-2" => network_run(&q, &iso, &dir, &mut report, 1)?,
        // The desktop: the compositor's scenes against reference images,
        // frame times, on both display back ends.
        "desktop-vga" => report = desktop(&q, &iso, &dir, qemu::Display::Vga)?,
        "desktop-virtio" => report = desktop(&q, &iso, &dir, qemu::Display::VirtioGpu)?,
        // Install to a disk, boot from it, cut the power while it writes, and
        // check the recovery both on the host and in OpOS.
        "install" => {
            step("Install to a blank NVMe disk, boot from it, power cut while writing, recovery");
            install_and_crash(&q, &iso, &dir, &mut report)?;
            // The ISO as a USB stick, and the probe's machine.
            report.push_str(&stick::run(&q, &iso, &dir)?);
            report.push_str(&hwprobe::run(&q, &iso, &dir)?);
        }
        // What OpOS plays, recorded by QEMU's sound card.
        "sound" => report = sound::step(&sound::SOUND, &q, &iso, &dir, one_by_one)?,
        // Game controllers the harness or a program plays.
        "pads" => report = sound::step(&pads::PADS, &q, &iso, &dir, one_by_one)?,
        "shell" => {
            boot_time(&q, &iso, &dir, &mut report)?;
            shell(&q, &iso, &dir, &mut report)?;
        }
        // C programs built with MSVC and MinGW: Windows's output and exit
        // codes against OpOS's.
        "windows" => {
            step("Windows C programs (MSVC /MT and /MD, MinGW MSVCRT and UCRT): run on Windows and in OpOS, compared");
            report = ctests::run(&q, &iso, &dir, &runner(), TEST_MEMORY_MB, TEST_CPUS, one_by_one)?;
        }
        _ => return Err(format!("no step is called {name:?}")),
    }
    Ok(report)
}

/// The desktop step on `display`.
fn desktop(q: &qemu::Qemu, iso: &Path, dir: &Path, display: qemu::Display) -> Result<String, String> {
    step(&format!("Desktop on {}: compositor scenes compared with reference images (QMP screenshots), frame times", display.backend()));
    gui::run(q, iso, dir, &golden_dir(), TEST_MEMORY_MB, TEST_CPUS, display, &gui::How::default())
}

/// A normal boot: the time to OPOS-READY.
fn boot_time(q: &qemu::Qemu, iso: &Path, dir: &Path, report: &mut String) -> Result<(), String> {
    step("Normal boot in QEMU (boot-time measurement)");
    let cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks: Vec::new(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        scratch_disks: true,
        cmdline: None,
        debug_exit: true,
        monitor_port: None,
        qmp_port: None,
        vars: dir.join("boot-vars.fd"),
        ..Default::default()
    })?;
    let mut s = qemu::Session::start(cmd, None, false)?;
    let ready = s.wait_for(|l| l.contains("OPOS-READY"), Duration::from_secs(90)).map(|_| s.elapsed());
    let (lines, _) = s.finish();
    write(&dir.join("boot-serial.log"), lines.join("\n").as_bytes())?;
    let Some(ready) = ready else {
        return Err(format!("OpOS did not reach OPOS-READY within 90 s (log: {})", dir.join("boot-serial.log").display()));
    };
    let boot_line = lines.iter().find(|l| l.contains("OPOS-BOOT-MS")).cloned().unwrap_or_default();
    let ms = |k| parse_kv(&boot_line, k).map_or("?".to_string(), |v| v.to_string());
    let summary = format!(
        "boot to OPOS-READY: {} ms wall clock from QEMU launch (TCG emulation); kernel {} ms, loader {} ms",
        ready.as_millis(),
        ms("kernel"),
        ms("loader")
    );
    println!("    {summary}");
    report.push_str(&summary);
    report.push('\n');
    Ok(())
}

/// The shell, driven over the serial port and the PS/2 keyboard.
fn shell(q: &qemu::Qemu, iso: &Path, dir: &Path, report: &mut String) -> Result<(), String> {
    step("Interactive shell: serial input, PS/2 keyboard, `net`, idle measurement, reboot");
    let port = qemu::free_port()?;
    let mut cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks: Vec::new(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        scratch_disks: true,
        cmdline: None,
        debug_exit: false,
        monitor_port: Some(port),
        qmp_port: None,
        vars: dir.join("shell-vars.fd"),
        ..Default::default()
    })?;
    // A network device for `net` to list (its peer only listens).
    let peer = netpeer::Peer::listen()?;
    cmd.args(peer.qemu_args());
    let mut s = qemu::Session::start(cmd, Some(port), false)?;
    let outcome = interactive(&mut s, report);
    let (lines, stderr) = s.finish();
    write(&dir.join("shell-serial.log"), lines.join("\n").as_bytes())?;
    outcome.map_err(|e| {
        // QEMU's own complaints (e.g. the monitor port was taken) matter here.
        let qemu = if stderr.trim().is_empty() { String::new() } else { format!("\nqemu stderr:\n{}", stderr.trim()) };
        format!("{e} (log: {}){qemu}", dir.join("shell-serial.log").display())
    })?;
    Ok(())
}

/// The in-kernel self-tests on the shipped image, with a blank disk on
/// each kind of controller; adds the result and metrics to `report`.
///
/// QEMU runs with a QMP socket and USB devices: the input tests ask for
/// keys, moves, clicks, wheel turns and absolute positions with
/// `OPOS-INJECT <spec>` lines, which the harness injects into the PS/2 or
/// USB devices with `input-send-event` (and USB devices are unplugged and
/// plugged back the same way), or into the controllers of [`usbpeer`]. Each network device model
/// ([`netpeer::MODELS`]: virtio-net and e1000e) is linked to a network peer
/// of its own ([`netpeer`]): the network tests ask for its scripts with
/// `OPOS-NETPEER@<link> <script>` lines and get the verdict typed back on
/// the serial port.
fn kernel_tests(q: &qemu::Qemu, iso: &Path, dir: &Path, report: &mut String) -> Result<(), String> {
    let secs = Duration::from_secs;
    step(&format!("Kernel self-tests in QEMU ({TEST_CPUS} CPUs, {TEST_MEMORY_MB} MiB, TCG, 3 disks, 6 USB devices with a USB disk, a second display on virtio-gpu, virtio-net and e1000e to network peers)"));
    let disks = test_disks(dir, "test")?;
    // The USB disk (usb-storage on the xHCI controller), counted with the
    // others.
    let usb_disk = blank_disk(&dir.join("test-usb.img"))?;
    // OPOS_KTEST_ONLY=a,b runs only the tests named, for working on one part.
    let only = ktest_only();
    let port = qemu::free_port()?;
    let mut cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks: disks.clone(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        scratch_disks: true,
        cmdline: Some(format!("opos.test opos.fakes opos.inject opos.usb opos.netpeer opos.expect_cpus={TEST_CPUS} opos.expect_disks={} opos.expect_gpus=1 opos.expect_nics={}{} opos.long={:x<2000} opos.last", disks.len() + 1, netpeer::MODELS.len(), only.as_ref().map_or(String::new(), |o| format!(" opos.only={o}")), "")),
        debug_exit: true,
        monitor_port: None,
        qmp_port: Some(port),
        vars: dir.join("test-vars.fd"),
        ..Default::default()
    })?;
    // USB: an xHCI controller with a keyboard, a mouse, a hub with a
    // tablet, a SuperSpeed device and a mass storage device.
    cmd.args(qemu::usb_args());
    cmd.args(qemu::usb_storage_args(&usb_disk));
    // A virtio-gpu next to the VGA, for the driver's self-tests.
    cmd.args(qemu::second_gpu_args());
    // Each network device model on a stream link to a peer of its own.
    let mut peers = Vec::new();
    for (link, model) in netpeer::MODELS.into_iter().enumerate() {
        let peer = netpeer::Peer::listen_for(link, model)?;
        cmd.args(peer.qemu_args());
        peers.push(peer);
    }
    // Game controllers the harness plays, none plugged in at first.
    let pads = usbpeer::Pads::listen()?;
    cmd.args(pads.qemu_args());
    let mut s = qemu::Session::start(cmd, None, true)?;
    let mut problems = Vec::new();
    let (result, injected, scripts, retyped) = serve_guest_tests(&mut s, port, &mut peers, Some(&pads), secs(300), &mut problems);
    let status = s.wait_exit(secs(15));
    let (lines, stderr) = s.finish();
    write(&dir.join("test-serial.log"), lines.join("\n").as_bytes())?;
    for peer in &peers {
        if let Some(why) = peer.broken().filter(|_| result.is_none() || !problems.is_empty()) {
            problems.push(format!("network peer {} ({:?}): {why}", peer.link, peer.model));
        }
    }
    let Some(result) = result else {
        if !stderr.trim().is_empty() {
            eprintln!("qemu stderr:
{}", stderr.trim());
        }
        return Err(format!("the self-tests did not finish (log: {}) {}", dir.join("test-serial.log").display(), problems.join("; ")));
    };
    let (pass, fail) = (parse_kv(&result, "pass").unwrap_or(0), parse_kv(&result, "fail").unwrap_or(0));
    let code = status.and_then(|s| s.code());
    if fail != 0 || pass == 0 || code != Some(33) || !problems.is_empty() {
        if !stderr.trim().is_empty() {
            eprintln!("qemu stderr:\n{}", stderr.trim());
        }
        return Err(format!(
            "kernel self-tests failed: pass={pass} fail={fail}, QEMU exit code {code:?} (expected 33){}",
            problems.iter().map(|p| format!("\n  {p}")).collect::<String>()
        ));
    }
    if injected == 0 && only.is_none() {
        return Err("the kernel's input test asked for no input to inject".into());
    }
    let links: Vec<String> = peers
        .iter()
        .map(|p| format!("{:?}: {} frames sent to the guest, {} received, {} of them not test frames (EtherTypes {:04x?})", p.model, p.sent, p.received, p.foreign, p.foreign_types))
        .collect();
    report.push_str(&format!(
        "kernel self-tests: {pass} passed, 0 failed ({injected} input injections, {} pad reports, {scripts} network peer scripts; {}; {retyped} verdicts typed again)\n",
        pads.reports(),
        links.join("; ")
    ));
    // Metrics come from the kernel and from user programs ("[name:pid] ...").
    for l in &lines {
        if let Some((_, metric)) = l.split_once("OPOS-METRIC ") {
            report.push_str(&format!("  {metric}\n"));
        }
    }

    Ok(())
}

/// Serves a self-test run until its OPOS-TEST-RESULT line: input to
/// inject (`OPOS-INJECT`) and network peer scripts (`OPOS-NETPEER` for
/// peer 0, `OPOS-NETPEER@n` for peer n; typed again on
/// `OPOS-NETPEER-AGAIN`), and what the USB peer's devices got
/// (`OPOS-USBPEER`, [`usbpeer`]). Returns the result line, the
/// injections, the scripts and the verdicts typed again.
fn serve_guest_tests(s: &mut qemu::Session, qmp_port: u16, peers: &mut [netpeer::Peer], pads: Option<&usbpeer::Pads>, timeout: Duration, problems: &mut Vec<String>) -> (Option<String>, u32, u32, u32) {
    let (mut injected, mut scripts, mut retyped) = (0, 0, 0);
    // The verdict last typed, for OPOS-NETPEER-AGAIN.
    let mut last_verdict = String::new();
    let result = match qemu::Qmp::connect(qmp_port) {
        Ok(mut qmp) => {
            let end = Instant::now() + timeout;
            loop {
                let left = end.saturating_duration_since(Instant::now());
                let line = s.wait_for(|l| l.contains("OPOS-TEST-RESULT") || l.contains("OPOS-INJECT ") || l.contains("OPOS-NETPEER") || l.contains("OPOS-USBPEER "), left);
                match line {
                    Some(l) if l.contains("OPOS-NETPEER-AGAIN") && !l.contains("OPOS-TEST-RESULT") => {
                        // The guest got the verdict cut short: type it again.
                        retyped += 1;
                        if let Err(e) = s.send_serial(&format!("netpeer: {last_verdict}\n")) {
                            problems.push(format!("answering the network peer again: {e}"));
                        }
                    }
                    Some(l) if netpeer::parse_request(&l).is_some() && !l.contains("OPOS-TEST-RESULT") => {
                        let (link, script) = netpeer::parse_request(&l).unwrap_or_default();
                        let Some(peer) = peers.get_mut(link) else {
                            problems.push(format!("the guest asked for network peer {link}, which does not exist"));
                            continue;
                        };
                        match peer.answer(&script, &mut qmp) {
                            Ok(verdict) => {
                                // Typed before it is printed: the guest's clock runs.
                                if let Err(e) = s.send_serial(&format!("netpeer: {verdict}\n")) {
                                    problems.push(format!("answering the network script {script:?}: {e}"));
                                }
                                println!("  > network peer {link} ({:?}): {script}: {verdict}", peer.model);
                                last_verdict = verdict;
                                scripts += 1;
                            }
                            Err(e) => problems.push(e),
                        }
                    }
                    Some(l) if usbpeer::parse_question(&l).is_some() && !l.contains("OPOS-TEST-RESULT") => {
                        let question = usbpeer::parse_question(&l).unwrap_or_default();
                        let answer = pads.ok_or("this run has no USB peer".to_string()).and_then(|p| p.answer(question));
                        match answer.and_then(|a| s.send_serial(&format!("{a}\n"))) {
                            Ok(()) => {}
                            Err(e) => problems.push(format!("answering {question:?}: {e}")),
                        }
                    }
                    Some(l) if !l.contains("OPOS-TEST-RESULT") => {
                        let spec = l.split_once("OPOS-INJECT ").map_or("", |x| x.1.trim());
                        let done = match pads {
                            Some(p) if usbpeer::Pads::takes(spec) => p.inject(spec),
                            _ => qmp.inject(spec),
                        };
                        match done {
                            Ok(()) => injected += 1,
                            Err(e) => problems.push(format!("injecting {spec:?}: {e}")),
                        }
                    }
                    other => break other,
                }
            }
        }
        Err(e) => {
            problems.push(e);
            None
        }
    };
    (result, injected, scripts, retyped)
}

/// The device models of the network step's runs: (the peer's link,
/// slirp). With a second model (piece 9) the step runs twice, swapped.
/// The network step's runs: the device model on the peer's link and the
/// one on slirp, each model on each link once.
const NET_RUNS: [(netpeer::Model, netpeer::Model); 2] = [(netpeer::Model::VirtioNet, netpeer::Model::E1000e), (netpeer::Model::E1000e, netpeer::Model::VirtioNet)];

/// The network step: the stack's self-tests (`opos.netstep`) on a machine
/// with one device on the harness's frame-level peer and one on QEMU's
/// user-mode network (slirp), whose 10.0.2.2 reaches the harness's UDP
/// echo and TCP services on the host's 127.0.0.1. `run` chooses the devices
/// from [`NET_RUNS`].
fn network_run(q: &qemu::Qemu, iso: &Path, dir: &Path, report: &mut String, run: usize) -> Result<(), String> {
    let secs = Duration::from_secs;
    let only = ktest_only();
    let (on_peer, on_slirp) = &NET_RUNS[run];
    step(&format!("Network in QEMU: IPv4, IPv6, ARP, neighbour discovery, ICMP, UDP, TCP, DHCP, SLAAC and loopback against the network peer ({}) and slirp ({}), UDP echo and TCP services on the host", on_peer.name(), on_slirp.name()));
    let echo = netsvc::UdpEcho::start()?;
    let tcp = netsvc::TcpService::start()?;
    let tcp6 = netsvc::TcpService::start6()?;
    let port = qemu::free_port()?;
    let mut cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks: Vec::new(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        scratch_disks: true,
        cmdline: Some(format!(
            "opos.test opos.netstep opos.netpeer opos.expect_nics=2 opos.udpecho={} opos.tcpsvc={} opos.tcpsvc6={} opos.peer_model={} opos.slirp_model={}{}",
            echo.port,
            tcp.port,
            tcp6.port,
            on_peer.name(),
            on_slirp.name(),
            only.as_ref().map_or(String::new(), |o| format!(" opos.only={o}"))
        )),
        debug_exit: true,
        monitor_port: None,
        qmp_port: Some(port),
        vars: dir.join(format!("net-vars-{run}.fd")),
        ..Default::default()
    })?;
    let mut peer = netpeer::Peer::listen_for(0, *on_peer)?;
    cmd.args(peer.qemu_args());
    cmd.args(netpeer::slirp_args(*on_slirp));
    let mut s = qemu::Session::start(cmd, None, true)?;
    let mut problems = Vec::new();
    let (result, _, scripts, retyped) = serve_guest_tests(&mut s, port, std::slice::from_mut(&mut peer), None, secs(600), &mut problems);
    let status = s.wait_exit(secs(15));
    let (lines, stderr) = s.finish();
    let log = dir.join(format!("net-serial-{run}.log"));
    write(&log, lines.join("\n").as_bytes())?;
    if let Some(why) = peer.broken().filter(|_| result.is_none() || !problems.is_empty()) {
        problems.push(format!("network peer: {why}"));
    }
    let Some(result) = result else {
        if !stderr.trim().is_empty() {
            eprintln!("qemu stderr:\n{}", stderr.trim());
        }
        return Err(format!("the network tests did not finish (log: {}) {}", log.display(), problems.join("; ")));
    };
    let (pass, fail) = (parse_kv(&result, "pass").unwrap_or(0), parse_kv(&result, "fail").unwrap_or(0));
    let code = status.and_then(|s| s.code());
    if fail != 0 || pass == 0 || code != Some(33) || !problems.is_empty() {
        if !stderr.trim().is_empty() {
            eprintln!("qemu stderr:\n{}", stderr.trim());
        }
        return Err(format!(
            "network tests failed: pass={pass} fail={fail}, QEMU exit code {code:?} (expected 33) (log: {}){}",
            log.display(),
            problems.iter().map(|p| format!("\n  {p}")).collect::<String>()
        ));
    }
    report.push_str(&format!(
        "network tests ({} to the peer, {} on slirp): {pass} passed, 0 failed ({scripts} network peer scripts: {} frames sent to the guest, {} received; {retyped} verdicts typed again; {} datagrams echoed on the host, {} TCP connections served)\n",
        on_peer.name(),
        on_slirp.name(),
        peer.sent,
        peer.received,
        echo.echoed.load(std::sync::atomic::Ordering::Relaxed),
        tcp.served.load(std::sync::atomic::Ordering::Relaxed) + tcp6.served.load(std::sync::atomic::Ordering::Relaxed)
    ));
    for l in &lines {
        if let Some((_, metric)) = l.split_once("OPOS-METRIC ") {
            report.push_str(&format!("  {metric}\n"));
        }
    }
    Ok(())
}

fn nettest() -> Result<(), String> {
    let iso = make_iso()?;
    let q = qemu::locate()?;
    let mut report = String::new();
    for run in 0..NET_RUNS.len() {
        network_run(&q, &iso, &out_dir(), &mut report, run)?;
    }
    print!("{report}");
    Ok(())
}

fn installtest() -> Result<(), String> {
    let iso = make_iso()?;
    let q = qemu::locate()?;
    let dir = out_dir();
    let mut report = String::new();
    step("Install to a blank NVMe disk, boot from it, power cut while writing, recovery");
    install_and_crash(&q, &iso, &dir, &mut report)?;
    print!("{report}");
    Ok(())
}

/// The step `name`, `sound` or `pads`, alone. Without the lock of a full
/// run: a scenario that a busy host spoils is played again.
fn scenarios(name: &str) -> Result<(), String> {
    make_iso()?;
    print!("{}", run_step(name, false)?);
    Ok(())
}

/// The GPU's steps; only the kernel's where `OPOS_KTEST_ONLY` names tests.
fn gputest() -> Result<(), String> {
    make_test_isos()?;
    let steps: &[&str] = if ktest_only().is_some() { &["gpu-kernel"] } else { &["gpu-kernel", "gpu"] };
    let mut report = gpu::waits::waiting();
    for name in steps {
        report.push_str(&run_step(name, false)?);
    }
    print!("{report}");
    Ok(())
}

/// The kernel tests `OPOS_KTEST_ONLY=a,b` names, as the kernel's command
/// line has them (`+` separates them there: QEMU's option parser would take
/// a comma).
fn ktest_only() -> Option<String> {
    env::var("OPOS_KTEST_ONLY").ok().filter(|o| !o.is_empty() && !o.contains(char::is_whitespace)).map(|o| o.replace(',', "+"))
}

fn ktest() -> Result<(), String> {
    let iso = make_iso()?;
    let q = qemu::locate()?;
    let mut report = String::new();
    kernel_tests(&q, &iso, &out_dir(), &mut report)?;
    print!("{report}");
    Ok(())
}

/// The desktop's reference images.
fn golden_dir() -> PathBuf {
    root().join("desktop").join("tests").join("golden")
}

/// The display adapters the desktop step runs on: both, or the one
/// `OPOS_GUI_DISPLAY` names (`vga` or `virtio`).
fn gui_displays() -> Vec<qemu::Display> {
    match env::var("OPOS_GUI_DISPLAY").as_deref() {
        Ok("vga") => vec![qemu::Display::Vga],
        Ok("virtio") => vec![qemu::Display::VirtioGpu],
        _ => vec![qemu::Display::Vga, qemu::Display::VirtioGpu],
    }
}

fn guitest() -> Result<(), String> {
    let iso = make_iso()?;
    let q = qemu::locate()?;
    let mut report = String::new();
    for display in gui_displays() {
        report.push_str(&desktop(&q, &iso, &out_dir(), display)?);
    }
    print!("{report}");
    Ok(())
}

/// Size of each blank test disk.
const TEST_DISK_MB: u64 = 256;

/// Fresh, zero-filled disk images, one per controller type.
fn test_disks(dir: &Path, prefix: &str) -> Result<Vec<qemu::Disk>, String> {
    let mut out = Vec::new();
    for (name, bus) in [("sata", qemu::Bus::Sata), ("nvme", qemu::Bus::Nvme), ("virtio", qemu::Bus::Virtio)] {
        let path = blank_disk(&dir.join(format!("{prefix}-{name}.img")))?;
        out.push(qemu::Disk { path, bus });
    }
    Ok(out)
}

/// A fresh, zero-filled disk image of [`TEST_DISK_MB`].
fn blank_disk(path: &Path) -> Result<PathBuf, String> {
    let f = fs::File::create(path).map_err(|e| format!("creating {}: {e}", path.display()))?;
    f.set_len(TEST_DISK_MB << 20).map_err(|e| format!("sizing {}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

fn parse_f64(line: &str, key: &str) -> Option<f64> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

/// Types at w32conin.exe (win/samples) while the shell runs it: what is
/// typed is console input then, Ctrl+C included.
fn console_input(s: &mut qemu::Session) -> Result<(), String> {
    let secs = Duration::from_secs;
    let expect = |s: &mut qemu::Session, want: &str| -> Result<String, String> {
        s.wait_for(|l| l.contains(want), secs(30)).ok_or_else(|| format!("w32conin: no line with {want:?}"))
    };
    s.send_serial("run w32conin\n")?;
    let line = expect(s, "conin: big write")?;
    if !line.contains("conin: big write ok 1 chars 40000") {
        return Err(format!("w32conin's 40000-character WriteConsoleW: {line:?}"));
    }
    expect(s, "conin: type a line")?;
    s.send_serial("hello world\n")?;
    // The typed characters are echoed, then the program reports the line.
    s.wait_for(|l| l.trim() == "hello world", secs(30)).ok_or("w32conin: the typed line was not echoed")?;
    let line = expect(s, "conin: line [")?;
    if !line.contains("conin: line [hello world] ok 1 chars 13") {
        return Err(format!("w32conin read the line as {line:?}"));
    }
    expect(s, "conin: raw mode, type xyz")?;
    s.send_serial("xyz")?;
    let line = expect(s, "conin: raw [")?;
    if !line.contains("conin: raw [xyz]") {
        return Err(format!("w32conin raw read: {line:?}"));
    }
    expect(s, "conin: press ctrl-c")?;
    s.type_keys(&["ctrl-c"])?;
    let line = expect(s, "conin: handler ran")?;
    if !line.contains("conin: handler ran 0 event 0 on another thread") {
        return Err(format!("w32conin Ctrl+C: {line:?}"));
    }
    expect(s, "conin: type another line")?;
    s.send_serial("second\n")?;
    let line = expect(s, "conin: file read [")?;
    if !line.contains("conin: file read [second] ok 1 bytes 8") {
        return Err(format!("w32conin ReadFile: {line:?}"));
    }
    expect(s, "conin: ctrl-c again ends me")?;
    s.type_keys(&["ctrl-c"])?;
    let line = expect(s, "OPOS-RUN w32conin.exe")?;
    if !line.contains("exit=0xc000013a") {
        return Err(format!("the default Ctrl+C handler did not end w32conin: {line:?}"));
    }
    Ok(())
}

/// Talks to the kernel shell like a user would.
fn interactive(s: &mut qemu::Session, report: &mut String) -> Result<(), String> {
    let secs = Duration::from_secs;
    s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).ok_or("the shell did not start")?;

    // Lines end in LF: QEMU's Windows stdio backend drops CR bytes.
    s.send_serial("echo serial-ok\n")?;
    s.wait_for(|l| l.trim() == "serial-ok", secs(15)).ok_or("no reply to a command typed on the serial port")?;
    println!("    serial input: ok");

    s.type_keys(&["e", "c", "h", "o", "spc", "k", "b", "d", "minus", "o", "k", "ret"])?;
    s.wait_for(|l| l.trim() == "kbd-ok", secs(20)).ok_or("no reply to a command typed on the PS/2 keyboard")?;
    println!("    PS/2 keyboard input: ok");

    s.send_serial("run hello\n")?;
    let line = s.wait_for(|l| l.contains("OPOS-RUN hello.exe"), secs(20)).ok_or("`run hello` printed no result")?;
    if !line.contains("exit=0x00000000") {
        return Err(format!("`run hello` failed: {line:?}"));
    }
    println!("    run hello.exe from the shell: ok");

    console_input(s)?;
    println!("    console input (line with echo, raw, ReadFile, Ctrl+C handler and default): ok");

    s.send_serial("net\n")?;
    let line = s.wait_for(|l| l.contains("transmit buffers free"), secs(15)).ok_or("`net` printed no interface")?;
    s.wait_for(|l| l.trim().starts_with("dropped: "), secs(15)).ok_or("`net` printed nothing of the stack")?;
    let end = s.lines.iter().rposition(|l| l.contains("transmit buffers free")).map_or(s.lines.len(), |p| p + 1);
    let out = s.lines[..end].iter().rev().take(6).cloned().collect::<Vec<_>>();
    let listed = out.iter().any(|l| l.trim().starts_with("2 Ethernet: virtio-net") && l.contains("MAC 52:54:00:12:34:56") && l.contains("MTU 1500"));
    let up = out.iter().any(|l| l.trim().starts_with("link up"));
    if !listed || !up || !line.contains("0 link changes") {
        return Err(format!("`net` printed {:?}", out.iter().rev().collect::<Vec<_>>()));
    }
    // The stack's side: loopback's address, the Ethernet interface's
    // identity and its DHCP client (the peer only listens: no lease).
    let stack = &s.lines[end..];
    let has = |f: &dyn Fn(&str) -> bool| stack.iter().any(|l| f(l.trim()));
    if !has(&|l| l.starts_with("127.0.0.1/8 Loopback")) || !has(&|l| l.starts_with("2 Ethernet: LUID 0x6") && l.contains("GUID {")) || !has(&|l| l.starts_with("DHCP ")) || !has(&|l| l.starts_with("route 127.0.0.0/8")) {
        return Err(format!("`net` printed {stack:?} for the stack"));
    }
    println!("    net: the virtio-net interface listed, link up; loopback, the interface's LUID and GUID, DHCP");

    s.send_serial("ping 127.0.0.1 -n 2\n")?;
    let line = s.wait_for(|l| l.contains("Packets: Sent ="), secs(20)).ok_or("`ping` printed no statistics")?;
    let replies = s.lines.iter().filter(|l| l.contains("Reply from 127.0.0.1: bytes=32 time") && l.trim_end().ends_with("TTL=128")).count();
    if !line.contains("Sent = 2, Received = 2, Lost = 0 (0% loss)") || replies != 2 {
        return Err(format!("`ping 127.0.0.1 -n 2` printed {line:?} with {replies} replies"));
    }
    println!("    ping 127.0.0.1: two replies");

    s.send_serial("cpus\n")?;
    let line = s.wait_for(|l| l.starts_with("CPUs online:"), secs(15)).ok_or("`cpus` printed nothing")?;
    if !line.contains(&format!("{TEST_CPUS}/{TEST_CPUS}")) {
        return Err(format!("`cpus` reports {line:?}"));
    }
    println!("    {}", line.trim());

    let host0 = s.cpu_time();
    let wall0 = std::time::Instant::now();
    s.send_serial("stat 3000\n")?;
    let line = s.wait_for(|l| l.starts_with("OPOS-IDLE"), secs(30)).ok_or("`stat` printed nothing")?;
    let host = match (host0, s.cpu_time()) {
        (Some(a), Some(b)) => format!("{:.1}%", (b - a).as_secs_f64() * 100.0 / wall0.elapsed().as_secs_f64()),
        _ => "unknown".into(),
    };
    let pct = parse_f64(&line, "pct").ok_or("malformed OPOS-IDLE line")?;
    let irqs = parse_kv(&line, "timer_irqs").unwrap_or(0);
    let idle = format!(
        "idle shell: guest CPUs {pct:.1}% idle over 3 s with {irqs} timer interrupts in total; QEMU used {host} of one host core"
    );
    println!("    {idle}");
    if pct < 95.0 {
        return Err(format!("CPUs only {pct:.1}% idle while the shell waits for input"));
    }

    s.send_serial("reboot\n")?;
    s.wait_exit(secs(20)).ok_or("`reboot` did not reset the machine")?;
    println!("    reboot: ok");
    report.push_str("shell: serial input, PS/2 keyboard, `run hello`, console input and Ctrl+C in a Windows program, `net`, `cpus`, `stat` and `reboot` work\n");
    report.push_str(&idle);
    report.push('\n');
    Ok(())
}

fn session(q: &qemu::Qemu, iso: Option<&Path>, disk: &Path, vars: &Path) -> Result<qemu::Session, String> {
    let mut cmd = q.command(&qemu::Machine {
        iso: iso.map(Path::to_path_buf),
        disks: vec![qemu::Disk { path: disk.to_path_buf(), bus: qemu::Bus::Nvme }],
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        scratch_disks: true,
        cmdline: None,
        debug_exit: false,
        monitor_port: None,
        qmp_port: None,
        vars: vars.to_path_buf(),
        ..Default::default()
    })?;
    // A network adapter on QEMU's user-mode network: the Network settings
    // step sets it a static address.
    cmd.args(netpeer::slirp_args(netpeer::Model::VirtioNet));
    qemu::Session::start(cmd, None, false)
}

/// The static address the install test sets through Settings (on slirp's
/// 10.0.2.0/24).
const STATIC_ADDRESS: &str = "10.0.2.50";

/// `net`'s report (the lines from the adapter's to the stack's last).
fn net_report(s: &mut qemu::Session) -> Result<Vec<String>, String> {
    let secs = Duration::from_secs;
    let from = s.lines.len();
    s.send_serial("net\n")?;
    s.wait_for(|l| l.trim().starts_with("dropped: "), secs(15)).ok_or("`net` printed nothing of the stack")?;
    Ok(s.lines[from..].to_vec())
}

/// The volume the install step sets before its last reboot.
const KEPT_VOLUME: u32 = 37;

/// Runs `settings /volume` with `args`; the volume it says.
fn settings_volume(s: &mut qemu::Session, args: &str) -> Result<u32, String> {
    let secs = Duration::from_secs;
    s.send_serial(&format!("run settings.exe /volume {args}\n"))?;
    let said = s.wait_for(|l| l.contains("settings: volume ") || l.contains("OPOS-RUN settings.exe"), secs(30)).ok_or("`settings /volume` printed nothing")?;
    let volume = said.split_once("settings: volume ").and_then(|(_, v)| v.trim().parse().ok()).ok_or(format!("`settings /volume {args}`: {}", said.trim()))?;
    s.wait_for(|l| l.contains("OPOS-RUN settings.exe"), secs(30)).ok_or("`settings /volume` did not end")?;
    Ok(volume)
}

fn install_and_crash(q: &qemu::Qemu, iso: &Path, dir: &Path, report: &mut String) -> Result<(), String> {
    let secs = Duration::from_secs;
    let img = dir.join("install-nvme.img");
    let f = fs::File::create(&img).map_err(|e| format!("creating {}: {e}", img.display()))?;
    f.set_len(512 << 20).map_err(|e| format!("sizing {}: {e}", img.display()))?;
    drop(f);
    let vars = dir.join("install-vars.fd");
    let fail = |what: String, s: qemu::Session, log: &str| -> String {
        let (lines, _) = s.finish();
        let _ = write(&dir.join(log), lines.join("\n").as_bytes());
        format!("{what} (log: {})", dir.join(log).display())
    };

    // Boot the CD, install from the shell.
    let mut s = session(q, Some(iso), &img, &vars)?;
    if s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).is_none() {
        return Err(fail("the shell did not start".into(), s, "install-serial.log"));
    }
    let t0 = std::time::Instant::now();
    s.send_serial("install disk0 yes\n")?;
    match s.wait_for(|l| l.contains("OPOS-INSTALLED") || l.contains("install failed"), secs(180)) {
        Some(l) if l.contains("OPOS-INSTALLED") => {}
        Some(l) => return Err(fail(format!("installing failed: {}", l.trim()), s, "install-serial.log")),
        None => return Err(fail("installing did not finish".into(), s, "install-serial.log")),
    }
    let install_ms = t0.elapsed().as_millis();
    s.send_serial("reboot\n")?;
    s.wait_exit(secs(30)).ok_or("`reboot` after installing did not reset the machine")?;
    let (lines, _) = s.finish();
    write(&dir.join("install-serial.log"), lines.join("\n").as_bytes())?;
    println!("    installed in {install_ms} ms");

    // Boot from the disk alone, run a program from it, then cut the power
    // while files are being written.
    let mut s = session(q, None, &img, &vars)?;
    if s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).is_none() {
        return Err(fail("OpOS did not boot from the installed disk".into(), s, "disk-boot-serial.log"));
    }
    let boot_ms = s.elapsed().as_millis();
    s.send_serial("run C:\\OpOS\\Programs\\hello.exe\n")?;
    match s.wait_for(|l| l.contains("OPOS-RUN"), secs(20)) {
        Some(l) if l.contains("exit=0x00000000") => {}
        Some(l) => return Err(fail(format!("running a program from C: failed: {}", l.trim()), s, "disk-boot-serial.log")),
        None => return Err(fail("running a program from C: printed nothing".into(), s, "disk-boot-serial.log")),
    }
    // The registry is saved on an installed system: a value flushed now must
    // survive the power cut below.
    if !s.lines.iter().any(|l| l.contains("Registry: hives in C:\\OpOS\\Config")) {
        return Err(fail("booted from the disk, but the registry is not kept on C:".into(), s, "disk-boot-serial.log"));
    }
    for (cmd, want) in [("reg set HKLM\\SOFTWARE\\OpOS-Test Flushed before-the-power-cut\n", "OPOS-REG set"), ("reg flush HKLM\\SOFTWARE\\OpOS-Test\n", "OPOS-REG flushed (saved)")] {
        s.send_serial(cmd)?;
        match s.wait_for(|l| l.contains("OPOS-REG"), secs(20)) {
            Some(l) if l.contains(want) => {}
            other => return Err(fail(format!("`{}` gave {:?}", cmd.trim(), other.map(|l| l.trim().to_string())), s, "disk-boot-serial.log")),
        }
    }
    s.send_serial("stress C: 1000\n")?;
    let synced_at_least = |l: &str| l.split_once("OPOS-SYNCED ").and_then(|(_, k)| k.trim().parse::<u64>().ok()).is_some_and(|k| k >= 60);
    if s.wait_for(synced_at_least, secs(180)).is_none() {
        return Err(fail("the write workload did not get going".into(), s, "disk-boot-serial.log"));
    }
    std::thread::sleep(Duration::from_millis(400));
    s.kill(); // the power cut
    let (lines, _) = s.finish();
    write(&dir.join("disk-boot-serial.log"), lines.join("\n").as_bytes())?;
    if !lines.iter().any(|l| l.contains("Booted    from GPT partition")) || !lines.iter().any(|l| l.split_whitespace().collect::<Vec<_>>().windows(2).any(|w| w == ["C:", "OpFS"])) {
        return Err("booted from the disk, but the boot partition or C: was not found".into());
    }
    let synced = lines.iter().filter_map(|l| l.split_once("OPOS-SYNCED ")).filter_map(|(_, k)| k.trim().parse::<u64>().ok()).max().unwrap_or(0);
    println!("    booted from the disk in {boot_ms} ms; power cut after {synced} synced files");

    // Recovery on the host, from a copy of the image.
    let r = image_check::check_stress(&img, synced, &sound::events::files()?).map_err(|e| format!("host check of the image after the power cut: {e}"))?;
    println!(
        "    host: journal replayed {} transaction(s), fsck clean, {} complete and {} partial files, the system sounds in C:\\Windows\\Media, C:\\Temp",
        r.replayed, r.complete, r.partial
    );

    // Recovery in OpOS itself.
    let mut s = session(q, None, &img, &vars)?;
    if s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).is_none() {
        return Err(fail("OpOS did not boot after the power cut".into(), s, "recovery-serial.log"));
    }
    s.send_serial(&format!("verify C: {synced}\n"))?;
    let verdict = s.wait_for(|l| l.contains("OPOS-VERIFY"), secs(120));
    let line = match verdict {
        Some(l) if l.contains("OPOS-VERIFY ok") => l,
        Some(l) => return Err(fail(format!("recovery check in OpOS failed: {}", l.trim()), s, "recovery-serial.log")),
        None => return Err(fail("the recovery check printed nothing".into(), s, "recovery-serial.log")),
    };
    // The value flushed before the power cut is there; a new one, never
    // flushed, must be saved by the reboot.
    let reg = |s: &mut qemu::Session, cmd: &str, want: &str| -> Result<(), String> {
        s.send_serial(&format!("{cmd}\n"))?;
        match s.wait_for(|l| l.contains("OPOS-REG"), secs(20)) {
            Some(l) if l.contains(want) => Ok(()),
            other => Err(format!("`{cmd}` gave {:?} (expected {want})", other.map(|l| l.trim().to_string()))),
        }
    };
    let checks = reg(&mut s, "reg get HKLM\\SOFTWARE\\OpOS-Test Flushed", "OPOS-REG Flushed=before-the-power-cut")
        .and_then(|_| reg(&mut s, "reg set HKCU\\Software\\OpOS-Test Lazy saved-by-the-reboot", "OPOS-REG set"));
    if let Err(e) = checks {
        return Err(fail(format!("registry after the power cut: {e}"), s, "recovery-serial.log"));
    }
    // Settings' network configuration, as its Network page applies it
    // (`settings /network static`): it takes effect at once, and the
    // reboot below must keep it.
    s.send_serial(&format!("run settings.exe /network static {STATIC_ADDRESS} 255.255.255.0 10.0.2.2 10.0.2.3\n"))?;
    match s.wait_for(|l| l.contains("OPOS-RUN settings.exe"), secs(30)) {
        Some(l) if l.contains("exit=0x00000000") => {}
        other => return Err(fail(format!("`settings /network static` gave {:?}", other.map(|l| l.trim().to_string())), s, "recovery-serial.log")),
    }
    // The volume, as its Sound page sets it: kept by the kernel, so another
    // program finds it, and by the registry, so the next boot does.
    settings_volume(&mut s, &KEPT_VOLUME.to_string())?;
    let volume = settings_volume(&mut s, "")?;
    if volume != KEPT_VOLUME {
        return Err(fail(format!("another program finds the volume {volume}, not {KEPT_VOLUME}"), s, "recovery-serial.log"));
    }
    let applied = format!("static {STATIC_ADDRESS}/24, gateway 10.0.2.2");
    if !s.lines.iter().any(|l| l.contains("Network: ") && l.contains(&applied)) {
        return Err(fail("Settings' static address was not applied".into(), s, "recovery-serial.log"));
    }
    let now = net_report(&mut s)?;
    if !now.iter().any(|l| l.trim().starts_with(&format!("{STATIC_ADDRESS}/24 Manual"))) || now.iter().any(|l| l.trim().starts_with("10.0.2.15/")) {
        return Err(fail(format!("after Settings' static address `net` printed {now:?}"), s, "recovery-serial.log"));
    }
    s.send_serial("reboot\n")?;
    s.wait_exit(secs(30)).ok_or("`reboot` after the recovery check did not reset the machine")?;
    let (lines, _) = s.finish();
    write(&dir.join("recovery-serial.log"), lines.join("\n").as_bytes())?;
    let mut s = session(q, None, &img, &vars)?;
    if s.wait_for(|l| l.contains("OPOS-SHELL-READY"), secs(90)).is_none() {
        return Err(fail("OpOS did not boot again after the recovery check".into(), s, "reboot-serial.log"));
    }
    let checks = reg(&mut s, "reg get HKCU\\Software\\OpOS-Test Lazy", "OPOS-REG Lazy=saved-by-the-reboot")
        .and_then(|_| reg(&mut s, "reg get HKLM\\SOFTWARE\\OpOS-Test Flushed", "OPOS-REG Flushed=before-the-power-cut"));
    if let Err(e) = checks {
        return Err(fail(format!("registry after a reboot: {e}"), s, "reboot-serial.log"));
    }
    // The static address again, from the registry at boot; no DHCP.
    let after = net_report(&mut s)?;
    let kept = after.iter().any(|l| l.trim().starts_with(&format!("{STATIC_ADDRESS}/24 Manual"))) && !after.iter().any(|l| l.trim().starts_with("10.0.2.15/") || l.trim().starts_with("DHCP "));
    if !kept || !s.lines.iter().any(|l| l.contains("Ethernet: LUID") && l.trim_end().ends_with(", static")) {
        return Err(fail(format!("after the reboot Settings' static address is not kept: `net` printed {after:?}"), s, "reboot-serial.log"));
    }
    // The volume again, though the reboot came right after it was set.
    let volume = settings_volume(&mut s, "")?;
    if volume != KEPT_VOLUME {
        return Err(fail(format!("after the reboot the volume is {volume}, not {KEPT_VOLUME}"), s, "reboot-serial.log"));
    }
    println!("    sound: the volume kept across the reboot ({KEPT_VOLUME})");
    let (lines, _) = s.finish();
    write(&dir.join("reboot-serial.log"), lines.join("\n").as_bytes())?;
    println!("    registry: a flushed value survived the power cut, an unflushed one the reboot");
    println!("    network: Settings' static address {STATIC_ADDRESS}/24 took effect at once and was kept across the reboot");
    let line = line.trim();
    println!("    OpOS: {}", line.split_once("OPOS-VERIFY ").map_or(line, |x| x.1));
    report.push_str(&format!(
        "install: {install_ms} ms to a blank NVMe disk; boot from it {boot_ms} ms; power cut after {synced} synced files: host replayed {} transaction(s), fsck clean; OpOS {}; registry kept across the power cut and a reboot; Settings' static address applied and kept across the reboot; the volume kept across it, set right before\n",
        r.replayed,
        line.split_once("OPOS-VERIFY ").map_or(line, |x| x.1)
    ));
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let mut cpus = 4;
    let mut mem = 512;
    let mut cmdline = None;
    let mut headless = false;
    let mut speakers = false;
    let mut disks = Vec::new();
    let mut from_disk = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--smp" => cpus = value()?.parse().map_err(|_| "bad --smp")?,
            "--mem" => mem = value()?.parse().map_err(|_| "bad --mem")?,
            "--cmdline" => cmdline = Some(value()?),
            "--headless" => headless = true,
            "--sound" => speakers = true,
            "--from-disk" => from_disk = true,
            "--disk" => {
                let v = value()?;
                let (file, bus) = match v.rsplit_once(':') {
                    Some((f, b)) if ["nvme", "sata", "virtio"].contains(&b) => (f.to_string(), b.to_string()),
                    _ => (v.clone(), "nvme".to_string()),
                };
                let path = PathBuf::from(&file);
                if !path.exists() {
                    let f = fs::File::create(&path).map_err(|e| format!("creating {file}: {e}"))?;
                    f.set_len(2 << 30).map_err(|e| format!("sizing {file}: {e}"))?;
                    println!("created {file} (2 GiB)");
                }
                let bus = match bus.as_str() {
                    "sata" => qemu::Bus::Sata,
                    "virtio" => qemu::Bus::Virtio,
                    _ => qemu::Bus::Nvme,
                };
                disks.push(qemu::Disk { path, bus });
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    if from_disk && disks.is_empty() {
        return Err("--from-disk needs a --disk".into());
    }
    let iso = if from_disk { None } else { Some(make_iso()?) };
    let q = qemu::locate()?;
    let mut cmd = q.command(&qemu::Machine {
        iso,
        disks,
        memory_mb: mem,
        cpus,
        headless,
        scratch_disks: false,
        cmdline,
        debug_exit: false,
        monitor_port: None,
        qmp_port: None,
        vars: out_dir().join("run-vars.fd"),
        ..Default::default()
    })?;
    cmd.args(sound::run_args(speakers));
    step("Starting QEMU (close the window or press Ctrl+C to stop)");
    let status = cmd.status().map_err(|e| format!("starting QEMU: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("QEMU exited with {status}")) }
}
