//! Locating and driving QEMU with UEFI firmware (OVMF / edk2).

use std::env;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub struct Qemu {
    pub exe: PathBuf,
    pub firmware_code: PathBuf,
    pub firmware_vars: PathBuf,
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "qemu-system-x86_64.exe" } else { "qemu-system-x86_64" }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

fn first_existing(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
}

/// Finds QEMU and x86-64 UEFI firmware. Override with `OPOS_QEMU`,
/// `OPOS_OVMF_CODE` and `OPOS_OVMF_VARS`.
pub fn locate() -> Result<Qemu, String> {
    let exe = env::var_os("OPOS_QEMU")
        .map(PathBuf::from)
        .or_else(|| find_on_path(exe_name()))
        .or_else(|| {
            first_existing(&[
                PathBuf::from(r"C:\Program Files\qemu").join(exe_name()),
                PathBuf::from("/usr/bin").join(exe_name()),
                PathBuf::from("/opt/homebrew/bin").join(exe_name()),
                PathBuf::from("/usr/local/bin").join(exe_name()),
            ])
        })
        .ok_or("QEMU not found: install it or set OPOS_QEMU to qemu-system-x86_64")?;
    let dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let share = [dir.join("share"), dir.join("../share/qemu")];

    let code = env::var_os("OPOS_OVMF_CODE").map(PathBuf::from).or_else(|| {
        let mut c: Vec<PathBuf> = share.iter().map(|s| s.join("edk2-x86_64-code.fd")).collect();
        c.extend(["/usr/share/OVMF/OVMF_CODE.fd", "/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/edk2/x64/OVMF_CODE.fd"].map(PathBuf::from));
        first_existing(&c)
    });
    let vars = env::var_os("OPOS_OVMF_VARS").map(PathBuf::from).or_else(|| {
        let mut c: Vec<PathBuf> = share.iter().map(|s| s.join("edk2-i386-vars.fd")).collect();
        c.extend(["/usr/share/OVMF/OVMF_VARS.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd", "/usr/share/edk2/x64/OVMF_VARS.fd"].map(PathBuf::from));
        first_existing(&c)
    });
    match (code, vars) {
        (Some(firmware_code), Some(firmware_vars)) => Ok(Qemu { exe, firmware_code, firmware_vars }),
        _ => Err("x86-64 UEFI firmware (edk2/OVMF) not found: set OPOS_OVMF_CODE and OPOS_OVMF_VARS".into()),
    }
}

pub struct Machine {
    pub iso: PathBuf,
    pub memory_mb: u32,
    pub cpus: u32,
    pub headless: bool,
    pub cmdline: Option<String>,
    /// Adds the isa-debug-exit device so the guest can set QEMU's exit code.
    pub debug_exit: bool,
    /// Writable copy of the firmware variable store.
    pub vars: PathBuf,
}

impl Qemu {
    pub fn command(&self, m: &Machine) -> Result<Command, String> {
        std::fs::copy(&self.firmware_vars, &m.vars).map_err(|e| format!("copying UEFI variable store: {e}"))?;
        let mut c = Command::new(&self.exe);
        c.args(["-machine", "q35", "-cpu", "max", "-m", &format!("{}M", m.memory_mb), "-smp", &m.cpus.to_string()]);
        c.arg("-drive").arg(format!("if=pflash,format=raw,readonly=on,file={}", self.firmware_code.display()));
        c.arg("-drive").arg(format!("if=pflash,format=raw,file={}", m.vars.display()));
        c.arg("-cdrom").arg(&m.iso);
        c.args(["-serial", "stdio", "-no-reboot"]);
        if let Ok(accel) = env::var("OPOS_ACCEL") {
            c.args(["-accel", &accel]);
        }
        if m.headless {
            c.args(["-display", "none", "-monitor", "none"]);
        }
        if m.debug_exit {
            c.args(["-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]);
        }
        if let Some(cmdline) = &m.cmdline {
            c.arg("-fw_cfg").arg(format!("name=opt/opos/cmdline,string={cmdline}"));
        }
        Ok(c)
    }
}

pub struct Outcome {
    pub lines: Vec<String>,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    /// Time from launch until the first line containing the marker.
    pub marker_at: Option<Duration>,
    pub stderr: String,
}

/// Removes ANSI escape sequences (the firmware console emits them).
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c != '\r' && (c >= ' ' || c == '\t') {
            out.push(c);
        }
    }
    out
}

/// Runs QEMU, collecting serial output. Stops at `timeout`, or right after
/// the first line containing `stop_at` if given.
pub fn run(mut cmd: Command, timeout: Duration, marker: &str, stop_at_marker: bool, echo: bool) -> Result<Outcome, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let start = Instant::now();
    let mut child = cmd.spawn().map_err(|e| format!("starting QEMU: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel::<String>();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).split(b'\n') {
            let Ok(line) = line else { break };
            if tx.send(strip_ansi(&String::from_utf8_lossy(&line))).is_err() {
                break;
            }
        }
    });
    let err_reader = thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut s);
        s
    });

    let mut out = Outcome { lines: Vec::new(), exit_code: None, timed_out: false, marker_at: None, stderr: String::new() };
    let mut stop = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(line) => {
                if echo && !line.trim().is_empty() {
                    println!("  | {line}");
                }
                if out.marker_at.is_none() && line.contains(marker) {
                    out.marker_at = Some(start.elapsed());
                    stop = stop_at_marker;
                }
                out.lines.push(line);
                if stop {
                    let _ = child.kill();
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if start.elapsed() > timeout {
            out.timed_out = true;
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait().map_err(|e| format!("waiting for QEMU: {e}"))?;
    // Collect anything still buffered.
    let _ = reader.join();
    out.lines.extend(rx.try_iter());
    out.stderr = err_reader.join().unwrap_or_default();
    if !stop && !out.timed_out {
        out.exit_code = status.code();
    }
    Ok(out)
}
