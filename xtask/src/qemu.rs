//! Locating and driving QEMU with UEFI firmware (OVMF / edk2).

use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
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
        c.extend(
            ["/usr/share/OVMF/OVMF_CODE.fd", "/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/edk2/x64/OVMF_CODE.fd"]
                .map(PathBuf::from),
        );
        first_existing(&c)
    });
    let vars = env::var_os("OPOS_OVMF_VARS").map(PathBuf::from).or_else(|| {
        let mut c: Vec<PathBuf> = share.iter().map(|s| s.join("edk2-i386-vars.fd")).collect();
        c.extend(
            ["/usr/share/OVMF/OVMF_VARS.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd", "/usr/share/edk2/x64/OVMF_VARS.fd"]
                .map(PathBuf::from),
        );
        first_existing(&c)
    });
    match (code, vars) {
        (Some(firmware_code), Some(firmware_vars)) => Ok(Qemu { exe, firmware_code, firmware_vars }),
        _ => Err("x86-64 UEFI firmware (edk2/OVMF) not found: set OPOS_OVMF_CODE and OPOS_OVMF_VARS".into()),
    }
}

/// Where a disk image is attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// A port of the q35 chipset's AHCI controller.
    Sata,
    Nvme,
    Virtio,
}

#[derive(Clone, Debug)]
pub struct Disk {
    pub path: PathBuf,
    pub bus: Bus,
}

pub struct Machine {
    /// Boot CD (None: boot from the first disk).
    pub iso: Option<PathBuf>,
    pub disks: Vec<Disk>,
    pub memory_mb: u32,
    pub cpus: u32,
    pub headless: bool,
    pub cmdline: Option<String>,
    /// Adds the isa-debug-exit device so the guest can set QEMU's exit code.
    pub debug_exit: bool,
    /// Exposes the QEMU monitor on this localhost TCP port.
    pub monitor_port: Option<u16>,
    /// Exposes QMP, QEMU's machine protocol, on this localhost TCP port.
    pub qmp_port: Option<u16>,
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
        if let Some(iso) = &m.iso {
            c.arg("-cdrom").arg(iso);
        }
        for (i, d) in m.disks.iter().enumerate() {
            let boot = if m.iso.is_none() && i == 0 { ",bootindex=0" } else { "" };
            c.arg("-drive").arg(format!("id=disk{i},file={},format=raw,if=none,cache=writeback", d.path.display()));
            let device = match d.bus {
                // The CD (if any) sits on ide.2; disks use the other ports.
                Bus::Sata => format!("ide-hd,drive=disk{i},bus=ide.{}{boot}", [0, 1, 3, 4, 5][i % 5]),
                Bus::Nvme => format!("nvme,drive=disk{i},serial=opos-nvme{i}{boot}"),
                Bus::Virtio => format!("virtio-blk-pci,drive=disk{i},disable-legacy=on{boot}"),
            };
            c.arg("-device").arg(device);
        }
        c.args(["-serial", "stdio", "-no-reboot"]);
        if let Ok(accel) = env::var("OPOS_ACCEL") {
            c.args(["-accel", &accel]);
        }
        if m.headless {
            c.args(["-display", "none"]);
        }
        match m.monitor_port {
            Some(port) => {
                c.arg("-monitor").arg(format!("tcp:127.0.0.1:{port},server=on,wait=off"));
            }
            None if m.headless => {
                c.args(["-monitor", "none"]);
            }
            None => {}
        }
        if let Some(port) = m.qmp_port {
            c.arg("-qmp").arg(format!("tcp:127.0.0.1:{port},server=on,wait=off"));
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

/// Returns a currently free localhost TCP port.
pub fn free_port() -> Result<u16, String> {
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("finding a free port: {e}"))?;
    Ok(l.local_addr().map_err(|e| e.to_string())?.port())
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

/// A running QEMU whose serial port is connected to our stdin/stdout pipes.
pub struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<String>,
    reader: Option<JoinHandle<()>>,
    stderr: Option<JoinHandle<String>>,
    monitor: Option<TcpStream>,
    monitor_port: Option<u16>,
    start: Instant,
    echo: bool,
    pub lines: Vec<String>,
}

impl Session {
    pub fn start(mut cmd: Command, monitor_port: Option<u16>, echo: bool) -> Result<Self, String> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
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
        let stderr = thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            rx,
            reader: Some(reader),
            stderr: Some(stderr),
            monitor: None,
            monitor_port,
            start,
            echo,
            lines: Vec::new(),
        })
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    fn take_line(&mut self, timeout: Duration) -> Option<String> {
        match self.rx.recv_timeout(timeout) {
            Ok(line) => {
                if self.echo && !line.trim().is_empty() {
                    println!("  | {line}");
                }
                self.lines.push(line.clone());
                Some(line)
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Waits for a serial line matching `pred`; returns it.
    pub fn wait_for(&mut self, pred: impl Fn(&str) -> bool, timeout: Duration) -> Option<String> {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if let Some(line) = self.take_line(Duration::from_millis(20)) {
                if pred(&line) {
                    return Some(line);
                }
            } else if self.child.try_wait().ok().flatten().is_some() {
                // QEMU exited: drain what is left, then give up.
                while let Some(line) = self.take_line(Duration::from_millis(50)) {
                    if pred(&line) {
                        return Some(line);
                    }
                }
                return None;
            }
        }
        None
    }

    /// Types `text` into the guest's serial port, one byte at a time.
    ///
    /// QEMU's stdio backend on Windows drops input bytes while the emulated
    /// UART cannot accept more, so bytes are paced like a (fast) typist.
    pub fn send_serial(&mut self, text: &str) -> Result<(), String> {
        for b in text.bytes() {
            let stdin = self.stdin.as_mut().ok_or("serial input is closed")?;
            stdin.write_all(&[b]).and_then(|_| stdin.flush()).map_err(|e| format!("writing to the serial port: {e}"))?;
            thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }

    /// Sends a command to the QEMU monitor.
    pub fn monitor(&mut self, command: &str) -> Result<String, String> {
        if self.monitor.is_none() {
            let port = self.monitor_port.ok_or("no monitor port configured")?;
            let s = TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("connecting to the QEMU monitor: {e}"))?;
            s.set_read_timeout(Some(Duration::from_millis(300))).ok();
            self.monitor = Some(s);
        }
        let s = self.monitor.as_mut().unwrap();
        s.write_all(format!("{command}\n").as_bytes()).map_err(|e| format!("monitor write: {e}"))?;
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        let end = Instant::now() + Duration::from_millis(400);
        while Instant::now() < end {
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(_) => break,
            }
            if out.ends_with(b"(qemu) ") {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Presses keys on the guest's PS/2 keyboard (QEMU `sendkey` names).
    pub fn type_keys(&mut self, keys: &[&str]) -> Result<(), String> {
        for k in keys {
            self.monitor(&format!("sendkey {k}"))?;
            thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }

    /// Host CPU time (user + system) used by the QEMU process so far.
    pub fn cpu_time(&self) -> Option<Duration> {
        process_cpu_time(&self.child)
    }

    /// Waits for QEMU to exit on its own.
    pub fn wait_exit(&mut self, timeout: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Some(status);
            }
            let _ = self.take_line(Duration::from_millis(20));
        }
        None
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Stops QEMU (if still running) and returns everything it printed.
    pub fn finish(mut self) -> (Vec<String>, String) {
        self.kill();
        self.stdin.take();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
        while let Ok(line) = self.rx.try_recv() {
            self.lines.push(line);
        }
        let stderr = self.stderr.take().and_then(|h| h.join().ok()).unwrap_or_default();
        (std::mem::take(&mut self.lines), stderr)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[cfg(windows)]
fn process_cpu_time(child: &Child) -> Option<Duration> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    unsafe extern "system" {
        fn GetProcessTimes(
            process: *mut std::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = Default::default();
    // SAFETY: valid process handle and out-pointers.
    let ok = unsafe { GetProcessTimes(child.as_raw_handle(), &mut c, &mut e, &mut k, &mut u) };
    let ticks = |t: &FileTime| (u64::from(t.high) << 32) | u64::from(t.low);
    (ok != 0).then(|| Duration::from_nanos((ticks(&k) + ticks(&u)) * 100))
}

#[cfg(unix)]
fn process_cpu_time(child: &Child) -> Option<Duration> {
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", child.id())).ok()?;
    let fields: Vec<&str> = stat.rsplit(')').next()?.split_whitespace().collect();
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(Duration::from_millis((utime + stime) * 10)) // assumes 100 Hz clock ticks
}

/// A QMP connection: JSON commands, one reply each (QEMU's machine protocol).
pub struct Qmp {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
}

impl Qmp {
    /// Connects to QMP on `port` (retrying while QEMU starts) and leaves
    /// capabilities negotiation, so commands can be sent.
    pub fn connect(port: u16) -> Result<Qmp, String> {
        let end = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => break s,
                Err(e) if Instant::now() > end => return Err(format!("connecting to QMP: {e}")),
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        };
        stream.set_read_timeout(Some(Duration::from_secs(60))).ok();
        let reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let mut q = Qmp { stream, reader };
        let greeting = q.line()?;
        if !greeting.contains("\"QMP\"") {
            return Err(format!("unexpected QMP greeting {greeting:?}"));
        }
        q.execute("qmp_capabilities", "{}")?;
        Ok(q)
    }

    fn line(&mut self) -> Result<String, String> {
        let mut l = String::new();
        match self.reader.read_line(&mut l) {
            Ok(0) => Err("QMP connection closed".into()),
            Ok(_) => Ok(l),
            Err(e) => Err(format!("reading from QMP: {e}")),
        }
    }

    /// Runs `command` with `arguments` (a JSON object) and waits for its
    /// reply: the `return` line, or the error QEMU gives. Events are skipped.
    pub fn execute(&mut self, command: &str, arguments: &str) -> Result<String, String> {
        let msg = format!("{{\"execute\": \"{command}\", \"arguments\": {arguments}}}\n");
        self.stream.write_all(msg.as_bytes()).map_err(|e| format!("writing to QMP: {e}"))?;
        loop {
            let l = self.line()?;
            if l.contains("\"return\"") {
                return Ok(l);
            }
            if l.contains("\"error\"") {
                return Err(format!("QMP {command}: {}", l.trim()));
            }
        }
    }

    /// Saves what the guest shows to `path` (format "ppm" or "png"); the
    /// file is complete when this returns.
    pub fn screendump(&mut self, path: &Path, format: &str) -> Result<(), String> {
        let p = json_string(&path.to_string_lossy().replace('\\', "/"));
        self.execute("screendump", &format!("{{\"filename\": {p}, \"format\": \"{format}\"}}")).map(|_| ())
    }

    /// Injects the input `spec` describes (see [`input_events`]) with one
    /// `input-send-event`: QEMU hands the events to the guest's PS/2
    /// keyboard and mouse, and each device sends what it collected once,
    /// at the end.
    pub fn inject(&mut self, spec: &str) -> Result<(), String> {
        let events = input_events(spec)?;
        self.execute("input-send-event", &format!("{{\"events\": [{}]}}", events.join(", "))).map(|_| ())
    }
}

/// The QMP input events of an injection spec: tokens separated by spaces,
/// each one of
/// * `key:<qcode>:down`, `key:<qcode>:up`, `key:<qcode>` (down, then up),
/// * `type:<letters and digits>` (each key down, then up),
/// * `rel:<dx>:<dy>` (a relative move; positive is right and down),
/// * `btn:<button>:down`, `btn:<button>:up`, `btn:<button>` (left, right,
///   middle, side, extra),
/// * `wheel:up[:n]`, `wheel:down[:n]` (n notches, default 1).
pub fn input_events(spec: &str) -> Result<Vec<String>, String> {
    let name_ok = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let key = |q: &str, down: bool| format!("{{\"type\": \"key\", \"data\": {{\"down\": {down}, \"key\": {{\"type\": \"qcode\", \"data\": {}}}}}}}", json_string(q));
    let btn = |b: &str, down: bool| format!("{{\"type\": \"btn\", \"data\": {{\"down\": {down}, \"button\": {}}}}}", json_string(b));
    let rel = |axis: &str, v: i64| format!("{{\"type\": \"rel\", \"data\": {{\"axis\": \"{axis}\", \"value\": {v}}}}}");
    let bad = |t: &str| format!("bad input token {t:?} in {spec:?}");
    let mut out = Vec::new();
    for t in spec.split_whitespace() {
        let parts: Vec<&str> = t.split(':').collect();
        match parts.as_slice() {
            ["key", q, rest @ ..] if name_ok(q) => match rest {
                [] => out.extend([key(q, true), key(q, false)]),
                ["down"] => out.push(key(q, true)),
                ["up"] => out.push(key(q, false)),
                _ => return Err(bad(t)),
            },
            ["type", word] if name_ok(word) && !word.contains(['_', '-']) => {
                for c in word.chars() {
                    let q = c.to_ascii_lowercase().to_string();
                    out.extend([key(&q, true), key(&q, false)]);
                }
            }
            ["rel", x, y] => {
                let x: i64 = x.parse().map_err(|_| bad(t))?;
                let y: i64 = y.parse().map_err(|_| bad(t))?;
                if x != 0 {
                    out.push(rel("x", x));
                }
                if y != 0 {
                    out.push(rel("y", y));
                }
            }
            ["btn", b, rest @ ..] if ["left", "right", "middle", "side", "extra"].contains(b) => match rest {
                [] => out.extend([btn(b, true), btn(b, false)]),
                ["down"] => out.push(btn(b, true)),
                ["up"] => out.push(btn(b, false)),
                _ => return Err(bad(t)),
            },
            ["wheel", dir, rest @ ..] if *dir == "up" || *dir == "down" => {
                let n: u32 = match rest {
                    [] => 1,
                    [n] => n.parse().map_err(|_| bad(t))?,
                    _ => return Err(bad(t)),
                };
                let b = format!("wheel-{dir}");
                for _ in 0..n {
                    out.extend([btn(&b, true), btn(&b, false)]);
                }
            }
            _ => return Err(bad(t)),
        }
    }
    if out.is_empty() {
        return Err(format!("no input events in {spec:?}"));
    }
    Ok(out)
}

/// `s` as a JSON string literal.
pub fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::input_events;

    #[test]
    fn injection_specs_become_qmp_events() {
        let e = input_events("key:a rel:40:-25 btn:left:down wheel:up:2 type:o1").unwrap();
        assert_eq!(e.len(), 2 + 2 + 1 + 4 + 4);
        assert_eq!(e[0], r#"{"type": "key", "data": {"down": true, "key": {"type": "qcode", "data": "a"}}}"#);
        assert_eq!(e[1], r#"{"type": "key", "data": {"down": false, "key": {"type": "qcode", "data": "a"}}}"#);
        assert_eq!(e[2], r#"{"type": "rel", "data": {"axis": "x", "value": 40}}"#);
        assert_eq!(e[3], r#"{"type": "rel", "data": {"axis": "y", "value": -25}}"#);
        assert_eq!(e[4], r#"{"type": "btn", "data": {"down": true, "button": "left"}}"#);
        assert_eq!(e[5], r#"{"type": "btn", "data": {"down": true, "button": "wheel-up"}}"#);
        assert_eq!(e[6], r#"{"type": "btn", "data": {"down": false, "button": "wheel-up"}}"#);
        assert!(e[11].contains(r#""data": "1""#));
        // Zero components are left out; bad tokens are refused.
        assert_eq!(input_events("rel:0:7").unwrap().len(), 1);
        for bad in ["", "rel:1", "rel:x:1", "key:a\"b", "btn:thumb", "wheel:left", "key:a:sideways", "type:a_b", "jump"] {
            assert!(input_events(bad).is_err(), "{bad:?} was accepted");
        }
    }
}
