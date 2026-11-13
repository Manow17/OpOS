//! OpOS build tool. Run `cargo xtask help`.

mod fat;
mod initrd;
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
    /// (initrd name, path) of each user program.
    programs: Vec<(String, PathBuf)>,
}

/// User programs packed into the initrd.
const USER_PROGRAMS: &[&str] = &["hello", "utest", "crash", "spin"];
const USER_TARGET: &str = "x86_64-pc-windows-msvc";
/// User programs are freestanding Windows-format executables: no CRT, no
/// imports, our own entry point, linked with Rust's bundled lld.
const USER_RUSTFLAGS: &str = "-C linker=rust-lld -C panic=abort -C link-arg=/NODEFAULTLIB     -C link-arg=/ENTRY:opos_start -C link-arg=/SUBSYSTEM:CONSOLE -C link-arg=/DYNAMICBASE";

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
    step(&format!("Building the user programs ({USER_TARGET}, PE32+)"));
    let status = cargo()
        .args(["build", "--release", "--package", "opos-user", "--target", USER_TARGET])
        .env("RUSTFLAGS", USER_RUSTFLAGS.split_whitespace().collect::<Vec<_>>().join(" "))
        .status()
        .map_err(|e| format!("running cargo: {e}"))?;
    if !status.success() {
        return Err("building the user programs failed".into());
    }
    let t = root().join("target");
    Ok(Binaries {
        loader: t.join("x86_64-unknown-uefi/release/opos-boot.efi"),
        kernel: t.join("x86_64-unknown-none/release/opos-kernel"),
        programs: USER_PROGRAMS
            .iter()
            .map(|p| (format!("{p}.exe"), t.join(USER_TARGET).join("release").join(format!("{p}.exe"))))
            .collect(),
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
    let programs = bins.programs.iter().map(|(n, p)| Ok((n.clone(), read(p)?))).collect::<Result<Vec<_>, String>>()?;
    let initrd = initrd::build(&programs.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect::<Vec<_>>())?;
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
    write(&dir.join("esp.img"), &esp)?;
    let iso_path = dir.join("opos.iso");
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

fn test() -> Result<(), String> {
    step("Host unit tests (FAT, ISO and initrd writers)");
    let status = cargo().args(["test", "--quiet", "--package", "xtask"]).status().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("host unit tests failed".into());
    }

    let iso = make_iso()?;
    let q = qemu::locate()?;
    let dir = out_dir();
    let mut report = String::new();
    let secs = Duration::from_secs;

    // 1. In-kernel self-tests on the shipped image.
    step(&format!("Kernel self-tests in QEMU ({TEST_CPUS} CPUs, {TEST_MEMORY_MB} MiB, TCG)"));
    let cmd = q.command(&qemu::Machine {
        iso: iso.clone(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        cmdline: Some(format!("opos.test opos.expect_cpus={TEST_CPUS}")),
        debug_exit: true,
        monitor_port: None,
        vars: dir.join("test-vars.fd"),
    })?;
    let mut s = qemu::Session::start(cmd, None, true)?;
    let result = s.wait_for(|l| l.contains("OPOS-TEST-RESULT"), secs(300));
    let status = s.wait_exit(secs(15));
    let (lines, stderr) = s.finish();
    write(&dir.join("test-serial.log"), lines.join("\n").as_bytes())?;
    let Some(result) = result else {
        return Err(format!("the self-tests did not finish (log: {})", dir.join("test-serial.log").display()));
    };
    let (pass, fail) = (parse_kv(&result, "pass").unwrap_or(0), parse_kv(&result, "fail").unwrap_or(0));
    let code = status.and_then(|s| s.code());
    if fail != 0 || pass == 0 || code != Some(33) {
        if !stderr.trim().is_empty() {
            eprintln!("qemu stderr:\n{}", stderr.trim());
        }
        return Err(format!("kernel self-tests failed: pass={pass} fail={fail}, QEMU exit code {code:?} (expected 33)"));
    }
    report.push_str(&format!("kernel self-tests: {pass} passed, 0 failed\n"));
    // Metrics come from the kernel and from user programs ("[name:pid] ...").
    for l in &lines {
        if let Some((_, metric)) = l.split_once("OPOS-METRIC ") {
            report.push_str(&format!("  {metric}\n"));
        }
    }

    // 2. Normal boot: time to OPOS-READY.
    step("Normal boot in QEMU (boot-time measurement)");
    let cmd = q.command(&qemu::Machine {
        iso: iso.clone(),
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        cmdline: None,
        debug_exit: true,
        monitor_port: None,
        vars: dir.join("boot-vars.fd"),
    })?;
    let mut s = qemu::Session::start(cmd, None, false)?;
    let ready = s.wait_for(|l| l.contains("OPOS-READY"), secs(90)).map(|_| s.elapsed());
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

    // 3. The shell, driven over the serial port and the PS/2 keyboard.
    step("Interactive shell: serial input, PS/2 keyboard, idle measurement, reboot");
    let port = qemu::free_port()?;
    let cmd = q.command(&qemu::Machine {
        iso,
        memory_mb: TEST_MEMORY_MB,
        cpus: TEST_CPUS,
        headless: true,
        cmdline: None,
        debug_exit: false,
        monitor_port: Some(port),
        vars: dir.join("shell-vars.fd"),
    })?;
    let mut s = qemu::Session::start(cmd, Some(port), false)?;
    let outcome = interactive(&mut s, &mut report);
    let (lines, stderr) = s.finish();
    write(&dir.join("shell-serial.log"), lines.join("\n").as_bytes())?;
    outcome.map_err(|e| {
        // QEMU's own complaints (e.g. the monitor port was taken) matter here.
        let qemu = if stderr.trim().is_empty() { String::new() } else { format!("\nqemu stderr:\n{}", stderr.trim()) };
        format!("{e} (log: {}){qemu}", dir.join("shell-serial.log").display())
    })?;

    write(&dir.join("test-report.txt"), report.as_bytes())?;
    step("All tests passed");
    print!("{report}");
    Ok(())
}

fn parse_f64(line: &str, key: &str) -> Option<f64> {
    line.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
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
    report.push_str("shell: serial input, PS/2 keyboard, `run hello`, `cpus`, `stat` and `reboot` work\n");
    report.push_str(&idle);
    report.push('\n');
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
        monitor_port: None,
        vars: out_dir().join("run-vars.fd"),
    })?;
    step("Starting QEMU (close the window or press Ctrl+C to stop)");
    let status = cmd.status().map_err(|e| format!("starting QEMU: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("QEMU exited with {status}")) }
}
