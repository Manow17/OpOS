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

/// QEMU's `pci-testdev`, whose memory BAR may be larger than 4 GiB.
#[derive(Clone, Copy, Debug)]
pub struct TestDevice {
    pub membar_gb: u32,
    /// The BAR has memory behind it (that much of the host's), so it can be
    /// written and read.
    pub backed: bool,
}

pub struct Machine {
    /// Boot CD (None: boot from the first disk).
    pub iso: Option<PathBuf>,
    pub disks: Vec<Disk>,
    pub memory_mb: u32,
    pub cpus: u32,
    /// QEMU's `-cpu`: `max`, or `max,avx2=off,fma=off` for a machine without.
    pub cpu: &'static str,
    pub headless: bool,
    /// The disks are a test's, thrown away after it.
    pub scratch_disks: bool,
    pub cmdline: Option<String>,
    /// Adds the isa-debug-exit device so the guest can set QEMU's exit code.
    pub debug_exit: bool,
    /// Exposes the QEMU monitor on this localhost TCP port.
    pub monitor_port: Option<u16>,
    /// Exposes QMP, QEMU's machine protocol, on this localhost TCP port.
    pub qmp_port: Option<u16>,
    /// Writable copy of the firmware variable store.
    pub vars: PathBuf,
    /// An image on a USB stick, which the machine starts from.
    pub stick: Option<PathBuf>,
    /// Shows the screen to VNC clients on this localhost TCP port (from
    /// 5900 on). No window is opened.
    pub vnc_port: Option<u16>,
    pub testdev: Option<TestDevice>,
}

/// A machine of the tests without a disk; its user names what it starts from
/// and `vars`.
impl Default for Machine {
    fn default() -> Machine {
        Machine {
            iso: None,
            disks: Vec::new(),
            memory_mb: crate::TEST_MEMORY_MB,
            cpus: crate::TEST_CPUS,
            cpu: "max",
            headless: true,
            scratch_disks: true,
            cmdline: None,
            debug_exit: false,
            monitor_port: None,
            qmp_port: None,
            vars: PathBuf::new(),
            stick: None,
            vnc_port: None,
            testdev: None,
        }
    }
}

impl Machine {
    /// QEMU's arguments for what only a few machines have; none for the others.
    fn extras(&self) -> Result<Vec<String>, String> {
        let mut a = Vec::new();
        if let Some(image) = &self.stick {
            // A controller of its own: the machine may have usb_args' as well.
            a.extend(["-blockdev".to_string(), format!("driver=raw,node-name=stick,file.driver=file,file.filename={}", image.display())]);
            a.extend(["-device", "qemu-xhci,id=stick-xhci", "-device", "usb-storage,id=stick,bus=stick-xhci.0,drive=stick,bootindex=0"].map(String::from));
        }
        if let Some(port) = self.vnc_port {
            let display = port.checked_sub(5900).ok_or(format!("a VNC port is 5900 or above, not {port}"))?;
            a.extend(["-vnc".to_string(), format!("127.0.0.1:{display}")]);
        }
        if let Some(t) = self.testdev {
            a.extend(["-device".to_string(), format!("pci-testdev,membar={}G{}", t.membar_gb, if t.backed { ",membar-backed=on" } else { "" })]);
        }
        Ok(a)
    }
}

impl Qemu {
    pub fn command(&self, m: &Machine) -> Result<Command, String> {
        std::fs::copy(&self.firmware_vars, &m.vars).map_err(|e| format!("copying UEFI variable store: {e}"))?;
        let mut c = Command::new(&self.exe);
        c.args(["-machine", "q35", "-cpu", m.cpu, "-m", &format!("{}M", m.memory_mb), "-smp", &m.cpus.to_string()]);
        c.arg("-drive").arg(format!("if=pflash,format=raw,readonly=on,file={}", self.firmware_code.display()));
        c.arg("-drive").arg(format!("if=pflash,format=raw,file={}", m.vars.display()));
        if let Some(iso) = &m.iso {
            c.arg("-cdrom").arg(iso);
        }
        // Flushing a test's disks need not wait for the host's. What the
        // guest wrote is in the host's cache either way, so killing QEMU
        // loses no more of it; only the host losing power would.
        let cache = if m.scratch_disks { "unsafe" } else { "writeback" };
        for (i, d) in m.disks.iter().enumerate() {
            let boot = if m.iso.is_none() && m.stick.is_none() && i == 0 { ",bootindex=0" } else { "" };
            c.arg("-drive").arg(format!("id=disk{i},file={},format=raw,if=none,cache={cache}", d.path.display()));
            let device = match d.bus {
                // The CD (if any) sits on ide.2; disks use the other ports.
                Bus::Sata => format!("ide-hd,drive=disk{i},bus=ide.{}{boot}", [0, 1, 3, 4, 5][i % 5]),
                Bus::Nvme => format!("nvme,drive=disk{i},serial=opos-nvme{i}{boot}"),
                Bus::Virtio => format!("virtio-blk-pci,drive=disk{i},disable-legacy=on{boot}"),
            };
            c.arg("-device").arg(device);
        }
        // Every run names its network devices: without this the q35
        // machine adds an e1000e on QEMU's user-mode network. Runs that
        // want a network add `-netdev` and `-device` arguments of their own
        // ([`crate::netpeer::qemu_args`]).
        c.args(["-nic", "none"]);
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
        c.args(m.extras()?);
        Ok(c)
    }
}

/// The display device the USB keyboard and tablet are bound to (QEMU's
/// input routing): input sent with `"device"` naming it reaches them, input
/// sent without reaches the devices bound to no display (the PS/2 keyboard,
/// and whichever of the PS/2 and USB mice is selected with `mouse_set`).
pub const USB_DISPLAY: &str = "opos-vga";

/// The USB devices (id, `-device` value): a keyboard and a mouse on root
/// ports, a hub with a tablet on its port 1, a SuperSpeed device (a USB
/// Attached SCSI adapter, which has no driver: it needs streams) on a USB 3
/// port, and a bulk-only mass storage device on the fifth port, which is
/// SuperSpeed only (`p3=5`). The storage device's disk is the block node
/// [`USB_DISK_NODE`] ([`usb_storage_args`]).
pub const USB_DEVICES: &[(&str, &str)] = &[
    ("usb-kbd", "usb-kbd,id=usb-kbd,bus=xhci.0,port=1,display=opos-vga"),
    ("usb-mouse", "usb-mouse,id=usb-mouse,bus=xhci.0,port=2"),
    ("usb-hub", "usb-hub,id=usb-hub,bus=xhci.0,port=3"),
    ("usb-tablet", "usb-tablet,id=usb-tablet,bus=xhci.0,port=3.1,display=opos-vga"),
    ("usb-uas", "usb-uas,id=usb-uas,bus=xhci.0,port=4"),
    ("usb-storage", "usb-storage,id=usb-storage,bus=xhci.0,port=5,drive=usbdisk,serial=OPOS-USB-1,share-rw=on"),
];

/// The block node behind the usb-storage device.
pub const USB_DISK_NODE: &str = "usbdisk";

/// The display adapter a test machine has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// QEMU's standard VGA: the firmware's linear framebuffer (GOP).
    Vga,
    /// `virtio-gpu-pci` alone: the firmware's display has no linear
    /// framebuffer, so OpOS's virtio-gpu driver is the screen.
    VirtioGpu,
}

impl Display {
    /// What OpOS calls the back end (figures, logs).
    pub fn backend(self) -> &'static str {
        match self {
            Display::Vga => "framebuffer",
            Display::VirtioGpu => "virtio-gpu",
        }
    }

    /// The `-device` value, under the id the USB devices are bound to.
    fn device(self) -> String {
        match self {
            Display::Vga => format!("VGA,id={USB_DISPLAY}"),
            Display::VirtioGpu => format!("virtio-gpu-pci,id={USB_DISPLAY}"),
        }
    }
}

/// A virtio-gpu next to the VGA (the kernel self-tests' machine): OpOS
/// keeps the VGA's framebuffer as the screen and the self-tests drive this
/// one's command paths.
pub fn second_gpu_args() -> Vec<String> {
    vec!["-device".to_string(), "virtio-gpu-pci,id=opos-gpu2".to_string()]
}

/// QEMU arguments for an xHCI controller with [`USB_DEVICES`] (those with
/// a disk come with [`usb_storage_args`]), and the standard VGA under the
/// id they are bound to (instead of the machine's default VGA, which has
/// no id). The controller has 14 USB 2 ports, those from the sixth on for
/// [`crate::usbpeer`]'s controllers, and five USB 3 ports.
pub fn usb_args() -> Vec<String> {
    usb_args_on(Display::Vga)
}

/// [`usb_args`] with `display` as the machine's display adapter.
pub fn usb_args_on(display: Display) -> Vec<String> {
    let mut a: Vec<String> = ["-vga", "none", "-device"].iter().map(|s| s.to_string()).collect();
    a.push(display.device());
    a.extend(["-device".to_string(), "qemu-xhci,id=xhci,p2=14,p3=5".to_string()]);
    for (_, d) in USB_DEVICES.iter().filter(|(_, d)| !d.contains("drive=")) {
        a.extend(["-device".to_string(), d.to_string()]);
    }
    a
}

/// QEMU arguments for the USB disk: the raw image `image` as block node
/// [`USB_DISK_NODE`], made with `-blockdev` so that it outlives its device
/// (`unplug:usb-storage` then `plug:usb-storage` find it again), and the
/// usb-storage device of [`USB_DEVICES`] on it. Goes after [`usb_args`].
/// The device shares writing (`share-rw=on`): QEMU keeps an unplugged
/// usb-storage's SCSI disk on the node for a while, and the device
/// plugged back in would otherwise be refused.
pub fn usb_storage_args(image: &Path) -> Vec<String> {
    let mut a = vec![
        "-blockdev".to_string(),
        format!("driver=raw,node-name={USB_DISK_NODE},file.driver=file,file.filename={}", image.display()),
    ];
    for (_, d) in USB_DEVICES.iter().filter(|(_, d)| d.contains(&format!("drive={USB_DISK_NODE}"))) {
        a.extend(["-device".to_string(), d.to_string()]);
    }
    a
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
        crate::job::ends_with_us(&child);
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
        let _ = std::fs::remove_file(path);
        let p = json_string(&path.to_string_lossy().replace('\\', "/"));
        self.execute("screendump", &format!("{{\"filename\": {p}, \"format\": \"{format}\"}}")).map(|_| ())
    }

    /// Injects the input `spec` describes (see [`input_events`]) with one
    /// `input-send-event`: QEMU hands the events to the guest's devices,
    /// and each device sends what it collected once, at the end.
    ///
    /// Besides the tokens of [`input_events`], a spec may have
    /// * `dev:<id>`: the events go to USB device `<id>` of [`USB_DEVICES`]
    ///   (the keyboard and the tablet through their display binding, the
    ///   mouse by selecting it with `mouse_set`); without it they go to
    ///   the PS/2 keyboard and mouse;
    /// * `unplug:<id>`, `plug:<id>`: `device_del` and `device_add` of a USB
    ///   device (a spec may have nothing else).
    pub fn inject(&mut self, spec: &str) -> Result<(), String> {
        let mut target = None;
        let mut rest = Vec::new();
        let device = |id: &str| USB_DEVICES.iter().find(|(d, _)| *d == id).ok_or(format!("no USB device {id:?} in {spec:?}"));
        for t in spec.split_whitespace() {
            if let Some(id) = t.strip_prefix("dev:") {
                target = Some(device(id)?.0);
            } else if let Some(id) = t.strip_prefix("unplug:") {
                self.execute("device_del", &format!("{{\"id\": {}}}", json_string(device(id)?.0)))?;
            } else if let Some(id) = t.strip_prefix("plug:") {
                self.execute("device_add", &device_add_arguments(device(id)?.1))?;
            } else {
                rest.push(t);
            }
        }
        if rest.is_empty() && target.is_none() && spec.contains("plug:") {
            return Ok(());
        }
        let events = input_events(&rest.join(" "))?;
        let pointer = rest.iter().any(|t| ["rel:", "btn:", "wheel:", "abs:"].iter().any(|p| t.starts_with(p)));
        // Relative mice are not bound to a display: choose the one that
        // gets the events (the PS/2 mouse unless the spec names the USB one).
        if pointer && target != Some("usb-tablet") {
            self.select_mouse(if target == Some("usb-mouse") { "HID Mouse" } else { "PS/2 Mouse" })?;
        }
        let routed = match target {
            Some("usb-kbd" | "usb-tablet") => format!(", \"device\": {}", json_string(USB_DISPLAY)),
            _ => String::new(),
        };
        self.execute("input-send-event", &format!("{{\"events\": [{}]{routed}}}", events.join(", "))).map(|_| ())
    }

    /// `count` injections of `spec` (pointer and key tokens, no device),
    /// `gap` apart, paced from the first (a slow command does not push
    /// the later ones back): for the frame-time tests, input as a person's
    /// hand gives it. The PS/2 mouse gets the pointer events, chosen once.
    pub fn inject_paced(&mut self, spec: &str, count: u32, gap: std::time::Duration) -> Result<(), String> {
        let events = input_events(spec)?;
        if spec.split_whitespace().any(|t| ["rel:", "btn:", "wheel:"].iter().any(|p| t.starts_with(p))) {
            self.select_mouse("PS/2 Mouse")?;
        }
        let args = format!("{{\"events\": [{}]}}", events.join(", "));
        let start = std::time::Instant::now();
        for i in 0..count {
            let due = start + gap * i;
            let now = std::time::Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            }
            self.execute("input-send-event", &args)?;
        }
        Ok(())
    }

    /// Makes the mouse named `name` (in `info mice`) the one relative
    /// events and buttons sent without a device go to, and checks with
    /// `query-mice` that it is. Nothing to do when QEMU has no such mouse
    /// (no USB devices: the PS/2 mouse is alone).
    fn select_mouse(&mut self, name: &str) -> Result<(), String> {
        let mice = self.execute("human-monitor-command", "{\"command-line\": \"info mice\"}")?;
        let Some(i) = mouse_index(&mice, name) else {
            return if name.contains("PS/2") { Ok(()) } else { Err(format!("no {name} in `info mice`: {}", mice.trim())) };
        };
        self.execute("human-monitor-command", &format!("{{\"command-line\": \"mouse_set {i}\"}}"))?;
        let q = self.execute("query-mice", "{}")?;
        match q.split('}').find(|m| m.contains("\"current\": true")) {
            Some(m) if m.contains(name) => Ok(()),
            other => Err(format!("after mouse_set {i} the current mouse is {other:?}, not the {name}")),
        }
    }
}

/// The index of the mouse whose name contains `name` in the text of
/// `info mice` (as QMP returns it, with escaped line breaks).
pub fn mouse_index(info: &str, name: &str) -> Option<u32> {
    info.split("Mouse #").skip(1).find_map(|part| {
        let (index, rest) = part.split_once(':')?;
        let line = rest.split("\\").next().unwrap_or(rest);
        if line.contains(name) { index.trim().parse().ok() } else { None }
    })
}

/// `device_add` arguments for a `-device` value ("driver,key=value,...").
/// QMP takes switches as JSON booleans: `on` and `off` become `true` and
/// `false`.
pub fn device_add_arguments(device: &str) -> String {
    let mut parts = device.split(',');
    let driver = parts.next().unwrap_or_default();
    let mut fields = vec![format!("\"driver\": {}", json_string(driver))];
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            let value = match v {
                "on" => "true".to_string(),
                "off" => "false".to_string(),
                v => json_string(v),
            };
            fields.push(format!("{}: {value}", json_string(k)));
        }
    }
    format!("{{{}}}", fields.join(", "))
}

/// The QMP input events of an injection spec: tokens separated by spaces,
/// each one of
/// * `key:<qcode>:down`, `key:<qcode>:up`, `key:<qcode>` (down, then up),
/// * `type:<letters and digits>` (each key down, then up),
/// * `rel:<dx>:<dy>` (a relative move; positive is right and down),
/// * `abs:<x>:<y>` (an absolute position, 0-32767 across the screen),
/// * `btn:<button>:down`, `btn:<button>:up`, `btn:<button>` (left, right,
///   middle, side, extra),
/// * `wheel:up[:n]`, `wheel:down[:n]` (n notches, default 1).
pub fn input_events(spec: &str) -> Result<Vec<String>, String> {
    let name_ok = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let key = |q: &str, down: bool| format!("{{\"type\": \"key\", \"data\": {{\"down\": {down}, \"key\": {{\"type\": \"qcode\", \"data\": {}}}}}}}", json_string(q));
    let btn = |b: &str, down: bool| format!("{{\"type\": \"btn\", \"data\": {{\"down\": {down}, \"button\": {}}}}}", json_string(b));
    let rel = |axis: &str, v: i64| format!("{{\"type\": \"rel\", \"data\": {{\"axis\": \"{axis}\", \"value\": {v}}}}}");
    let abs = |axis: &str, v: i64| format!("{{\"type\": \"abs\", \"data\": {{\"axis\": \"{axis}\", \"value\": {v}}}}}");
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
            ["abs", x, y] => {
                let x: i64 = x.parse().map_err(|_| bad(t))?;
                let y: i64 = y.parse().map_err(|_| bad(t))?;
                if !(0..=32767).contains(&x) || !(0..=32767).contains(&y) {
                    return Err(bad(t));
                }
                out.extend([abs("x", x), abs("y", y)]);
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
    use super::{Machine, TestDevice, USB_DEVICES, device_add_arguments, input_events, mouse_index, usb_args, usb_storage_args};
    use std::path::Path;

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
        for bad in ["", "rel:1", "rel:x:1", "key:a\"b", "btn:thumb", "wheel:left", "key:a:sideways", "type:a_b", "jump", "abs:-1:0", "abs:0:32768"] {
            assert!(input_events(bad).is_err(), "{bad:?} was accepted");
        }
        let a = input_events("abs:0:32767").unwrap();
        assert_eq!(a, [r#"{"type": "abs", "data": {"axis": "x", "value": 0}}"#, r#"{"type": "abs", "data": {"axis": "y", "value": 32767}}"#]);
    }

    #[test]
    fn usb_devices_are_found_and_plugged() {
        // `info mice` as QMP's human-monitor-command returns it.
        let info = r#"{"return": "* Mouse #2: QEMU HID Tablet (absolute)\r\n  Mouse #1: QEMU HID Mouse\r\n  Mouse #0: QEMU PS/2 Mouse\r\n"}"#;
        assert_eq!(mouse_index(info, "HID Mouse"), Some(1));
        assert_eq!(mouse_index(info, "PS/2 Mouse"), Some(0));
        assert_eq!(mouse_index(info, "HID Tablet"), Some(2));
        assert_eq!(mouse_index(info, "Wacom"), None);
        assert_eq!(
            device_add_arguments("usb-tablet,id=usb-tablet,bus=xhci.0,port=3.1,display=opos-vga"),
            r#"{"driver": "usb-tablet", "id": "usb-tablet", "bus": "xhci.0", "port": "3.1", "display": "opos-vga"}"#
        );
    }

    #[test]
    fn a_machine_gets_only_what_it_asks_for() {
        assert!(Machine::default().extras().unwrap().is_empty());
        let m = Machine { stick: Some("build/opos.iso".into()), vnc_port: Some(5907), testdev: Some(TestDevice { membar_gb: 8, backed: true }), ..Machine::default() };
        let a = m.extras().unwrap().join(" ");
        assert!(a.contains("file.filename=build/opos.iso -device qemu-xhci,id=stick-xhci") && a.contains("drive=stick,bootindex=0"), "{a}");
        assert!(a.ends_with("-vnc 127.0.0.1:7 -device pci-testdev,membar=8G,membar-backed=on"), "{a}");
        assert!(Machine { vnc_port: Some(80), ..Machine::default() }.extras().is_err());
    }

    #[test]
    fn usb_disk_comes_with_its_own_arguments() {
        // The desktop test has no USB disk: its devices leave it out.
        let all = usb_args().join(" ");
        assert!(all.contains("qemu-xhci,id=xhci,p2=14,p3=5") && all.contains("usb-uas,") && !all.contains("usb-storage"), "{all}");
        let disk = usb_storage_args(Path::new("build/test-usb.img"));
        assert_eq!(disk.len(), 4, "{disk:?}");
        assert_eq!(disk[0], "-blockdev");
        assert!(disk[1].starts_with("driver=raw,node-name=usbdisk,file.driver=file,file.filename=build"), "{}", disk[1]);
        assert_eq!(disk[2], "-device");
        assert!(disk[3].starts_with("usb-storage,id=usb-storage,bus=xhci.0,port=5,drive=usbdisk"), "{}", disk[3]);
        // Plugged back in, it finds its node again.
        let add = device_add_arguments(USB_DEVICES.iter().find(|d| d.0 == "usb-storage").unwrap().1);
        assert!(add.contains(r#""drive": "usbdisk""#) && add.contains(r#""port": "5""#) && add.ends_with(r#""share-rw": true}"#), "{add}");
    }
}
