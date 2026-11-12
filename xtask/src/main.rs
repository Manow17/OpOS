//! OpOS build tool. Run `cargo xtask help`.

mod fat;
mod iso;
mod qemu;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

const USAGE: &str = "\
usage: cargo xtask <command> [options]

commands:
  all              build the ISO and run every test (default)
  build            compile the boot loader and kernel
  iso              build build/opos.iso (bootable from CD/DVD and USB on UEFI PCs)
  test             host unit tests + boot the ISO in QEMU and run the kernel self-tests
  run [options]    boot the ISO in a QEMU window (serial log in this terminal)
      --smp N      number of CPUs (default 4)
      --mem MB     memory in MiB (default 512)
      --cmdline S  kernel command line, e.g. \"opos.test\"
      --headless   no window
  help             show this text

environment:
  OPOS_QEMU, OPOS_OVMF_CODE, OPOS_OVMF_VARS   override QEMU / firmware paths
  OPOS_ACCEL                                  QEMU accelerator (default: tcg)";

const TEST_CPUS: u32 = 4;
const TEST_MEMORY_MB: u32 = 512;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => ("all", &[][..]),
    };
    let result = match cmd {
        "all" => test().map(|_| ()),
        "build" => build().map(|_| ()),
        "iso" => make_iso().map(|_| ()),
        "test" => test().map(|_| ()),
        "run" => run(rest),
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
}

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
    let t = root().join("target");
    Ok(Binaries {
        loader: t.join("x86_64-unknown-uefi/release/opos-boot.efi"),
        kernel: t.join("x86_64-unknown-none/release/opos-kernel"),
    })
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    fs::read(p).map_err(|e| format!("reading {}: {e}", p.display()))
}

fn write(p: &Path, data: &[u8]) -> Result<(), String> {
    fs::write(p, data).map_err(|e| format!("writing {}: {e}", p.display()))
}

fn make_iso() -> Result<PathBuf, String> {
    let bins = build()?;
    step("Writing the EFI system partition and ISO image");
    let loader = read(&bins.loader)?;
    let kernel = read(&bins.kernel)?;
    let esp = fat::build_image(
        &[
            fat::File { path: "EFI/BOOT/BOOTX64.EFI", data: &loader },
            fat::File { path: "OPOS/KERNEL.ELF", data: &kernel },
        ],
        "OPOS-ESP",
    )?;
    let iso = iso::build(&esp, "OPOS")?;
    let dir = out_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    write(&dir.join("esp.img"), &esp)?;
    let iso_path = dir.join("opos.iso");
    write(&iso_path, &iso)?;
    println!(
        "    loader {} KiB, kernel {} KiB, ESP {} MiB, ISO {} MiB",
        loader.len() / 1024,
        kernel.len() / 1024,
        esp.len() >> 20,
        iso.len() >> 20
    );
    println!("    {}", iso_path.display());
    Ok(iso_path)
}

fn parse_kv(line: &str, key: &str) -> Option<u64> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

fn test() -> Result<(), String> {
    step("Host unit tests (FAT and ISO writers)");
    let status = cargo().args(["test", "--quiet", "--package", "xtask"]).status().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("host unit tests failed".into());
    }

    let iso = make_iso()?;
    let q = qemu::locate()?;
    let dir = out_dir();
    let mut report = String::new();

    step(&format!("Kernel self-tests in QEMU ({TEST_CPUS} CPUs, {TEST_MEMORY_MB} MiB, TCG)"));
    let cmd = q.command(&qemu::Machine {
        iso: iso.clone(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        cmdline: Some(format!("opos.test opos.expect_cpus={TEST_CPUS}")),
        debug_exit: true,
        vars: dir.join("test-vars.fd"),
    })?;
    let out = qemu::run(cmd, Duration::from_secs(180), "OPOS-TEST-RESULT", false, true)?;
    write(&dir.join("test-serial.log"), out.lines.join("\n").as_bytes())?;
    let result = out.lines.iter().find(|l| l.contains("OPOS-TEST-RESULT"));
    let (pass, fail) = result.map_or((0, 0), |l| (parse_kv(l, "pass").unwrap_or(0), parse_kv(l, "fail").unwrap_or(0)));
    if out.timed_out {
        return Err(format!("QEMU self-test run timed out (log: {})", dir.join("test-serial.log").display()));
    }
    if result.is_none() || fail != 0 || pass == 0 || out.exit_code != Some(33) {
        if !out.stderr.trim().is_empty() {
            eprintln!("qemu stderr:\n{}", out.stderr.trim());
        }
        return Err(format!(
            "kernel self-tests failed: pass={pass} fail={fail}, QEMU exit code {:?} (expected 33)",
            out.exit_code
        ));
    }
    report.push_str(&format!("kernel self-tests: {pass} passed, 0 failed\n"));

    step("Normal boot to idle in QEMU (boot-time measurement)");
    let cmd = q.command(&qemu::Machine {
        iso,
        memory_mb: TEST_MEMORY_MB,
        cpus: 2,
        headless: true,
        cmdline: None,
        debug_exit: true,
        vars: dir.join("boot-vars.fd"),
    })?;
    let out = qemu::run(cmd, Duration::from_secs(90), "OPOS-READY", true, false)?;
    write(&dir.join("boot-serial.log"), out.lines.join("\n").as_bytes())?;
    let Some(ready) = out.marker_at else {
        return Err(format!("OpOS did not reach OPOS-READY within 90 s (log: {})", dir.join("boot-serial.log").display()));
    };
    let boot_line = out.lines.iter().find(|l| l.contains("OPOS-BOOT-MS")).cloned().unwrap_or_default();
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

    write(&dir.join("test-report.txt"), report.as_bytes())?;
    step("All tests passed");
    print!("{report}");
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let mut cpus = 4;
    let mut mem = 512;
    let mut cmdline = None;
    let mut headless = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--smp" => cpus = value()?.parse().map_err(|_| "bad --smp")?,
            "--mem" => mem = value()?.parse().map_err(|_| "bad --mem")?,
            "--cmdline" => cmdline = Some(value()?),
            "--headless" => headless = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let iso = make_iso()?;
    let q = qemu::locate()?;
    let mut cmd = q.command(&qemu::Machine {
        iso,
        memory_mb: mem,
        cpus,
        headless,
        cmdline,
        debug_exit: false,
        vars: out_dir().join("run-vars.fd"),
    })?;
    step("Starting QEMU (close the window or press Ctrl+C to stop)");
    let status = cmd.status().map_err(|e| format!("starting QEMU: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("QEMU exited with {status}")) }
}
